//! Spec: docs/specs/capability-and-platform.md (CTR-NETWORK-GATEWAY).
//! Trusted host entry points for a Core-managed installed generation.

use crate::{Core, Running, Subject};
use cavetto_capability_gateway::{AppGateway, HeldHttpResponse, CAP_NET_HTTP};
use std::sync::Arc;
use uuid::Uuid;

use super::{ConfirmedHttpRead, ConfirmedReadError, HttpReadReview, HttpResponseData, Pending};

/// A host-owned pending raw read. Poll from the original app's host turn.
/// Dropping an unconsumed result retires the request.
pub struct PendingConfirmedHttpRead {
    subject: Subject,
    gateway: Arc<AppGateway>,
    request: Arc<ConfirmedHttpRead>,
    pending: Option<Pending<Result<HeldHttpResponse, ConfirmedReadError>>>,
}

impl PendingConfirmedHttpRead {
    /// The request UUID used to correlate the result.
    pub fn request_id(&self) -> Uuid {
        self.request.id()
    }

    /// Take raw HTTP response bytes after rechecking the original approval.
    ///
    /// # Errors
    /// Rejects withdrawn approval, cancellation, stale generations, transport
    /// failure and attempts to take a terminal result twice.
    pub fn try_take(
        &mut self,
        current: &Subject,
    ) -> Result<Option<HttpResponseData>, ConfirmedReadError> {
        if *current != self.subject {
            return Err(ConfirmedReadError::Denied);
        }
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
    fn confirmed_http_owner(&self, subject: &Subject) -> Result<&Running, ConfirmedReadError> {
        self.running
            .get(subject.app())
            .filter(|running| {
                running.subject == *subject
                    && subject.is_live()
                    && running
                        .manifest
                        .as_ref()
                        .is_some_and(|manifest| {
                            manifest.capabilities.iter().any(|id| id == CAP_NET_HTTP)
                        })
            })
            .ok_or(ConfirmedReadError::Denied)
    }

    /// Review one exact resource for an installed app already owned by Core.
    /// The returned review stays with the trusted host until explicit confirmation.
    ///
    /// # Errors
    /// Rejects foreign or retired subjects, absent declarations and resources
    /// outside the current Gateway policy.
    pub fn review_http_read(
        &self,
        subject: &Subject,
        resource: &str,
    ) -> Result<HttpReadReview, ConfirmedReadError> {
        self.confirmed_http_owner(subject)?
            .gateway
            .review_http_read(subject.generation(), resource)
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
        let gateway = self
            .confirmed_http_owner(subject)
            .map_err(|error| error.to_string())?
            .gateway
            .clone();
        let request = Arc::new(request);
        let queued = request.clone();
        let pending = self.dispatch(subject, move |execution| {
            let outcome = execution
                .check_declaration(CAP_NET_HTTP)
                .map_err(|_| ConfirmedReadError::Denied)
                .and_then(|()| {
                    execution.gateway.read_confirmed_http_for_delivery(
                        execution.subject.generation(),
                        &queued,
                        &resource,
                    )
                });
            Ok(outcome)
        })?;
        Ok(PendingConfirmedHttpRead {
            subject: subject.clone(),
            gateway,
            request,
            pending: Some(pending),
        })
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
        self.confirmed_http_owner(subject)?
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
