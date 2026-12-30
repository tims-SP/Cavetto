//! Spec: docs/product/features/FTR-ECO-003-article-save.md.
//! The bundled desktop owns approval and task lifetime. Files selects
//! the transfer plan, and Core mediates every request and receipt.

use crate::{provider_access, sha256_hex, Runtime, Subject, Workspace, BOARD, FILES};
use cavetto_core::{
    execution::{
        ConfirmedHttpCreate, ConfirmedHttpReadback, HttpCreateReview, HttpReadbackReview,
        HttpSiteReview,
    },
    install::InstallReview,
    storage::AppStorageLease,
    tasks::TaskId,
};
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, Arc, OnceLock};

mod access;
mod approval;
mod collection;
mod finish;
mod journal;
mod plan;
mod projection;
mod provider;
mod request;
mod role;
mod submit;
mod upload;
mod verify;

use collection::Collection;
use plan::Plan;
use request::Intent;
pub use request::RemoteRequest;
pub(crate) use role::current_role as current_files_role;

const DENIED: &str = "Remote save unavailable";

#[derive(Default)]
pub(crate) struct Remote {
    collection: Option<Collection>,
    pending: Option<Pending>,
    allowed: bool,
    seq: u64,
    notice: Option<String>,
    receipt: Option<Value>,
    operation: Option<Operation>,
    check: Option<Check>,
    verification: Option<Verification>,
    offer: Option<String>,
}

struct Pending {
    id: String,
    kind: Approval,
}

enum Approval {
    Update(InstallReview),
    Allow(HttpSiteReview),
    Upload(Box<Upload>),
}

struct Upload {
    caller: Subject,
    owner: Subject,
    storage: AppStorageLease,
    source_storage: Option<(Subject, AppStorageLease)>,
    link: provider_access::Link,
    data: Vec<u8>,
    create: HttpCreateReview,
    readback: HttpReadbackReview,
    create_plan: Plan,
    readback_plan: Plan,
    sha256: String,
    collection: String,
    title: String,
}

struct Operation {
    id: TaskId,
    owner: Subject,
    create: Arc<ConfirmedHttpCreate>,
    readback: Arc<ConfirmedHttpReadback>,
    authorized: Arc<AtomicBool>,
    checkpoint: Option<Arc<OnceLock<journal::Record>>>,
}

struct Check {
    id: String,
    owner: Subject,
    record: journal::Record,
}

struct Verification {
    owner: Subject,
    record: journal::Record,
    read: Arc<ConfirmedHttpReadback>,
    result: std::sync::mpsc::Receiver<(bool, std::time::Instant)>,
    completed: Option<(bool, std::time::Instant)>,
}

impl Remote {
    pub(crate) fn checking(&self) -> bool {
        self.verification.is_some()
    }

    fn next_id(&mut self) -> Result<String, String> {
        self.seq = self.seq.checked_add(1).ok_or(DENIED)?;
        // A display label cannot contain a colon. Even a directory named
        // after the counter must never cause Files to hide its own review.
        Ok(format!("r:{:016x}", self.seq))
    }

    pub(crate) fn cancel_pending_for(&mut self, link: Option<provider_access::Link>) {
        if self.pending.as_ref().is_some_and(|pending| {
            matches!(&pending.kind, Approval::Upload(upload)
                if link.is_none()
                    || link == Some(provider_access::Link::Save)
                    || link == Some(upload.link))
        }) {
            self.pending = None;
        }
    }

    pub(crate) fn leave_files(&mut self) {
        self.pending = None;
        self.offer = None;
        if let Some(verification) = self.verification.take() {
            self.notice = None;
            let _ = verification.read.cancel();
        }
    }

    pub(crate) fn begin_picker(&mut self) {
        self.leave_files();
        self.check = None;
        self.notice = None;
        self.receipt = None;
    }

    pub(crate) fn cancel_task(&self, id: &TaskId) {
        if let Some(operation) = self.operation.as_ref().filter(|op| &op.id == id) {
            operation.cancel();
        }
    }

    pub(crate) fn owns(&self, id: &TaskId) -> bool {
        self.operation.as_ref().is_some_and(|op| &op.id == id)
    }

    // Core publishes a terminal snapshot before dropping the writer.
    // Only the provider and this operation own the slot. Wait for exclusive
    // ownership on the ordinary idle poll, without opening the journal.
    pub(crate) fn waiting_for_writer(&mut self, id: &TaskId) -> bool {
        self.operation
            .as_mut()
            .filter(|op| &op.id == id)
            .and_then(|op| op.checkpoint.as_mut())
            .is_some_and(|slot| slot.get().is_some() && Arc::get_mut(slot).is_none())
    }

    pub(crate) fn retire_checkpoint(&mut self) {
        if let Some(operation) = &mut self.operation {
            operation.checkpoint = None;
        }
    }

    pub(crate) fn cancel_io(&mut self) {
        self.retire_checkpoint();
        self.allowed = false;
        self.begin_picker();
        if let Some(operation) = &self.operation {
            operation.cancel();
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.cancel_io();
    }
}

impl Workspace {
    /// Select an optional, public collection for the installed desktop.
    /// Invalid configuration leaves local Files available.
    ///
    /// # Errors
    /// The workspace could not publish the updated Files state.
    pub fn configure_remote(
        &mut self,
        runtime: &mut Runtime,
        input: Option<&str>,
    ) -> Result<(), String> {
        let collection = input
            .and_then(Collection::parse)
            .filter(|_| role::current_role(self, 1) || role::current_role(self, 2));
        if self.remote.collection.as_ref().map(Collection::stamp)
            == collection.as_ref().map(Collection::stamp)
        {
            return Ok(());
        }

        self.remote.cancel_io();
        let was_configured = self.remote.collection.take().is_some();
        self.remote.collection = collection.filter(|_| {
            self.apps.get(&FILES).is_some_and(|files| {
                runtime
                    .message(files.target, &json!({"type": "files_webdav_protocol"}))
                    .is_ok_and(|protocol| protocol == json!({"version": 1}))
            })
        });
        if !was_configured && self.remote.collection.is_none() {
            return Ok(());
        }
        self.publish(runtime).map_err(|_| DENIED.into())
    }
}
