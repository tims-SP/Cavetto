use super::*;
use crate::{provider_access::Link, Runtime, Workspace, BOARD, FILES};

impl Workspace {
    pub(super) fn prepare_upload(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        if !self.remote.allowed
            || !self.remote_enabled()
            || !self.remote_live()
            || self.saving()
            || self.remote.pending.is_some()
            || self.remote.operation.is_some()
            || self.remote.check.is_some()
            || self.remote.verification.is_some()
            || self.remote.offer.is_none()
        {
            return Err(DENIED.into());
        }

        let collection = self.remote.collection.clone().ok_or(DENIED)?;
        let caller = self.apps.get(&BOARD).ok_or(DENIED)?.subject.clone();
        let files = self.apps.get(&FILES).ok_or(DENIED)?;
        let owner = files.subject.clone();
        let target = files.target;
        let picker = self.picker.as_ref().ok_or(DENIED)?;
        let link = picker.link;
        let title = picker.title.clone();
        let storage_allowed = picker.storage.permits(&caller)
            && picker
                .source_storage
                .as_ref()
                .is_none_or(|(subject, lease)| lease.permits(subject));

        if !storage_allowed
            || self.save_provider().as_ref().ok() != Some(&owner)
            || !self.provider_allowed(Link::Save)
            || !self.provider_allowed(link)
        {
            self.remote.offer = None;
            self.cancel();
            return Err(DENIED.into());
        }

        let picker = self.picker.take().ok_or(DENIED)?;
        self.remote.offer = None;
        let accepted = self.core.exchange().accept_save(&owner, picker.request);
        self.core.exchange().release(&picker.lease);
        if let Some((subject, resource)) = &picker.offer {
            let _ = self.core.exchange().unpublish(subject, resource);
        }
        let data = accepted.map_err(|_| DENIED)?;
        let bytes = data.len();
        let text = std::str::from_utf8(&data).map_err(|_| DENIED)?;
        let sha256 = sha256_hex(&data);
        let create_plan =
            plan::plan(runtime, target, &sha256, bytes, "create").map_err(|_| DENIED)?;
        let readback_plan =
            plan::plan(runtime, target, &sha256, bytes, "readback").map_err(|_| DENIED)?;
        if create_plan.name != readback_plan.name {
            return Err(DENIED.into());
        }
        let resource = collection.resource(&create_plan.name).ok_or(DENIED)?;
        let create = self
            .core
            .review_http_create(&owner, &resource, text.to_owned())
            .map_err(|_| DENIED)?;
        let readback = self
            .core
            .review_http_readback(&owner, &resource)
            .map_err(|_| DENIED)?;
        let id = self.remote.next_id().map_err(|_| DENIED)?;
        self.remote.pending = Some(Pending {
            id,
            kind: Approval::Upload(Box::new(Upload {
                caller,
                owner,
                storage: picker.storage,
                source_storage: picker.source_storage,
                link,
                data,
                create,
                readback,
                create_plan,
                readback_plan,
                sha256,
                collection: collection.stamp(),
                title,
            })),
        });
        Ok(())
    }
}
