use super::*;
use cavetto_core::tasks::{SaveError, Status, TaskId};
use std::sync::atomic::Ordering;

impl Operation {
    pub(super) fn cancel(&self) {
        self.authorized.store(false, Ordering::Release);
        let _ = self.create.cancel();
        let _ = self.readback.cancel();
    }

    fn current(&self) -> bool {
        self.create.check_authority().is_ok()
            && self.readback.check_authority().is_ok()
            && self.authorized.load(Ordering::Acquire)
    }
}

impl Workspace {
    pub(crate) fn finish_remote(&mut self, id: &TaskId, status: &Status) -> bool {
        if matches!(
            status,
            Status::Accepted | Status::Running | Status::CancellationRequested
        ) {
            return false;
        }
        if !self.remote.owns(id) {
            if matches!(status, Status::ExternalSucceeded(_)) {
                self.status = "Save unconfirmed. Check the destination before retrying.".into();
                return true;
            }
            return false;
        }
        let Some(operation) = self.remote.operation.take() else {
            return false;
        };
        self.remote.check = None;
        let same_owner = self.remote_live()
            && operation.owner.is_live()
            && self
                .apps
                .get(&FILES)
                .is_some_and(|app| app.subject == operation.owner);
        let live = same_owner && operation.authorized.load(Ordering::Acquire);
        let checkpoint = operation.checkpoint.as_ref().and_then(|slot| slot.get());
        let checkpoint = checkpoint.filter(|record| {
            // A user stop retires both HTTP requests. Only an interrupted
            // create with a matching unknown journal may offer a fresh GET.
            let interrupted = same_owner
                && matches!(status, Status::Failed(SaveError::UnknownOutcome))
                && record.outcome == journal::Outcome::Unknown;
            (live || interrupted)
                && matches!(
                    record.outcome,
                    journal::Outcome::Unknown | journal::Outcome::Saved
                )
                && self
                    .remote
                    .collection
                    .as_ref()
                    .is_some_and(|collection| collection.stamp() == record.collection)
                && !matches!(
                    status,
                    Status::Failed(SaveError::Conflict) | Status::Cancelled
                )
        });
        let (receipt, message) = match status {
            Status::ExternalSucceeded(result) if live && operation.current() => (
                json!({
                    "status": "saved",
                    "bytes": result.bytes,
                    "sha256": &result.sha256,
                }),
                "Saved. Open Files for the receipt.",
            ),
            Status::Failed(SaveError::Conflict) if live && operation.current() => (
                json!({"status": "conflict"}),
                "Already exists. Existing file unchanged.",
            ),
            Status::Cancelled => (json!({"status": "cancelled"}), "Save cancelled"),
            Status::Failed(error)
                if !matches!(error, SaveError::UnknownOutcome | SaveError::Conflict)
                    && checkpoint.is_none() =>
            {
                (json!({"status": "failed"}), "Save failed")
            }
            _ => {
                if let Some(record) = checkpoint {
                    if let Ok(id) = self.remote.next_id() {
                        self.remote.check = Some(Check {
                            id,
                            owner: operation.owner.clone(),
                            record: record.clone(),
                        });
                    }
                }
                (
                    json!({"status": "unknown"}),
                    "Save unconfirmed. Check the destination before retrying.",
                )
            }
        };
        operation.cancel();
        self.remote.receipt = Some(receipt);
        self.status = message.into();
        true
    }
}
