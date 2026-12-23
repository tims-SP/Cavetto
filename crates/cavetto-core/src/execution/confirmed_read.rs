//! Spec: docs/specs/capability-and-platform.md (CTR-NETWORK-GATEWAY).
//! Trusted host entry points for a Core-managed installed generation.

use crate::{package::ResourceReview, Core, Running, Subject};
use cavetto_capability_gateway::{AppGateway, HeldHttpResponse, CAP_NET_HTTP};
use std::{fmt, sync::Arc};
use uuid::Uuid;

use super::{ConfirmedHttpRead, ConfirmedReadError, HttpReadReview, HttpResponseData, Pending};

/// A host-owned pending raw read. Poll from the original app's host turn.
/// Dropping an unconsumed result retires the request.
pub struct PendingConfirmedHttpRead {
    subject: Subject,
    gateway: Arc<AppGateway>,
    request: Arc<ConfirmedHttpRead>,
    resource: Arc<str>,
    requires_current_resource: bool,
    pending: Option<Pending<Result<HeldHttpResponse, ConfirmedReadError>>>,
}

/// An already dispatched read bound to its registered resource and recipient
/// execution generation. Dropping it retires an undelivered response.
pub struct PendingRegisteredHttpRead {
    registration_id: Uuid,
    receiver: Subject,
    pending: PendingConfirmedHttpRead,
}

impl fmt::Debug for PendingRegisteredHttpRead {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PendingRegisteredHttpRead")
            .field("registration_id", &self.registration_id)
            .field("request_id", &self.request_id())
            .finish_non_exhaustive()
    }
}

impl PendingRegisteredHttpRead {
    /// The original opaque resource ID.
    pub fn registration_id(&self) -> Uuid {
        self.registration_id
    }

    /// The original one-shot read ID.
    pub fn request_id(&self) -> Uuid {
        self.pending.request_id()
    }

    /// Retire the underlying read before any body is delivered.
    ///
    /// # Errors
    /// Rejects cancellation if its installed generation already retired.
    pub fn cancel(&mut self) -> Result<bool, ConfirmedReadError> {
        self.pending.cancel()
    }
}

impl PendingConfirmedHttpRead {
    /// The request UUID used to correlate the result.
    pub fn request_id(&self) -> Uuid {
        self.request.id()
    }

    /// Take raw bytes for the legacy confirmed read after rechecking approval.
    /// Version 1 uses [Self::try_take_for_resource].
    ///
    /// # Errors
    /// Rejects v1 requests, withdrawn approval, cancellation, stale generations,
    /// transport failure and attempts to take a terminal result twice.
    pub fn try_take(
        &mut self,
        current: &Subject,
    ) -> Result<Option<HttpResponseData>, ConfirmedReadError> {
        if self.requires_current_resource || *current != self.subject {
            return Err(ConfirmedReadError::Denied);
        }
        self.take_current(current)
    }

    /// Take raw bytes for the same subject and original registration.
    /// Resolve the original registration again and pass `None` if it is gone.
    ///
    /// # Errors
    /// Rejects a foreign subject, changed or missing registration, stale
    /// generations, withdrawn approval, cancellation and transport failure.
    pub fn try_take_for_resource(
        &mut self,
        current: &Subject,
        registered_resource: Option<&str>,
    ) -> Result<Option<HttpResponseData>, ConfirmedReadError> {
        if *current != self.subject {
            return Err(ConfirmedReadError::Denied);
        }
        if registered_resource != Some(self.resource.as_ref()) {
            drop(self.cancel());
            return Err(ConfirmedReadError::Denied);
        }
        self.take_current(current)
    }

    fn take_current(
        &mut self,
        current: &Subject,
    ) -> Result<Option<HttpResponseData>, ConfirmedReadError> {
        if !current.is_live() {
            drop(self.cancel());
            return Err(ConfirmedReadError::Retired);
        }
        let result = self
            .pending
            .as_ref()
            .ok_or(ConfirmedReadError::Retired)?
            .try_take();
        let response = match result {
            Ok(None) => return Ok(None),
            Ok(Some(Ok(response))) => response,
            Ok(Some(Err(error))) => {
                // Preserve the worker's terminal error. If its generation
                // already retired, the Gateway has stopped the request.
                drop(self.cancel());
                return Err(error);
            }
            Err(_) => {
                drop(self.cancel());
                return Err(ConfirmedReadError::Retired);
            }
        };
        drop(self.pending.take());
        let response = self
            .gateway
            .take_confirmed_http_response(self.subject.generation(), response)?;
        if !self.subject.is_live() {
            return Err(ConfirmedReadError::Retired);
        }
        Ok(Some(response))
    }

    /// Retire a queued or completed read before the Host receives its result.
    ///
    /// # Errors
    /// Rejects a request whose owning generation has since retired.
    pub fn cancel(&mut self) -> Result<bool, ConfirmedReadError> {
        let Some(pending) = self.pending.take() else {
            return Ok(false);
        };
        // Cancel the lease before dropping a possible held result.
        let cancelled = self
            .gateway
            .cancel_confirmed_http_read(self.subject.generation(), &self.request);
        drop(pending);
        cancelled
    }
}

impl Drop for PendingConfirmedHttpRead {
    fn drop(&mut self) {
        // A retired generation was already shut down and needs no second cancel.
        drop(self.cancel());
    }
}


impl Core {
    fn confirmed_http_owner(
        &self,
        subject: &Subject,
    ) -> Result<(&Running, bool), ConfirmedReadError> {
        self.running
            .get(subject.app())
            .filter(|running| running.subject == *subject && subject.is_live())
            .and_then(|running| {
                let manifest = running.manifest.as_ref()?;
                let review_v1 = manifest.resource_review == Some(ResourceReview::V1);
                (review_v1 || manifest.capabilities.iter().any(|id| id == CAP_NET_HTTP))
                    .then_some((running, review_v1))
            })
            .ok_or(ConfirmedReadError::Denied)
    }

    /// Review one exact resource for an installed app already owned by Core.
    /// Resolve `resource` from the host's current registration. The returned
    /// review stays with the trusted host until explicit confirmation.
    ///
    /// # Errors
    /// Rejects foreign or retired subjects, absent declarations and resources
    /// outside the current Gateway policy.
    pub fn review_http_read(
        &self,
        subject: &Subject,
        resource: &str,
    ) -> Result<HttpReadReview, ConfirmedReadError> {
        let (running, _) = self.confirmed_http_owner(subject)?;
        running.gateway.review_http_read(subject.generation(), resource)
    }

    /// Queue an approved resource on its original installed execution owner.
    /// The caller retains the resulting pending request until it delivers or cancels it.
    ///
    /// # Errors
    /// Rejects foreign or undeclared subjects and a closed or full execution queue.
    pub fn dispatch_confirmed_http_read(
        &self,
        subject: &Subject,
        request: ConfirmedHttpRead,
        resource: String,
    ) -> Result<PendingConfirmedHttpRead, String> {
        let (running, review_v1) = self
            .confirmed_http_owner(subject)
            .map_err(|error| error.to_string())?;
        let gateway = running.gateway.clone();
        let request = Arc::new(request);
        let resource: Arc<str> = resource.into();
        let queued = request.clone();
        let queued_resource = resource.clone();
        let pending = self.dispatch(subject, move |execution| {
            let admission = if review_v1 {
                execution
                    .is_live()
                    .then_some(())
                    .ok_or(ConfirmedReadError::Retired)
            } else {
                execution
                    .check_declaration(CAP_NET_HTTP)
                    .map_err(|_| ConfirmedReadError::Denied)
            };
            let outcome = admission.and_then(|()| {
                execution.gateway.read_confirmed_http_for_delivery(
                    execution.subject.generation(),
                    &queued,
                    &queued_resource,
                )
            });
            Ok(outcome)
        })?;
        Ok(PendingConfirmedHttpRead {
            subject: subject.clone(),
            gateway,
            request,
            resource,
            requires_current_resource: review_v1,
            pending: Some(pending),
        })
    }

    /// Bind a dispatched, approved read to the original registration and VM.
    /// Supply the registration ID retained by the trusted approval caller.
    ///
    /// # Errors
    /// Rejects foreign, retired or unregistered inputs and a substituted URL.
    pub fn bind_registered_http_read(
        &self,
        owner: &Subject,
        receiver: &Subject,
        registration_id: Uuid,
        pending: PendingConfirmedHttpRead,
    ) -> Result<PendingRegisteredHttpRead, ConfirmedReadError> {
        let resource = self
            .registered_http_resource(owner, registration_id)
            .map_err(|_| ConfirmedReadError::Denied)?;
        if pending.subject != *owner
            || !pending.requires_current_resource
            || !receiver.is_live()
            || pending.resource.as_ref() != resource.exact_url()
        {
            return Err(ConfirmedReadError::Denied);
        }
        Ok(PendingRegisteredHttpRead {
            registration_id,
            receiver: receiver.clone(),
            pending,
        })
    }

    /// Take the response for the original registration and recipient once.
    ///
    /// # Errors
    /// Rejects foreign recipients and missing registrations, and applies the
    /// underlying generation and approval checks before releasing bytes.
    pub fn try_take_registered_http_read(
        &self,
        owner: &Subject,
        receiver: &Subject,
        pending: &mut PendingRegisteredHttpRead,
    ) -> Result<Option<HttpResponseData>, ConfirmedReadError> {
        if *receiver != pending.receiver || *owner != pending.pending.subject {
            return Err(ConfirmedReadError::Denied);
        }
        if !receiver.is_live() {
            drop(pending.cancel());
            return Err(ConfirmedReadError::Retired);
        }
        let resource = self
            .registered_http_resource(owner, pending.registration_id)
            .ok()
            .map(|resource| resource.exact_url());
        pending.pending.try_take_for_resource(owner, resource)
    }

    /// Withdraw one read without waiting behind it in the app's execution queue.
    /// The host also retires its pending result before making this call.
    ///
    /// # Errors
    /// Rejects subjects or requests outside the current installed generation.
    pub fn cancel_confirmed_http_read(
        &self,
        subject: &Subject,
        request: &ConfirmedHttpRead,
    ) -> Result<bool, ConfirmedReadError> {
        let (running, _) = self.confirmed_http_owner(subject)?;
        running
            .gateway
            .cancel_confirmed_http_read(subject.generation(), request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::Manifest;
    use cavetto_capability_gateway::GrantScope;
    use std::{
        sync::{mpsc, Arc},
        time::Duration,
    };

    const RESOURCE: &str = "https://example.org/isolated";
    const WAIT: Duration = Duration::from_secs(5);

    fn install(core: &mut Core, app: &str, declare: bool) -> Subject {
        let mut manifest = Manifest::new(app, "test-host", 1, 1);
        if declare {
            manifest.capabilities.push(CAP_NET_HTTP.into());
        }
        let bytes = manifest.pack(b"isolated source").unwrap();
        core.import_package(&bytes, &cavetto_install::sha256(&bytes))
            .unwrap();
        core.activate(app, |release| {
            assert_eq!(release.publisher, "test-host");
            Ok(())
        })
        .unwrap()
    }

    fn grant_fixture(core: &Core, subject: &Subject) {
        core.gateway(subject)
            .unwrap()
            .grant(
                subject.generation(),
                CAP_NET_HTTP,
                GrantScope::HostLocked {
                    hosts: vec!["example.org".into()],
                },
            )
            .unwrap();
    }

    #[test]
    fn workspace_resource_review_requires_opt_in_and_the_live_registration() {
        const REGISTERED: &str = "https://example.org/workspace-a";
        const ANOTHER: &str = "https://example.org/workspace-b";
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let mut manifest = Manifest::new("workspace-resource", "test-host", 3, 1);
        manifest.capabilities.push("file.picker".into());
        manifest.resource_review = Some(crate::package::ResourceReview::V1);
        let package = manifest.pack(b"isolated workspace resource").unwrap();
        core.import_package(&package, &cavetto_install::sha256(&package))
            .unwrap();
        let subject = core.activate(&manifest.app, |_| Ok(())).unwrap();

        let mut legacy = manifest.clone();
        legacy.app = "workspace-legacy".into();
        legacy.version = 2;
        legacy.resource_review = None;
        let legacy_package = legacy.pack(b"isolated legacy workspace").unwrap();
        core.import_package(&legacy_package, &cavetto_install::sha256(&legacy_package))
            .unwrap();
        let legacy = core.activate(&legacy.app, |_| Ok(())).unwrap();
        grant_fixture(&core, &legacy);
        assert_eq!(
            core.review_http_read(&legacy, REGISTERED).unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert_eq!(
            core.review_http_read(&subject, REGISTERED).unwrap_err(),
            ConfirmedReadError::Denied
        );
        grant_fixture(&core, &subject);
        let review = core.review_http_read(&subject, REGISTERED).unwrap();
        assert_eq!(review.resource(), REGISTERED);
        drop(review);
        let gateway = core.gateway(&subject).unwrap();
        assert_eq!(
            gateway.permissions().generation_handle_count(subject.generation()),
            0
        );

        let approved = core
            .review_http_read(&subject, REGISTERED)
            .unwrap()
            .confirm()
            .unwrap();
        let mut mismatched = core
            .dispatch_confirmed_http_read(&subject, approved, ANOTHER.into())
            .unwrap();
        core.dispatch(&subject, |_| Ok(()))
            .unwrap()
            .wait(WAIT)
            .unwrap();
        assert_eq!(
            mismatched
                .try_take_for_resource(&subject, Some(ANOTHER))
                .unwrap_err(),
            ConfirmedReadError::Denied
        );

        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (unblock_tx, unblock_rx) = mpsc::channel();
        let blocker = core
            .dispatch(&subject, move |_| {
                ready_tx.send(()).map_err(|error| error.to_string())?;
                unblock_rx
                    .recv_timeout(WAIT)
                    .map_err(|error| error.to_string())
            })
            .unwrap();
        ready_rx.recv_timeout(WAIT).unwrap();

        let approved = core
            .review_http_read(&subject, REGISTERED)
            .unwrap()
            .confirm()
            .unwrap();
        let mut removed = core
            .dispatch_confirmed_http_read(&subject, approved, REGISTERED.into())
            .unwrap();
        assert_eq!(
            removed.try_take(&subject).unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert_eq!(
            removed.try_take_for_resource(&legacy, None).unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert!(removed
            .try_take_for_resource(&subject, Some(REGISTERED))
            .unwrap()
            .is_none());
        assert_eq!(
            removed.try_take_for_resource(&subject, None).unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert_eq!(
            removed
                .try_take_for_resource(&subject, Some(REGISTERED))
                .unwrap_err(),
            ConfirmedReadError::Retired
        );

        let approved = core
            .review_http_read(&subject, REGISTERED)
            .unwrap()
            .confirm()
            .unwrap();
        let mut revoked = core
            .dispatch_confirmed_http_read(&subject, approved, REGISTERED.into())
            .unwrap();
        gateway.revoke(subject.generation(), CAP_NET_HTTP).unwrap();
        grant_fixture(&core, &subject);
        unblock_tx.send(()).unwrap();
        blocker.wait(WAIT).unwrap();
        core.dispatch(&subject, |_| Ok(()))
            .unwrap()
            .wait(WAIT)
            .unwrap();
        assert_eq!(
            revoked
                .try_take_for_resource(&subject, Some(REGISTERED))
                .unwrap_err(),
            ConfirmedReadError::Retired
        );
    }

    #[test]
    fn registered_delivery_rejects_other_vm_and_removed_id_with_same_url() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let mut manifest = Manifest::new("resource-owner", "test-host", 3, 1);
        manifest.resource_review = Some(ResourceReview::V1);
        let bytes = manifest.pack(b"isolated registration").unwrap();
        core.import_package(&bytes, &cavetto_install::sha256(&bytes))
            .unwrap();
        let owner = core.activate(&manifest.app, |_| Ok(())).unwrap();
        let receiver = install(&mut core, "resource-vm", false);
        let other = install(&mut core, "different-vm", false);
        grant_fixture(&core, &owner);

        let candidates = core
            .replace_http_resource_registrations(&owner, &[("first", RESOURCE), ("second", RESOURCE)])
            .unwrap();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::channel();
        let blocker = core
            .dispatch(&owner, move |_| {
                ready_tx.send(()).map_err(|error| error.to_string())?;
                release_rx
                    .recv_timeout(WAIT)
                    .map_err(|error| error.to_string())
            })
            .unwrap();
        ready_rx.recv_timeout(WAIT).unwrap();

        let confirmed = core
            .review_http_read(&owner, RESOURCE)
            .unwrap()
            .confirm()
            .unwrap();
        let request_id = confirmed.id();
        let pending = core
            .dispatch_confirmed_http_read(&owner, confirmed, RESOURCE.into())
            .unwrap();
        let mut read = core
            .bind_registered_http_read(&owner, &receiver, candidates[0].id(), pending)
            .unwrap();
        assert_eq!(read.request_id(), request_id);
        assert_eq!(read.registration_id(), candidates[0].id());
        assert_eq!(
            core.try_take_registered_http_read(&owner, &other, &mut read)
                .unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert!(core
            .try_take_registered_http_read(&owner, &receiver, &mut read)
            .unwrap()
            .is_none());

        let remaining = core
            .replace_http_resource_registrations(&owner, &[("second", RESOURCE)])
            .unwrap();
        assert_eq!(remaining[0].id(), candidates[1].id());
        assert_eq!(
            core.try_take_registered_http_read(&owner, &receiver, &mut read)
                .unwrap_err(),
            ConfirmedReadError::Denied
        );
        release_tx.send(()).unwrap();
        blocker.wait(WAIT).unwrap();
        core.dispatch(&owner, |_| Ok(()))
            .unwrap()
            .wait(WAIT)
            .unwrap();
        assert_eq!(
            core.gateway(&owner)
                .unwrap()
                .permissions()
                .generation_handle_count(owner.generation()),
            0
        );
    }

    #[test]
    fn confirmed_read_host_uses_the_exact_current_installation() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let original = install(&mut core, "resource-reader", true);
        let neighbor = install(&mut core, "resource-neighbor", true);
        let undeclared = install(&mut core, "resource-undeclared", false);

        grant_fixture(&core, &undeclared);
        assert_eq!(
            core.review_http_read(&undeclared, RESOURCE).unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert_eq!(
            core.review_http_read(&original, RESOURCE).unwrap_err(),
            ConfirmedReadError::Denied
        );

        grant_fixture(&core, &original);
        grant_fixture(&core, &neighbor);
        let review = core.review_http_read(&original, RESOURCE).unwrap();
        assert_eq!(review.resource(), RESOURCE);
        let confirmed = review.confirm().unwrap();
        assert_eq!(
            core.cancel_confirmed_http_read(&neighbor, &confirmed)
                .unwrap_err(),
            ConfirmedReadError::Denied
        );
        let reloaded = core.reload(&original, |_| Ok(())).unwrap();
        assert_ne!(reloaded, original);
        assert_eq!(
            core.review_http_read(&original, RESOURCE).unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert_eq!(
            core.cancel_confirmed_http_read(&reloaded, &confirmed)
                .unwrap_err(),
            ConfirmedReadError::Denied
        );
    }

    #[test]
    fn confirmed_delivery_core_rejects_a_substituted_resource_before_transport() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let subject = install(&mut core, "resource-reader", true);
        grant_fixture(&core, &subject);
        let confirmed = core
            .review_http_read(&subject, RESOURCE)
            .unwrap()
            .confirm()
            .unwrap();
        let request_id = confirmed.id();
        let mut pending = core
            .dispatch_confirmed_http_read(
                &subject,
                confirmed,
                "https://example.org/another-resource".into(),
            )
            .unwrap();

        core.dispatch(&subject, |_| Ok(())).unwrap().wait(WAIT).unwrap();
        assert_eq!(pending.request_id(), request_id);
        assert_eq!(
            pending.try_take(&subject).unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert_eq!(
            pending.try_take(&subject).unwrap_err(),
            ConfirmedReadError::Retired
        );
    }

    #[test]
    fn confirmed_delivery_core_can_cancel_before_the_installed_worker_reads() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let subject = install(&mut core, "resource-reader", true);
        let neighbor = install(&mut core, "resource-neighbor", true);
        grant_fixture(&core, &subject);

        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::channel();
        let blocker = core
            .dispatch(&subject, move |_| {
                ready_tx.send(()).map_err(|error| error.to_string())?;
                release_rx
                    .recv_timeout(WAIT)
                    .map_err(|error| error.to_string())
            })
            .unwrap();
        ready_rx.recv_timeout(WAIT).unwrap();

        let confirmed = core
            .review_http_read(&subject, RESOURCE)
            .unwrap()
            .confirm()
            .unwrap();
        let mut pending = core
            .dispatch_confirmed_http_read(&subject, confirmed, RESOURCE.into())
            .unwrap();
        assert_eq!(
            pending.try_take(&neighbor).unwrap_err(),
            ConfirmedReadError::Denied
        );
        assert!(pending.try_take(&subject).unwrap().is_none());
        assert!(pending.cancel().unwrap());
        assert!(!pending.cancel().unwrap());
        release_tx.send(()).unwrap();
        blocker.wait(WAIT).unwrap();
        core.dispatch(&subject, |_| Ok(())).unwrap().wait(WAIT).unwrap();
        assert_eq!(
            pending.try_take(&subject).unwrap_err(),
            ConfirmedReadError::Retired
        );
        assert_eq!(
            core.gateway(&subject)
                .unwrap()
                .permissions()
                .generation_handle_count(subject.generation()),
            0
        );
    }

    #[test]
    fn confirmed_read_host_cancels_before_the_installed_worker_reads() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let subject = install(&mut core, "resource-reader", true);
        grant_fixture(&core, &subject);
        let confirmed = Arc::new(
            core.review_http_read(&subject, RESOURCE)
                .unwrap()
                .confirm()
                .unwrap(),
        );

        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::channel();
        let blocker = core
            .dispatch(&subject, move |_| {
                ready_tx.send(()).map_err(|error| error.to_string())?;
                release_rx
                    .recv_timeout(WAIT)
                    .map_err(|error| error.to_string())
            })
            .unwrap();
        ready_rx.recv_timeout(WAIT).unwrap();

        let queued = confirmed.clone();
        let result = core
            .dispatch(&subject, move |execution| {
                Ok(execution.read_confirmed_http(&queued, RESOURCE).unwrap_err())
            })
            .unwrap();
        assert!(core
            .cancel_confirmed_http_read(&subject, &confirmed)
            .unwrap());
        release_tx.send(()).unwrap();
        blocker.wait(WAIT).unwrap();
        assert_eq!(result.wait(WAIT).unwrap(), ConfirmedReadError::Retired);
    }
}
