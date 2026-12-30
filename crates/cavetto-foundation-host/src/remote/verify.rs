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

    pub(super) fn verify_remote(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        let check = self.remote.check.as_ref().ok_or(DENIED)?;
        let owner = check.owner.clone();
        let record = check.record.clone();
        if self.remote.verification.is_some() || !self.remote_check_active(&owner, &record) {
            return Err(DENIED.into());
        }
        let root = self.core.data_dir(&owner).map_err(|_| DENIED)?;
        // Never spend a click on a busy journal or queue a delayed GET.
        // Renew only the same offer for a new gesture, but retire a replaced file.
        let lease = match journal::acquire(&root) {
            Ok(lease) => lease,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                let id = self.remote.next_id()?;
                self.remote.check = Some(Check { id, owner, record });
                self.remote.notice = Some("Files is busy. Choose Check remote copy again.".into());
                return Ok(());
            }
            Err(_) => {
                self.remote.check = None;
                return Err(DENIED.into());
            }
        };
        if !journal::matches_locked(&root, &record, &lease) {
            self.remote.check = None;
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
        if review.resource() != resource.as_str()
            || !self.remote_check_active(&owner, &record)
            || !journal::matches_locked(&root, &record, &lease)
        {
            self.remote.check = None;
            return Err(DENIED.into());
        }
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
                    && journal::matches_locked(&root, &expected, &lease)
                    && request.execute().is_ok_and(|response| {
                        response.status == success_status
                            && !response.truncated
                            && response.bytes_read == expected.bytes
                            && response.body.len() == expected.bytes
                            && sha256_hex(response.body.as_bytes()) == expected.sha256
                    })
                    && worker_owner.is_live()
                    && request.check_authority().is_ok();
                // The receiver independently reacquires before presenting a result.
                drop(lease);
                let _ = sender.send((matched, std::time::Instant::now()));
            });
        if worker.is_err() {
            let _ = read.cancel();
            return Err(DENIED.into());
        }
        self.remote.check = None;
        self.remote.receipt = None;
        self.remote.verification = Some(Verification {
            owner,
            record,
            read,
            result,
            completed: None,
        });
        self.remote.notice = Some("Checking the current remote content.".into());
        Ok(())
    }

    pub(crate) fn poll_remote_check(&mut self) -> bool {
        let Some(mut verification) = self.remote.verification.take() else {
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
        let (matched, finished) = match verification.completed.take() {
            Some(result) => result,
            None => match verification.result.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => {
                    self.remote.verification = Some(verification);
                    return false;
                }
                Err(mpsc::TryRecvError::Disconnected) => (false, std::time::Instant::now()),
            },
        };
        // Never retain a writer lease across UI turns. Only repeat the
        // local identity check, and never publish a result after a long pause.
        let current = self
            .core
            .data_dir(&verification.owner)
            .ok()
            .map(|root| journal::is_current(&root, &verification.record));
        let busy = matches!(&current, Some(Err(e)) if e.kind() == std::io::ErrorKind::WouldBlock);
        let active = self.remote_check_active(&verification.owner, &verification.record)
            && verification.read.check_authority().is_ok();
        let expired = finished.elapsed() >= provider::REQUEST_TIMEOUT;
        if active && busy && !expired {
            verification.completed = Some((matched, finished));
            self.remote.verification = Some(verification);
            return false;
        }
        let _ = verification.read.cancel();
        self.remote.receipt = None;
        if !active || (!busy && !matches!(current, Some(Ok(true)))) {
            self.remote.notice = None;
        } else if expired {
            self.remote.notice = Some("Check expired. Choose Check remote copy again.".into());
            if let Ok(id) = self.remote.next_id() {
                self.remote.check = Some(Check {
                    id,
                    owner: verification.owner,
                    record: verification.record,
                });
            }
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
