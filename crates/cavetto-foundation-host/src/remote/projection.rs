use super::*;

impl Workspace {
    pub(crate) fn remote_payload(&mut self, payload: &mut Value) {
        let Some(frame) = payload.as_object_mut() else {
            return;
        };
        if !self.remote_enabled() {
            self.remote.pending = None;
            self.remote.offer = None;
            return;
        }
        let Some(collection) = self.remote.collection.as_ref() else {
            return;
        };
        let label = collection.label().to_owned();
        let review = self.remote.pending.as_ref().and_then(|pending| {
            if !self.remote_permitted(&Intent::Confirm(pending.id.clone())) {
                return None;
            }
            Some(match &pending.kind {
                Approval::Update(_) => json!({
                    "id": pending.id,
                    "label": label,
                    "step": "update",
                }),
                Approval::Allow(_) => json!({
                    "id": pending.id,
                    "label": label,
                    "step": "allow",
                }),
                Approval::Upload(upload) => json!({
                    "id": pending.id,
                    "label": label,
                    "step": "upload",
                    "title": upload.title,
                    "name": upload.create_plan.name,
                    "bytes": upload.data.len(),
                }),
            })
        });
        if self.remote.pending.is_some() && review.is_none() {
            self.remote.pending = None;
        }
        let access = if self.remote.allowed {
            "revoke"
        } else {
            "allow"
        };
        if self.remote_permitted(&Intent::Access(access.to_owned())) {
            frame.insert("webdavAccess".into(), json!(access));
        }
        let live = self.remote.allowed && self.remote_live();
        if !self.remote.allowed || live {
            if let Some(notice) = &self.remote.notice {
                frame.insert("remoteNotice".into(), json!(notice));
            }
        }
        if live {
            if let Some(receipt) = &self.remote.receipt {
                frame.insert("receipt".into(), receipt.clone());
                frame.insert("remoteReceipt".into(), Value::Bool(true));
            }
        }
        if let Some(review) = review {
            if !self.remote.allowed || live {
                frame.insert("remoteReview".into(), review);
            } else {
                self.remote.pending = None;
            }
            self.remote.offer = None;
            return;
        }
        if !live {
            self.remote.offer = None;
            return;
        }
        if let Some(picker) = &self.picker {
            if self.saving()
                || self.library.request.is_some()
                || self.remote.operation.is_some()
                || self.remote.verification.is_some()
                || !self.apps.get(&BOARD).is_some_and(|app| {
                    app.subject.is_live() && picker.storage.permits(&app.subject)
                })
                || !picker
                    .source_storage
                    .as_ref()
                    .is_none_or(|(owner, lease)| owner.is_live() && lease.permits(owner))
                || !self.save_provider().is_ok_and(|owner| {
                    self.apps
                        .get(&FILES)
                        .is_some_and(|app| app.subject == owner)
                })
            {
                self.remote.offer = None;
                return;
            }
            if self.remote.offer.is_none() {
                self.remote.offer = self.remote.next_id().ok();
            }
            if let Some(id) = &self.remote.offer {
                frame.insert(
                    "remoteOffer".into(),
                    json!({
                        "id": id,
                        "label": label,
                        "reviewRequired": true,
                    }),
                );
            }
            return;
        }
        self.remote.offer = None;
        let Some(check) = &self.remote.check else {
            return;
        };
        if !check.owner.is_live()
            || !self
                .apps
                .get(&FILES)
                .is_some_and(|app| app.subject == check.owner)
            || collection.stamp() != check.record.collection
        {
            self.remote.check = None;
            return;
        }
        let key = match &self.remote.receipt {
            Some(receipt) if receipt.get("status").and_then(Value::as_str) == Some("unknown") => {
                "remoteCheck"
            }
            None => "remoteCheckpoint",
            Some(_) => return,
        };
        if self.remote_permitted(&Intent::Check(check.id.clone())) {
            frame.insert(key.into(), json!({"id": check.id, "label": label}));
        }
    }

    pub(super) fn refresh_remote_check(&mut self) {
        if self.remote.receipt.is_some() {
            return;
        }
        if !self.remote_enabled() || !self.remote_live() {
            self.remote.check = None;
            return;
        }
        let Some(collection) = self.remote.collection.as_ref() else {
            self.remote.check = None;
            return;
        };
        let Some(files) = self.apps.get(&FILES) else {
            self.remote.check = None;
            return;
        };
        let owner = files.subject.clone();
        let stamp = collection.stamp();
        if self.remote.check.as_ref().is_some_and(|check| {
            check.owner == owner && check.record.collection == stamp && owner.is_live()
        }) {
            return;
        }
        self.remote.check = None;
        let Ok(root) = self.core.data_dir(&owner) else {
            return;
        };
        let Some(record) = journal::latest(&root, &stamp) else {
            return;
        };
        if !owner.is_live() || record.collection != stamp {
            return;
        }
        let Ok(id) = self.remote.next_id() else {
            return;
        };
        self.remote.check = Some(Check { id, owner, record });
    }
}
