//! Trusted native confirmation for one read of a registered resource.

use cavetto_core::{
    execution::{ConfirmedReadError, HttpReadReview, HttpResponseData, PendingConfirmedHttpRead},
    Core, Subject,
};
use uuid::Uuid;

/// The host resolves this view from the current registration owned by the
/// authenticated subject. An application request supplies only the identifier.
#[derive(Clone, Copy)]
pub(super) struct Registration<'a> {
    pub(super) id: &'a str,
    pub(super) resource: &'a str,
}

pub(super) struct ResourceConfirmation {
    id: Uuid,
    subject: Subject,
    registration: String,
    review: HttpReadReview,
}

impl ResourceConfirmation {
    pub(super) fn open(
        core: &Core,
        subject: &Subject,
        registered: Registration<'_>,
    ) -> Result<Self, ConfirmedReadError> {
        if registered.id.is_empty() {
            return Err(ConfirmedReadError::Denied);
        }
        Ok(Self {
            id: Uuid::new_v4(),
            subject: subject.clone(),
            registration: registered.id.into(),
            review: core.review_http_read(subject, registered.resource)?,
        })
    }

    /// Show the exact installation and resource with the native action's
    /// one-read purpose. Return only the review ID to the confirmation control.
    pub(super) fn disclosure(&self) -> (Uuid, &Subject, Registration<'_>) {
        (
            self.id,
            &self.subject,
            Registration {
                id: &self.registration,
                resource: self.review.resource(),
            },
        )
    }

    pub(super) fn dismiss(slot: &mut Option<Self>, id: Uuid, subject: &Subject) -> bool {
        if !slot
            .as_ref()
            .is_some_and(|review| review.id == id && review.subject == *subject)
        {
            return false;
        }
        drop(slot.take());
        true
    }

    /// Call on the trusted native confirmation turn. Re-resolve the same
    /// registration before consuming the review and queueing its only read.
    pub(super) fn confirm(
        slot: &mut Option<Self>,
        core: &Core,
        native_confirmation: bool,
        id: Uuid,
        subject: &Subject,
        current: Option<Registration<'_>>,
    ) -> Result<ResourceRead, String> {
        if !native_confirmation
            || !slot
                .as_ref()
                .is_some_and(|review| review.id == id && review.subject == *subject)
        {
            return Err(ConfirmedReadError::Denied.to_string());
        }
        let review = slot
            .take()
            .ok_or_else(|| ConfirmedReadError::Retired.to_string())?;
        let current = current
            .filter(|entry| {
                entry.id == review.registration && entry.resource == review.review.resource()
            })
            .ok_or_else(|| ConfirmedReadError::Denied.to_string())?;
        let approved = review.review.confirm().map_err(|error| error.to_string())?;
        let pending =
            core.dispatch_confirmed_http_read(subject, approved, current.resource.into())?;
        Ok(ResourceRead {
            subject: review.subject,
            registration: review.registration,
            pending,
        })
    }
}

/// Keep this only for the current operation. On removal, replacement or
/// retirement, drop the original review and read before allowing another.
pub(super) struct ResourceRead {
    subject: Subject,
    registration: String,
    pending: PendingConfirmedHttpRead,
}

impl ResourceRead {
    pub(super) fn request_id(&self) -> Uuid {
        self.pending.request_id()
    }

    pub(super) fn take(
        &mut self,
        id: Uuid,
        subject: &Subject,
        current: Option<Registration<'_>>,
    ) -> Result<Option<HttpResponseData>, ConfirmedReadError> {
        if id != self.request_id() || *subject != self.subject {
            return Err(ConfirmedReadError::Denied);
        }
        let resource = current
            .filter(|entry| entry.id == self.registration)
            .map(|entry| entry.resource);
        self.pending.try_take_for_resource(subject, resource)
    }

    pub(super) fn cancel(
        &mut self,
        id: Uuid,
        subject: &Subject,
    ) -> Result<bool, ConfirmedReadError> {
        if id != self.request_id() || *subject != self.subject {
            return Err(ConfirmedReadError::Denied);
        }
        self.pending.cancel()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use cavetto_capability_gateway::{GrantScope, CAP_NET_HTTP};
    use cavetto_core::package::{Manifest, ResourceReview};
    use std::{fs, path::PathBuf, sync::mpsc};

    const FIRST: Registration<'static> = Registration {
        id: "first",
        resource: "https://example.invalid/first",
    };
    const SECOND: Registration<'static> = Registration {
        id: "second",
        resource: "https://example.invalid/second",
    };

    pub(in crate::sm_host::desktop) struct TestDirectory(pub(in crate::sm_host::desktop) PathBuf);

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub(in crate::sm_host::desktop) fn fixture() -> (TestDirectory, Core, Subject) {
        let path = std::env::temp_dir().join(format!("cavetto-resource-review-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        let directory = TestDirectory(path);
        let mut core = Core::open(&directory.0).unwrap();
        let mut manifest = Manifest::new("resource-test", "local", 1, 1);
        manifest.resource_review = Some(ResourceReview::V1);
        let bytes = manifest.pack(b"isolated").unwrap();
        core.import_package(&bytes, &cavetto_install::sha256(&bytes))
            .unwrap();
        let subject = core.activate("resource-test", |_| Ok(())).unwrap();
        (directory, core, subject)
    }

    fn grant(core: &Core, subject: &Subject) {
        core.gateway(subject)
            .unwrap()
            .grant(
                subject.generation(),
                CAP_NET_HTTP,
                GrantScope::HostLocked {
                    hosts: vec!["example.invalid".into()],
                },
            )
            .unwrap();
    }

    #[test]
    fn review_requires_the_existing_grant_and_only_current_native_confirmation() {
        let (_directory, core, subject) = fixture();
        assert!(matches!(
            ResourceConfirmation::open(&core, &subject, FIRST),
            Err(ConfirmedReadError::Denied)
        ));
        grant(&core, &subject);

        let first = ResourceConfirmation::open(&core, &subject, FIRST).unwrap();
        let old_id = first.disclosure().0;
        let mut slot = Some(first);
        assert!(ResourceConfirmation::dismiss(&mut slot, old_id, &subject));
        let replacement = ResourceConfirmation::open(&core, &subject, SECOND).unwrap();
        let (id, reviewed_subject, shown) = replacement.disclosure();
        assert_eq!(reviewed_subject, &subject);
        assert_eq!((shown.id, shown.resource), (SECOND.id, SECOND.resource));
        slot = Some(replacement);
        assert!(ResourceConfirmation::confirm(
            &mut slot,
            &core,
            true,
            old_id,
            &subject,
            Some(SECOND)
        )
        .is_err());
        assert!(
            ResourceConfirmation::confirm(&mut slot, &core, false, id, &subject, Some(SECOND))
                .is_err()
        );
        assert_eq!(slot.as_ref().unwrap().disclosure().0, id);
        assert!(
            ResourceConfirmation::confirm(&mut slot, &core, true, id, &subject, Some(FIRST))
                .is_err()
        );
        assert!(slot.is_none());
    }

    #[test]
    fn pending_reads_reject_old_ids_and_cancel_only_the_original_registration() {
        let (_directory, mut core, subject) = fixture();
        grant(&core, &subject);

        // Hold the real execution queue until both reads are retired. No
        // transport is started, including if a checked assertion fails.
        let (release, wait) = mpsc::channel::<()>();
        let blocker = core
            .dispatch(&subject, move |_| {
                let _ = wait.recv();
                Ok(())
            })
            .unwrap();
        let mut withdrawn = Some(ResourceConfirmation::open(&core, &subject, FIRST).unwrap());
        let withdrawn_id = withdrawn.as_ref().unwrap().disclosure().0;
        core.gateway(&subject)
            .unwrap()
            .revoke(subject.generation(), CAP_NET_HTTP)
            .unwrap();
        grant(&core, &subject);
        assert!(ResourceConfirmation::confirm(
            &mut withdrawn,
            &core,
            true,
            withdrawn_id,
            &subject,
            Some(FIRST)
        )
        .is_err());
        assert!(withdrawn.is_none());

        let open_and_confirm = |registered| {
            let mut slot = Some(ResourceConfirmation::open(&core, &subject, registered).unwrap());
            let id = slot.as_ref().unwrap().disclosure().0;
            let read = ResourceConfirmation::confirm(
                &mut slot,
                &core,
                true,
                id,
                &subject,
                Some(registered),
            )
            .unwrap();
            assert!(ResourceConfirmation::confirm(
                &mut slot,
                &core,
                true,
                id,
                &subject,
                Some(registered)
            )
            .is_err());
            read
        };
        let mut first = open_and_confirm(FIRST);
        let mut second = open_and_confirm(SECOND);
        let first_id = first.request_id();
        let second_id = second.request_id();
        assert!(matches!(
            second.cancel(first_id, &subject),
            Err(ConfirmedReadError::Denied)
        ));
        assert!(matches!(
            first.take(first_id, &subject, Some(SECOND)),
            Err(ConfirmedReadError::Denied)
        ));
        assert!(!first.cancel(first_id, &subject).unwrap());
        assert!(second
            .take(second_id, &subject, Some(SECOND))
            .unwrap()
            .is_none());
        assert!(second.cancel(second_id, &subject).unwrap());
        drop(release);
        blocker.wait(std::time::Duration::from_secs(5)).unwrap();

        let mut old_generation = Some(ResourceConfirmation::open(&core, &subject, FIRST).unwrap());
        let old_id = old_generation.as_ref().unwrap().disclosure().0;
        assert!(core.close(subject.app()));
        let replacement = core.activate(subject.app(), |_| Ok(())).unwrap();
        assert!(ResourceConfirmation::confirm(
            &mut old_generation,
            &core,
            true,
            old_id,
            &replacement,
            Some(FIRST)
        )
        .is_err());
        assert!(matches!(
            second.take(second_id, &replacement, Some(SECOND)),
            Err(ConfirmedReadError::Denied)
        ));
    }
}
