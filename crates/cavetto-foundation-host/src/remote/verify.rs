use super::*;
use serde_json::json;
use std::sync::{mpsc, Arc};

impl Workspace {
    fn remote_check_active(&self, owner: &Subject, record: &journal::Record) -> bool {
        self.remote_enabled()
            && owner.is_live()
            && self
                .apps
                .get(&FILES)
                .is_some_and(|app| &app.subject == owner)
            && self.remote_live()
            && self.picker.is_none()
            && !self.saving()
            && self.library.request.is_none()
            && self.remote.pending.is_none()
            && self.remote.operation.is_none()
            && self
                .remote
                .collection
                .as_ref()
                .is_some_and(|collection| collection.stamp() == record.collection)
    }

    fn remote_check_current(&self, owner: &Subject, record: &journal::Record) -> bool {
        self.remote_check_active(owner, record)
            && self
                .core
                .data_dir(owner)
                .is_ok_and(|root| journal::is_current(&root, record))
    }

    pub(super) fn verify_remote(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        let Check { owner, record, .. } = self.remote.check.take().ok_or(DENIED)?;
        if self.remote.verification.is_some() || !self.remote_check_current(&owner, &record) {
            return Err(DENIED.into());
        }
        let target = self.apps.get(&FILES).ok_or(DENIED)?.target;
        let plan = plan::plan(runtime, target, &record.sha256, record.bytes, "verify")
            .map_err(|_| DENIED)?;
        let resource = self
            .remote
            .collection
            .as_ref()
            .and_then(|collection| collection.resource(&plan.name))
            .ok_or(DENIED)?;
        let review = self
            .core
            .review_http_readback(&owner, &resource)
            .map_err(|_| DENIED)?;
        if review.resource() != resource.as_str() || !self.remote_check_current(&owner, &record) {
            return Err(DENIED.into());
        }
        let root = self.core.data_dir(&owner).map_err(|_| DENIED)?.to_owned();
        let read = Arc::new(review.confirm().map_err(|_| DENIED)?);
        let request = Arc::clone(&read);
        let expected = record.clone();
        let worker_owner = owner.clone();
        let success_status = plan.success_status;
        let (sender, result) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("files-remote-verify".into())
            .spawn(move || {
                let matched = worker_owner.is_live()
                    && request.check_authority().is_ok()
                    && journal::is_current(&root, &expected)
                    && request.execute().is_ok_and(|response| {
                        response.status == success_status
                            && !response.truncated
                            && response.bytes_read == expected.bytes
                            && response.body.len() == expected.bytes
                            && sha256_hex(response.body.as_bytes()) == expected.sha256
                    })
                    && worker_owner.is_live()
                    && request.check_authority().is_ok();
                let _ = sender.send(matched);
            });
        if worker.is_err() {
            let _ = read.cancel();
            return Err(DENIED.into());
        }
        self.remote.receipt = None;
        self.remote.verification = Some(Verification {
            owner,
            record,
            read,
            result,
        });
        self.remote.notice = Some("Checking the current remote content.".into());
        Ok(())
    }

    pub(crate) fn poll_remote_check(&mut self) -> bool {
        let Some(verification) = self.remote.verification.take() else {
            return false;
        };
        if !self.remote_check_active(&verification.owner, &verification.record)
            || verification.read.check_authority().is_err()
        {
            let _ = verification.read.cancel();
            self.remote.notice = None;
            self.remote.receipt = None;
            return true;
        }
        let matched = match verification.result.try_recv() {
            Ok(matched) => matched,
            Err(mpsc::TryRecvError::Empty) => {
                self.remote.verification = Some(verification);
                return false;
            }
            Err(mpsc::TryRecvError::Disconnected) => false,
        };
        let current = self.remote_check_current(&verification.owner, &verification.record)
            && verification.read.check_authority().is_ok();
        let _ = verification.read.cancel();
        self.remote.receipt = None;
        if !current {
            self.remote.notice = None;
        } else if matched {
            self.remote.receipt = Some(json!({
                "status": "recovered",
                "sha256": verification.record.sha256,
                "bytes": verification.record.bytes
            }));
            self.remote.notice = Some(
                "The current remote content matches the record. This does not confirm that the original upload succeeded.".into(),
            );
        } else {
            self.remote.notice = Some(
                "Could not confirm that the current remote content matches the record.".into(),
            );
        }
        true
    }
}
