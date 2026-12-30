//! Spec: docs/specs/capability-and-platform.md (CTR-NETWORK-GATEWAY).
//! Host-only bridge for installed owners declaring reviewed transfers.

use super::{
    AppGateway, ConfirmedTransferError, Core, HttpCreateReview, HttpReadbackReview, HttpSiteReview,
    Subject, CAP_HTTP_CREATE_REVIEW,
};
use cavetto_capability_gateway::CAP_NET_HTTP;
use std::sync::Arc;

impl Core {
    fn transfer_gateway(
        &self,
        subject: &Subject,
    ) -> Result<&Arc<AppGateway>, ConfirmedTransferError> {
        self.running
            .get(subject.app())
            .filter(|running| running.subject == *subject && subject.is_live())
            .filter(|running| {
                running.manifest.as_ref().is_some_and(|manifest| {
                    manifest.resource_review.is_none()
                        && manifest
                            .capabilities
                            .iter()
                            .any(|id| id == CAP_HTTP_CREATE_REVIEW)
                        && !manifest.capabilities.iter().any(|id| id == CAP_NET_HTTP)
                })
            })
            .map(|running| &running.gateway)
            .ok_or(ConfirmedTransferError::Denied)
    }

    /// Prepare a site prompt for the native host's selected exact resource.
    /// The host must verify its own role and selection before each decision.
    ///
    /// # Errors
    /// Rejects foreign owners, missing declarations and invalid addresses.
    pub fn review_http_transfer_site(
        &self,
        subject: &Subject,
        resource: &str,
    ) -> Result<HttpSiteReview, ConfirmedTransferError> {
        self.transfer_gateway(subject)?
            .review_http_transfer_site(subject.generation(), resource)
    }

    /// Apply a user decision about the reviewed host only.
    ///
    /// # Errors
    /// Rejects stale approvals, owner changes and storage errors.
    pub fn apply_http_transfer_site(
        &self,
        subject: &Subject,
        review: HttpSiteReview,
        allow: bool,
    ) -> Result<(), ConfirmedTransferError> {
        self.transfer_gateway(subject)?.apply_http_transfer_site(
            subject.generation(),
            review,
            allow,
        )
    }

    /// Stage one conditional PUT for native confirmation. No network I/O.
    ///
    /// # Errors
    /// Rejects foreign or inactive owners, unavailable grants and invalid inputs.
    pub fn review_http_create(
        &self,
        subject: &Subject,
        resource: &str,
        text: String,
    ) -> Result<HttpCreateReview, ConfirmedTransferError> {
        self.transfer_gateway(subject)?
            .review_http_create(subject.generation(), resource, text)
    }

    /// Stage one independent GET for native confirmation. No network I/O.
    ///
    /// # Errors
    /// Rejects foreign or inactive owners, unavailable grants and invalid inputs.
    pub fn review_http_readback(
        &self,
        subject: &Subject,
        resource: &str,
    ) -> Result<HttpReadbackReview, ConfirmedTransferError> {
        self.transfer_gateway(subject)?
            .review_http_readback(subject.generation(), resource)
    }
}
