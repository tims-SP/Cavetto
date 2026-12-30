//! Spec: docs/specs/capability-and-platform.md (CTR-NETWORK-GATEWAY).
//! Trusted-host confirmations for independent, one-shot HTTPS requests.

use super::{
    AppGateway, ConfirmedHttpRead, ConfirmedReadError, Delivery, HttpReadReview, HttpResponseData,
    HttpScope, HttpSiteReview, ReadPhase, CAP_NET_HTTP, READ_MAX_BYTES,
};
use crate::network::ResponseText;
use std::{fmt, sync::Arc};
use thiserror::Error;

/// A request declaration only. It grants no HTTP operation to the application.
pub const CAP_HTTP_CREATE_REVIEW: &str = "network.http.create-review";

/// No transfer error contains an address, request body or response.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfirmedTransferError {
    #[error("invalid HTTPS resource")]
    InvalidResource,
    #[error("transfer exceeds the byte limit")]
    TooLarge,
    #[error("transfer is not authorized for this installation and generation")]
    Denied,
    #[error("transfer approval is no longer available")]
    Retired,
    #[error("transfer failed")]
    Transport,
}

impl From<ConfirmedReadError> for ConfirmedTransferError {
    fn from(error: ConfirmedReadError) -> Self {
        match error {
            ConfirmedReadError::InvalidResource => Self::InvalidResource,
            ConfirmedReadError::Denied => Self::Denied,
            ConfirmedReadError::Retired => Self::Retired,
            ConfirmedReadError::Transport => Self::Transport,
        }
    }
}

fn scope(method: &str, resource: &str) -> Result<HttpScope, ConfirmedTransferError> {
    // HttpScope rejects credentials, queries, fragments and ambiguous paths
    // before URL parsing. Only accept the exact canonical address on the wire.
    let invalid = || ConfirmedTransferError::InvalidResource;
    let scope = HttpScope::new(method, resource).map_err(|_| invalid())?;
    let url = url::Url::parse(resource).map_err(|_| invalid())?;
    if url.scheme() != "https" || url.as_str() != resource {
        return Err(invalid());
    }
    Ok(scope)
}

impl AppGateway {
    fn require_create_review(&self) -> Result<(), ConfirmedTransferError> {
        if !self.create_review {
            return Err(ConfirmedTransferError::Denied);
        }
        Ok(())
    }

    /// Prepare a host-only site decision without granting a transfer.
    ///
    /// # Errors
    /// Rejects missing declarations, stale owners and invalid addresses.
    pub fn review_http_transfer_site(
        &self,
        generation: &str,
        resource: &str,
    ) -> Result<HttpSiteReview, ConfirmedTransferError> {
        self.require_create_review()?;
        scope("PUT", resource)?;
        Ok(self.review_http_site(generation, resource)?)
    }

    /// Apply an explicitly reviewed site decision to this installation.
    ///
    /// # Errors
    /// Rejects stale or foreign reviews, denied policy and persistence errors.
    pub fn apply_http_transfer_site(
        &self,
        generation: &str,
        review: HttpSiteReview,
        allow: bool,
    ) -> Result<(), ConfirmedTransferError> {
        self.require_create_review()?;
        Ok(self.apply_http_site(generation, review, allow)?)
    }

    /// Bind an exact HTTPS address and immutable UTF-8 payload for review.
    ///
    /// # Errors
    /// Requires a current installation, declaration and host-locked grant.
    pub fn review_http_create(
        self: &Arc<Self>,
        generation: &str,
        resource: &str,
        text: String,
    ) -> Result<HttpCreateReview, ConfirmedTransferError> {
        self.require_create_review()?;
        if text.len() > READ_MAX_BYTES {
            return Err(ConfirmedTransferError::TooLarge);
        }
        let review = self.bind_http_review(
            generation,
            resource,
            scope("PUT", resource)?,
            "confirmed-http-create",
        )?;
        Ok(HttpCreateReview { review, text })
    }

    /// Prepare an independent GET. A successful create does not grant a read.
    ///
    /// # Errors
    /// Requires a current installation, declaration and host-locked grant.
    pub fn review_http_readback(
        self: &Arc<Self>,
        generation: &str,
        resource: &str,
    ) -> Result<HttpReadbackReview, ConfirmedTransferError> {
        self.require_create_review()?;
        Ok(HttpReadbackReview(self.bind_http_review(
            generation,
            resource,
            scope("GET", resource)?,
            "confirmed-http-readback",
        )?))
    }
}

/// Address and content selected by the trusted host for one create.
pub struct HttpCreateReview {
    review: HttpReadReview,
    text: String,
}

impl fmt::Debug for HttpCreateReview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpCreateReview").finish_non_exhaustive()
    }
}

impl HttpCreateReview {
    pub fn resource(&self) -> &str {
        self.review.resource()
    }

    pub fn bytes(&self) -> usize {
        self.text.len()
    }

    /// Consume this review only after explicit consent to this PUT and payload.
    ///
    /// # Errors
    /// Fails if the original approval is no longer current.
    pub fn confirm(self) -> Result<ConfirmedHttpCreate, ConfirmedTransferError> {
        Ok(ConfirmedHttpCreate {
            request: self.review.confirm()?,
            text: self.text,
        })
    }
}

/// An independent confirmation prompt for a single exact GET.
#[derive(Debug)]
pub struct HttpReadbackReview(HttpReadReview);

impl HttpReadbackReview {
    pub fn resource(&self) -> &str {
        self.0.resource()
    }

    /// Consume this review only after explicit consent to this GET.
    ///
    /// # Errors
    /// Fails if the original approval is no longer current.
    pub fn confirm(self) -> Result<ConfirmedHttpReadback, ConfirmedTransferError> {
        Ok(ConfirmedHttpReadback(self.0.confirm()?))
    }
}

// Keep the read and create wrappers opaque. In particular, the inner request
// cannot escape as a general-purpose read or be dispatched with new arguments.
impl ConfirmedHttpRead {
    fn transfer(&self, text: Option<&str>) -> Result<HttpResponseData, ConfirmedTransferError> {
        let gateway = &self.binding.gateway;
        let generation = &gateway.ctx.generation_id;
        let decoding = match text {
            Some(_) => ResponseText::TransferStatus,
            None => ResponseText::TransferUtf8,
        };
        let response = gateway.request_once(
            generation,
            self,
            &self.binding.resource,
            Delivery::AtHost,
            text,
            |spec, register| {
                let admission = gateway.admitted(generation, CAP_NET_HTTP)?;
                gateway
                    .network
                    .execute_text(&gateway.ctx, spec, admission, register, decoding)
            },
        )?;
        if response.truncated {
            let _ = self.cancel_transfer();
            return Err(ConfirmedTransferError::TooLarge);
        }
        Ok(response)
    }

    fn check_transfer_authority(&self) -> Result<(), ConfirmedTransferError> {
        let gateway = &self.binding.gateway;
        let _admission = self.binding.admit(gateway, &gateway.ctx.generation_id)?;
        if matches!(*self.phase.lock(), ReadPhase::Retired) {
            return Err(ConfirmedTransferError::Retired);
        }
        Ok(())
    }

    fn cancel_transfer(&self) -> Result<bool, ConfirmedTransferError> {
        let gateway = &self.binding.gateway;
        Ok(gateway.cancel_confirmed_http_read(&gateway.ctx.generation_id, self)?)
    }
}

/// One conditional PUT. Use on an I/O worker and retain through host delivery.
pub struct ConfirmedHttpCreate {
    request: ConfirmedHttpRead,
    text: String,
}

impl fmt::Debug for ConfirmedHttpCreate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfirmedHttpCreate")
            .finish_non_exhaustive()
    }
}

impl ConfirmedHttpCreate {
    /// Return only the status. A failed attempt may have reached the server.
    ///
    /// # Errors
    /// Rejects reuse, cancellation, stale approval and transport failure.
    pub fn execute(&self) -> Result<u16, ConfirmedTransferError> {
        Ok(self.request.transfer(Some(&self.text))?.status)
    }

    /// Recheck the original approval before delivering a result.
    ///
    /// # Errors
    /// Rejects withdrawal, cancellation and retirement.
    pub fn check_authority(&self) -> Result<(), ConfirmedTransferError> {
        self.request.check_transfer_authority()
    }

    /// Retire this request only. Cancellation cannot undo a remote write.
    ///
    /// # Errors
    /// Fails for a closed generation.
    pub fn cancel(&self) -> Result<bool, ConfirmedTransferError> {
        self.request.cancel_transfer()
    }
}

/// One exact GET. Use on an I/O worker and retain through host delivery.
#[derive(Debug)]
pub struct ConfirmedHttpReadback(ConfirmedHttpRead);

impl ConfirmedHttpReadback {
    /// Return a complete bounded UTF-8 response. No redirect is followed.
    ///
    /// # Errors
    /// Rejects reuse, cancellation, stale approval, truncation and transport failure.
    pub fn execute(&self) -> Result<HttpResponseData, ConfirmedTransferError> {
        self.0.transfer(None)
    }

    /// Recheck the original approval before delivering a result.
    ///
    /// # Errors
    /// Rejects withdrawal, cancellation and retirement.
    pub fn check_authority(&self) -> Result<(), ConfirmedTransferError> {
        self.0.check_transfer_authority()
    }

    /// Retire this request only and interrupt its active transport.
    ///
    /// # Errors
    /// Fails for a closed generation.
    pub fn cancel(&self) -> Result<bool, ConfirmedTransferError> {
        self.0.cancel_transfer()
    }
}
