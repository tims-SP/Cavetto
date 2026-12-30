//! Spec: docs/specs/capability-and-platform.md (CTR-NETWORK-GATEWAY).
//! Installation-bound confirmation for one exact HTTP read, above the transport.

use super::{AppGateway, State};
use crate::{network::HttpScope, HttpRequestSpec, HttpResponseData, CAP_NET_HTTP};
use parking_lot::{Mutex, MutexGuard};
use std::{fmt, sync::Arc};
use thiserror::Error;
use uuid::Uuid;

pub(crate) mod transfer;

const MAX_HANDLES: usize = 256;
const READ_TIMEOUT_MS: u64 = 10_000;
const READ_MAX_BYTES: usize = 1024 * 1024;

/// Failure before or during a confirmed HTTP read. No error carries the URL.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfirmedReadError {
    #[error("invalid HTTP read resource")]
    InvalidResource,
    #[error("HTTP read is not authorized for this installation and generation")]
    Denied,
    #[error("HTTP read approval is no longer available")]
    Retired,
    #[error("HTTP read transport failed")]
    Transport,
}

struct Binding {
    gateway: Arc<AppGateway>,
    handle: String,
    resource: String,
    host: String,
}

impl Binding {
    fn admit<'a>(
        &self,
        gateway: &'a AppGateway,
        generation: &str,
    ) -> Result<MutexGuard<'a, State>, ConfirmedReadError> {
        if !std::ptr::eq(gateway, self.gateway.as_ref()) {
            return Err(ConfirmedReadError::Denied);
        }
        let admission = gateway
            .admitted(generation, CAP_NET_HTTP)
            .map_err(|_| ConfirmedReadError::Denied)?;
        if !gateway.permissions.is_handle_active(&self.handle)
            || !gateway
                .permissions
                .evaluate(&gateway.ctx, CAP_NET_HTTP, Some(&self.host), None, false)
                .allowed
        {
            return Err(ConfirmedReadError::Retired);
        }
        Ok(admission)
    }

    fn release(&self) {
        self.gateway
            .permissions
            .release_generation_handle(&self.handle, &self.gateway.ctx.generation_id);
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        self.release();
    }
}

/// The exact resource a trusted host is showing before explicit confirmation.
pub struct HttpReadReview(Binding);

impl fmt::Debug for HttpReadReview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpReadReview").finish_non_exhaustive()
    }
}

impl HttpReadReview {
    /// Exact URL the trusted native host reviewed, including its query.
    pub fn resource(&self) -> &str {
        &self.0.resource
    }

    /// Consume this review after the matching trusted user confirmation.
    ///
    /// # Errors
    /// Rejects withdrawn approval and stale, disabled or OS-blocked generations.
    pub fn confirm(self) -> Result<ConfirmedHttpRead, ConfirmedReadError> {
        {
            let binding = &self.0;
            let gateway = &binding.gateway;
            let _admission = binding.admit(gateway, &gateway.ctx.generation_id)?;
        }
        Ok(ConfirmedHttpRead {
            binding: self.0,
            id: Uuid::new_v4(),
            phase: Mutex::new(ReadPhase::Ready),
        })
    }
}

/// An opaque one-shot read. The application cannot substitute another URL.
pub struct ConfirmedHttpRead {
    binding: Binding,
    id: Uuid,
    phase: Mutex<ReadPhase>,
}

impl fmt::Debug for ConfirmedHttpRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfirmedHttpRead")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl ConfirmedHttpRead {
    /// Identity of this confirmed request for terminal results and cancellation.
    pub fn id(&self) -> Uuid {
        self.id
    }
}

enum ReadPhase {
    Ready,
    Starting,
    InFlight(Uuid),
    AwaitingDelivery,
    Retired,
}

/// A completed read whose body is held until its original approval is checked
/// at the trusted host's delivery boundary.
pub struct HeldHttpResponse {
    request: Arc<ConfirmedHttpRead>,
    value: Option<HttpResponseData>,
}

impl fmt::Debug for HeldHttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HeldHttpResponse")
            .field("id", &self.request.id())
            .finish_non_exhaustive()
    }
}

impl Drop for HeldHttpResponse {
    fn drop(&mut self) {
        self.request.binding.release();
    }
}

#[derive(Clone, Copy)]
enum Delivery {
    Immediate,
    AtHost,
}

/// A trusted host's private review of a single site's persistent permission.
/// It carries no authority to perform a read.
pub struct HttpSiteReview {
    owner: std::sync::Weak<crate::DynamicPermissionEngine>,
    host: String,
    decision: crate::permission::http_sites::Decision,
}

impl HttpSiteReview {
    /// Exact hostname to display in the native permission prompt.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Whether the reviewed site is covered by the current host lock.
    pub fn allowed(&self) -> bool {
        self.decision.permits(&self.host)
    }
}

fn read_scope(resource: &str) -> Result<HttpScope, ConfirmedReadError> {
    if resource.contains(['#', '\\']) || resource.bytes().any(|byte| byte <= 32 || byte == 127) {
        return Err(ConfirmedReadError::InvalidResource);
    }
    let prefix = resource.split_once('?').map_or(resource, |(prefix, _)| prefix);
    HttpScope::new("GET", prefix).map_err(|_| ConfirmedReadError::InvalidResource)
}

impl AppGateway {
    /// Inspect the site of a host-resolved resource for a native decision.
    /// The host must check the installation and resource again on acceptance.
    ///
    /// # Errors
    /// Rejects unavailable installations, OS policy denials and invalid URLs.
    pub fn review_http_site(
        &self,
        generation: &str,
        resource: &str,
    ) -> Result<HttpSiteReview, ConfirmedReadError> {
        if !resource.starts_with("https://") {
            return Err(ConfirmedReadError::InvalidResource);
        }
        let scope = read_scope(resource)?;
        let admission = self.admitted(generation, CAP_NET_HTTP)
            .map_err(|_| ConfirmedReadError::Denied)?;
        if admission.installation.is_none() {
            return Err(ConfirmedReadError::Denied);
        }
        let decision = self.permissions.review_sites().map_err(|_| ConfirmedReadError::Denied)?;
        Ok(HttpSiteReview {
            owner: Arc::downgrade(&self.permissions),
            host: scope.host().into(),
            decision,
        })
    }

    /// Consume a decision after explicit native approval. A site grant alone
    /// never substitutes for a one-read confirmation.
    ///
    /// # Errors
    /// Rejects a stale owner, policy or review, and failures persisting the decision.
    pub fn apply_http_site(
        &self,
        generation: &str,
        review: HttpSiteReview,
        allow: bool,
    ) -> Result<(), ConfirmedReadError> {
        let admission = self.admitted(generation, CAP_NET_HTTP)
            .map_err(|_| ConfirmedReadError::Denied)?;
        if admission.installation.is_none() || !review.owner.ptr_eq(&Arc::downgrade(&self.permissions)) {
            return Err(ConfirmedReadError::Denied);
        }
        self.permissions.change_site(&self.ctx, review.decision, review.host, allow)
            .map_err(|_| ConfirmedReadError::Denied)
    }

    /// Prepare one exact HTTP GET for an installed application. This can only
    /// narrow an existing host-locked grant. Preparing a review performs no I/O
    /// on the resource.
    ///
    /// # Errors
    /// Rejects malformed resources, inactive grants, session-only gateways and
    /// an exhausted generation handle budget.
    pub fn review_http_read(
        self: &Arc<Self>,
        generation: &str,
        resource: &str,
    ) -> Result<HttpReadReview, ConfirmedReadError> {
        // Validate the same wire path as a scoped request. Keep the original
        // query in the binding so a same-host substitution cannot reuse it.
        if self.create_review {
            return Err(ConfirmedReadError::Denied);
        }
        self.bind_http_review(generation, resource, read_scope(resource)?, "confirmed-http-read")
    }

    fn bind_http_review(
        self: &Arc<Self>,
        generation: &str,
        resource: &str,
        scope: HttpScope,
        kind: &str,
    ) -> Result<HttpReadReview, ConfirmedReadError> {
        let admission = self
            .admitted(generation, CAP_NET_HTTP)
            .map_err(|_| ConfirmedReadError::Denied)?;
        if admission.installation.is_none()
            || self.permissions.generation_handle_count(generation) >= MAX_HANDLES
        {
            return Err(ConfirmedReadError::Denied);
        }
        // Transport cancellation already uses the engine's request registration.
        // This handle separately fences delivery and regrant.
        let handle = self
            .permissions
            .register_host_locked_handle(
                CAP_NET_HTTP,
                generation,
                scope.host(),
                kind,
                Arc::new(|| {}),
            )
            .map_err(|_| ConfirmedReadError::Denied)?;
        Ok(HttpReadReview(Binding {
            gateway: self.clone(),
            handle,
            resource: resource.into(),
            host: scope.host().into(),
        }))
    }

    /// Dispatch the confirmed resource to the existing bounded transport.
    /// Call from an I/O worker. Authorization is consumed even on I/O failure.
    ///
    /// # Errors
    /// Rejects a substituted resource, another installation, stale approvals,
    /// cancellation, repeated attempts or transport failure.
    pub fn read_confirmed_http(
        &self,
        generation: &str,
        request: &ConfirmedHttpRead,
        resource: &str,
    ) -> Result<HttpResponseData, ConfirmedReadError> {
        self.read_confirmed_http_with(generation, request, resource, |spec, register| {
            self.request_http_with_registration(generation, spec, register)
        })
    }

    /// Dispatch a confirmed read while keeping its body sealed until delivery.
    /// The worker returns a held response to the trusted host.
    ///
    /// # Errors
    /// Rejects the same conditions as [Self::read_confirmed_http] and
    /// incomplete or invalid UTF-8 before the original bytes are discarded.
    pub fn read_confirmed_http_for_delivery(
        &self,
        generation: &str,
        request: &Arc<ConfirmedHttpRead>,
        resource: &str,
    ) -> Result<HeldHttpResponse, ConfirmedReadError> {
        self.read_for_delivery_with(generation, request, resource, |spec, register| {
            let admission = self.admitted(generation, CAP_NET_HTTP)?;
            self.network.execute_text(
                &self.ctx, spec, admission, register, crate::network::ResponseText::Utf8,
            )
        })
    }

    /// Deliver the original response once to its current trusted host.
    ///
    /// # Errors
    /// Rejects another installation or generation, withdrawn approval and
    /// cancellation, even if the transport had already completed.
    pub fn take_confirmed_http_response(
        &self,
        generation: &str,
        mut response: HeldHttpResponse,
    ) -> Result<HttpResponseData, ConfirmedReadError> {
        let _admission = response.request.binding.admit(self, generation)?;
        let mut phase = response.request.phase.lock();
        if !matches!(*phase, ReadPhase::AwaitingDelivery) {
            return Err(ConfirmedReadError::Retired);
        }
        *phase = ReadPhase::Retired;
        response.value.take().ok_or(ConfirmedReadError::Retired)
    }

    /// Retire only this app's matching approval and cancel its active transport.
    ///
    /// # Errors
    /// Rejects the wrong owner or stale generation.
    pub fn cancel_confirmed_http_read(
        &self,
        generation: &str,
        request: &ConfirmedHttpRead,
    ) -> Result<bool, ConfirmedReadError> {
        if !std::ptr::eq(self, request.binding.gateway.as_ref()) {
            return Err(ConfirmedReadError::Denied);
        }
        let _admission = self
            .active(generation)
            .map_err(|_| ConfirmedReadError::Denied)?;
        let phase = std::mem::replace(&mut *request.phase.lock(), ReadPhase::Retired);
        if let ReadPhase::InFlight(id) = phase {
            self.permissions
                .cancel_request(CAP_NET_HTTP, generation, id);
        }
        request.binding.release();
        Ok(!matches!(phase, ReadPhase::Retired))
    }

    fn read_confirmed_http_with(
        &self,
        generation: &str,
        request: &ConfirmedHttpRead,
        resource: &str,
        send: impl FnOnce(
            HttpRequestSpec,
            &mut dyn FnMut(Uuid) -> Result<(), String>,
        ) -> Result<HttpResponseData, String>,
    ) -> Result<HttpResponseData, ConfirmedReadError> {
        self.request_once(generation, request, resource, Delivery::Immediate, None, send)
    }

    fn read_for_delivery_with(
        &self,
        generation: &str,
        request: &Arc<ConfirmedHttpRead>,
        resource: &str,
        send: impl FnOnce(
            HttpRequestSpec,
            &mut dyn FnMut(Uuid) -> Result<(), String>,
        ) -> Result<HttpResponseData, String>,
    ) -> Result<HeldHttpResponse, ConfirmedReadError> {
        let value = self.request_once(generation, request, resource, Delivery::AtHost, None, send)?;
        Ok(HeldHttpResponse {
            request: request.clone(),
            value: Some(value),
        })
    }

    fn request_once(
        &self,
        generation: &str,
        request: &ConfirmedHttpRead,
        resource: &str,
        delivery: Delivery,
        create: Option<&str>,
        send: impl FnOnce(
            HttpRequestSpec,
            &mut dyn FnMut(Uuid) -> Result<(), String>,
        ) -> Result<HttpResponseData, String>,
    ) -> Result<HttpResponseData, ConfirmedReadError> {
        let binding = &request.binding;
        {
            let _admission = binding.admit(self, generation)?;
            let mut phase = request.phase.lock();
            if resource != binding.resource {
                return Err(ConfirmedReadError::Denied);
            }
            if !matches!(*phase, ReadPhase::Ready) {
                return Err(ConfirmedReadError::Retired);
            }
            *phase = ReadPhase::Starting;
        }

        let (method, headers) = match create {
            Some(_) => ("PUT", vec![
                ("If-None-Match".into(), "*".into()),
                ("Content-Type".into(), "text/plain; charset=utf-8".into()),
            ]),
            None => ("GET", Vec::new()),
        };
        let spec = HttpRequestSpec {
            method: method.into(),
            url: binding.resource.clone(),
            headers,
            body: create.map(str::to_owned),
            timeout_ms: READ_TIMEOUT_MS,
            max_bytes: READ_MAX_BYTES,
            max_redirects: 0,
        };
        let response = send(spec, &mut |transport| {
            let _admission = binding
                .admit(self, generation)
                .map_err(|error| error.to_string())?;
            let mut phase = request.phase.lock();
            if !matches!(*phase, ReadPhase::Starting) {
                return Err(ConfirmedReadError::Retired.to_string());
            }
            *phase = ReadPhase::InFlight(transport);
            Ok(())
        });

        // Keep the same approval alive through Host delivery when requested.
        // Transport completion is then distinct from permission to expose bytes.
        let admission = binding.admit(self, generation);
        let mut phase = request.phase.lock();
        let previous = std::mem::replace(&mut *phase, ReadPhase::Retired);
        match (admission, previous, response) {
            (Ok(_admission), ReadPhase::InFlight(_), Ok(response)) => {
                if matches!(delivery, Delivery::AtHost) {
                    *phase = ReadPhase::AwaitingDelivery;
                } else {
                    binding.release();
                }
                Ok(response)
            }
            (admission, previous, response) => {
                binding.release();
                let _admission = admission?;
                match (previous, response) {
                    (ReadPhase::Starting | ReadPhase::InFlight(_), Err(_)) => {
                        Err(ConfirmedReadError::Transport)
                    }
                    _ => Err(ConfirmedReadError::Retired),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
