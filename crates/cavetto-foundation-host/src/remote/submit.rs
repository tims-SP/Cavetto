use super::{provider::Provider, Operation, Upload, DENIED};
use crate::{
    provider_access::Link, sha256_hex, storage::ARTICLE_LIMIT, task_to_json, Workspace, BOARD,
    FILES,
};
use cavetto_core::tasks::ExternalSave;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, OnceLock,
};

impl Workspace {
    pub(super) fn submit_upload(&mut self, pending: Upload) -> Result<(), String> {
        if !self.remote_enabled()
            || !self.remote_live()
            || self.saving()
            || self.active_admission.is_some()
            || self.library.request.is_some()
            || self.picker.is_some()
            || self.remote.pending.is_some()
            || self.remote.offer.is_some()
            || self.remote.operation.is_some()
            || self.remote.check.is_some()
            || self.remote.verification.is_some()
        {
            return Err(DENIED.into());
        }

        if self.apps.get(&BOARD).map(|app| &app.subject) != Some(&pending.caller)
            || self.apps.get(&FILES).map(|app| &app.subject) != Some(&pending.owner)
            || !pending.caller.is_live()
            || !pending.owner.is_live()
            || self.save_provider().as_ref().ok() != Some(&pending.owner)
            || !self.provider_allowed(Link::Save)
            || !self.provider_allowed(pending.link)
            || !pending.storage.permits(&pending.caller)
            || !pending
                .source_storage
                .as_ref()
                .is_none_or(|(subject, lease)| {
                    subject.is_live()
                        && self.apps.values().any(|app| &app.subject == subject)
                        && lease.permits(subject)
                })
        {
            return Err(DENIED.into());
        }

        let collection = self.remote.collection.as_ref().ok_or(DENIED)?;
        if collection.stamp() != pending.collection
            || pending.create_plan.name != pending.readback_plan.name
        {
            return Err(DENIED.into());
        }
        let resource = collection
            .resource(&pending.create_plan.name)
            .ok_or(DENIED)?;
        let bytes = pending.data.len();
        if !(1..=ARTICLE_LIMIT).contains(&bytes)
            || pending.create.resource() != resource.as_str()
            || pending.readback.resource() != resource.as_str()
            || pending.create.bytes() != bytes
            || std::str::from_utf8(&pending.data).is_err()
            || sha256_hex(&pending.data) != pending.sha256
        {
            return Err(DENIED.into());
        }

        let root = self.core.data_dir(&pending.owner).map_err(|_| DENIED)?;
        let create = Arc::new(pending.create.confirm().map_err(|_| DENIED)?);
        let readback = match pending.readback.confirm() {
            Ok(request) => Arc::new(request),
            Err(_) => {
                let _ = create.cancel();
                return Err(DENIED.into());
            }
        };
        if create.check_authority().is_err() || readback.check_authority().is_err() {
            let _ = create.cancel();
            let _ = readback.cancel();
            return Err(DENIED.into());
        }

        let authorized = Arc::new(AtomicBool::new(true));
        let checkpoint = Arc::new(OnceLock::new());
        let provider = Provider {
            caller: pending.caller.clone(),
            provider: pending.owner.clone(),
            storage: pending.storage,
            source_storage: pending.source_storage,
            authorized: Arc::clone(&authorized),
            checkpoint: Arc::clone(&checkpoint),
            create: Arc::clone(&create),
            readback: Arc::clone(&readback),
            create_plan: pending.create_plan,
            readback_plan: pending.readback_plan,
            root,
            collection: pending.collection,
            sha256: pending.sha256,
            bytes,
            journal: None,
            created: false,
        };
        let task_id = match self.core.tasks().save_external(
            &pending.caller,
            &pending.owner,
            ExternalSave {
                content: pending.data,
                provider: Box::new(provider),
            },
        ) {
            Ok(id) => id,
            Err(_) => {
                authorized.store(false, Ordering::Release);
                let _ = create.cancel();
                let _ = readback.cancel();
                return Err(DENIED.into());
            }
        };

        self.remote.operation = Some(Operation {
            id: task_id.clone(),
            owner: pending.owner.clone(),
            checkpoint: Some(checkpoint),
            create,
            readback,
            authorized,
        });
        self.active_source = Some(pending.link);
        self.active_task = Some((task_id.clone(), String::new()));
        self.receipt = None;
        self.remote.receipt = None;
        self.remote.notice = None;
        self.snapshot = None;
        self.last_task_rev = 0;
        self.status = "Saving…".into();

        // Admission is complete. A missing initial snapshot must leave the task tracked.
        if let Ok(snap) = self.core.tasks().snapshot(&pending.owner, &task_id) {
            self.last_task_rev = snap.revision;
            self.snapshot = Some(task_to_json(&snap));
        }
        Ok(())
    }
}
