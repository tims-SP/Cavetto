//! Host decisions in the signed profile's Evidence Store. The caller holds the
//! profile lease, so opening it cannot fence a running application or Runtime.
//! Spec: docs/specs/evidence-replay-and-testing.md
use crate::{AppGateway, GrantScope, PermissionState};
use cavetto_evidence_store::{
    make_event, EvidenceStoreBackend, OriginActor, OriginChannel, PersistenceClass, ProducerKind,
    SqliteEvidenceStore, StoredEvent,
};
use serde::Serialize;
use serde_json::json;
use std::path::Path;
use uuid::Uuid;

const EVENT: &str = "capability.permission.evaluated";
const PRODUCER: &str = "host.installed_access";
const HISTORY_LIMIT: usize = 50;

/// The explicit action a trusted operator can confirm for a reviewed capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessChange {
    /// Block further use. Keep the application's private data.
    Block,
    /// Allow the reviewed capability for this installation.
    Restore,
}

/// Only local Host interfaces may change signed installation policy.
#[derive(Clone, Copy, Debug)]
pub enum AccessOrigin {
    /// Approval in a trusted native window.
    HostUi,
    /// Explicit decision through the local package command.
    Cli,
}

/// Context assembled by Core for one verified installation and capability.
#[derive(Debug)]
pub struct InstalledAccess<'a> {
    /// Private System area of the signed profile, separate from the runtime.
    pub system_root: &'a Path,
    /// Opaque digest for this app, installation and capability.
    pub session: &'a str,
    /// A declared capability of the selected release.
    pub capability: &'a str,
}

impl InstalledAccess<'_> {
    fn store(&self) -> Result<SqliteEvidenceStore, String> {
        let root = self.system_root.join("evidence-v2");
        let db = root.join("evidence.sqlite");
        let artifacts = root.join("artifacts");
        for dir in [
            &root,
            &artifacts,
            &artifacts.join("tmp"),
            &artifacts.join("objects"),
        ] {
            match dir.symlink_metadata() {
                Ok(meta) if meta.is_dir() => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err("invalid permission evidence directory".into()),
            }
        }
        for name in [
            "evidence.sqlite",
            "evidence.sqlite-shm",
            "evidence.sqlite-wal",
            "evidence.sqlite-journal",
        ] {
            match root.join(name).symlink_metadata() {
                Ok(meta) if meta.is_file() => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err("invalid permission evidence file".into()),
            }
        }
        SqliteEvidenceStore::open(db, artifacts)
            .map_err(|_| "cannot open permission evidence".into())
    }

    /// The most recent 50 events for this installation and capability, in order.
    ///
    /// # Errors
    /// Rejects an unavailable store or unreadable records.
    pub fn history(&self) -> Result<Vec<StoredEvent>, String> {
        let records = self
            .store()?
            .query_events(Some(self.session), None, Some(EVENT), HISTORY_LIMIT)
            .map_err(|_| "cannot read permission history")?;
        if records.iter().any(|record| {
            record.envelope.producer.producer_id != PRODUCER
                || record.envelope.payload["capability_id"] != self.capability
        }) {
            return Err("inconsistent permission history".into());
        }
        Ok(records)
    }

    /// Record intent and completion without logging paths, keys or document data.
    /// Pending evidence by itself never means the permission change succeeded.
    ///
    /// # Errors
    /// A missing intent blocks restoration, but cannot prevent a withdrawal.
    /// Refresh the policy after any error, including an unconfirmed receipt.
    pub fn apply(
        &self,
        gateway: &AppGateway,
        origin: AccessOrigin,
        change: AccessChange,
        before: PermissionState,
    ) -> Result<(), String> {
        let scope = match self.capability {
            "storage.app" => "private_app_storage",
            "file.picker" => crate::permission::FILE_REQUEST_SCOPE,
            "clipboard" if cfg!(target_os = "linux") => "system_clipboard_text",
            "notifications" if cfg!(target_os = "linux") => "desktop_notifications",
            _ => return Err("unsupported installation permission".into()),
        };
        let mut ctx = gateway.execution_context().clone();
        ctx.session_id = self.session.to_owned();
        ctx.operation_id = Some(Uuid::new_v4().to_string());
        let (actor, channel) = match origin {
            AccessOrigin::HostUi => (OriginActor::User, OriginChannel::HostUi),
            AccessOrigin::Cli => (OriginActor::Agent, OriginChannel::Cli),
        };
        let write = |store: &SqliteEvidenceStore, seq, decision: &str, state, reason: &str| {
            let event = make_event(
                EVENT,
                json!({
                    "capability_id": self.capability, "decision": decision,
                    "permission_state": state, "scope_summary": scope, "reason": reason
                }),
                PRODUCER,
                ProducerKind::Host,
                actor,
                channel,
                &ctx,
                PersistenceClass::Critical,
                seq,
            );
            store
                .submit_sync(event)
                .map_err(|_| "could not commit permission evidence".to_owned())
        };
        let intent = match change {
            AccessChange::Block => "block_requested",
            AccessChange::Restore => "restore_requested",
        };
        let journal = self.store().and_then(|store| {
            write(&store, 1, "prompt", before, intent)?;
            Ok(store)
        });
        if journal.is_err() && change == AccessChange::Restore {
            return Err("permission history unavailable, access was not restored".into());
        }
        let result = match change {
            AccessChange::Block => gateway.revoke(&ctx.generation_id, self.capability),
            AccessChange::Restore if self.capability == "file.picker" => {
                gateway.restore_file_requests(&ctx.generation_id)
            }
            AccessChange::Restore => {
                gateway.grant(&ctx.generation_id, self.capability, GrantScope::Persistent)
            }
        };
        let store = journal.map_err(|_| {
            if result.is_ok() {
                "access blocked, permission history unavailable"
            } else {
                "block and permission history unconfirmed, check access"
            }
        })?;
        let (decision, after, outcome) = match (&result, change, self.capability) {
            (Err(_), _, _) => ("deny", before, "change_unconfirmed"),
            (_, AccessChange::Block, _) => ("deny", PermissionState::Denied, "blocked"),
            (_, AccessChange::Restore, "file.picker") => {
                ("prompt", PermissionState::NotRequested, "ask_each_time")
            }
            _ => ("allow", PermissionState::Granted, "restored"),
        };
        write(&store, 2, decision, after, outcome)
            .map_err(|_| "permission receipt unavailable, check access before retrying")?;
        result
    }
}
