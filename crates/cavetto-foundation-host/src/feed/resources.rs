//! Verified addresses are candidates only. Core issues generation-local
//! handles and the native receiver independently obtains and checks consent.
use super::{
    Action, EventPhase, FeedRequest, HostEvent, Intent, Runtime, Source, Subject, Target, Workspace,
    DENIED, ONLINE_UNAVAILABLE, READER,
};
use cavetto_core::execution::RegisteredHttpResource;
use serde_json::{json, Value};
mod delivery;
pub use delivery::ResourceEvent;
use delivery::Transfer;

/// Only the presence of the native control survives a new installation.
/// Directory handles and in-flight reads belong to one mounted generation.
#[derive(Default)]
pub(super) struct State {
    native_review: bool,
    // An unchanged control still needs publication if the last attempt failed.
    review_update_pending: bool,
    registrations: Registrations,
    transfer: Transfer,
}

#[derive(Default)]
enum Registrations {
    #[default]
    Absent,
    Directory(Vec<RegisteredHttpResource>),
    // The directory is hidden, but Core may still have handles for this mount.
    Clearing,
}

impl State {
    pub(super) fn available(&self) -> bool {
        self.native_review
    }

    pub(super) fn for_next_generation(&self) -> Self {
        Self { native_review: self.native_review, ..Self::default() }
    }

    pub(super) fn busy(&self) -> bool {
        self.transfer.busy()
    }

    pub(super) fn dismiss_active(&mut self) -> bool {
        if !self.busy() {
            return false;
        }
        self.transfer.reset();
        true
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

/// A registered resource has a single operation. A cancellation always
/// carries the request that was visible when the native event arrived.
#[derive(Clone, Eq, PartialEq)]
pub(super) struct Request {
    target: Target,
    source: String,
    operation: Operation,
}

#[derive(Clone, Eq, PartialEq)]
enum Operation {
    Read,
    Site(bool),
    Cancel(String),
}

impl std::fmt::Debug for Request {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Keep source and request IDs out of FeedRequest diagnostics.
        formatter.write_str("ResourceRequest")
    }
}

impl Request {
    pub(super) fn cancels_read(&self) -> bool {
        matches!(self.operation, Operation::Cancel(_))
    }
}

impl FeedRequest {
    fn resource(&self) -> Option<&Request> {
        match &self.intent {
            Intent::Resource(request) => Some(request),
            _ => None,
        }
    }

    /// Requested change to display in the native site's own confirmation UI.
    pub fn site_change(&self) -> Option<bool> {
        match self.resource()?.operation {
            Operation::Site(allow) => Some(allow),
            _ => None,
        }
    }

    /// The currently displayed read to cancel. Cannot approve a read.
    pub fn cancel_read(&self) -> Option<&str> {
        match &self.resource()?.operation {
            Operation::Cancel(id) => Some(id.as_str()),
            _ => None,
        }
    }

    pub(crate) fn http_review(&self) -> Option<(Target, &Subject, u64, &str)> {
        let request = self.resource()?;
        Some((request.target, &self.caller, self.revision, &request.source))
    }
}

impl Workspace {
    pub(super) fn resource_request(
        &self,
        owner: usize,
        event: &HostEvent,
        action: &Action,
    ) -> Result<Option<(Request, String)>, String> {
        let (source_id, operation_id) = match action {
            Action::ReviewSubscription { source_id }
            | Action::ReviewSubscriptionSite { source_id, .. }
            | Action::RefreshSubscription { source_id }
            | Action::RevokeSubscription { source_id } => (source_id, None),
            Action::ConfirmSubscription { source_id, review_id } => {
                (source_id, Some(review_id))
            }
            Action::CancelSubscriptionRefresh { source_id, request_id } => {
                (source_id, Some(request_id))
            }
            _ => return Ok(None),
        };
        if owner != READER
            || !self.reader_active()
            || self.feed.session_only()
            || !self.apps[&READER].subject.is_live()
            || source_id.is_empty()
            || operation_id.is_some_and(String::is_empty)
            || event.event_type != "click"
            || event.phase != EventPhase::Target
            || event.origin_node_id.is_some()
        {
            return Err(DENIED.into());
        }
        // The VM can ask for a prompt. Follow-up IDs and their actions
        // belong to the trusted receiver, even if JS knows a review ID.
        if !matches!(action, Action::ReviewSubscription { .. }
            | Action::ReviewSubscriptionSite { .. } | Action::CancelSubscriptionRefresh { .. }) {
            return Err(ONLINE_UNAVAILABLE.into());
        }
        let reader = &self.apps[&READER];
        let registered = self
            .core
            .registered_http_resource(
                &reader.subject,
                source_id.parse().map_err(|_| ONLINE_UNAVAILABLE)?,
            )
            .map_err(|_| ONLINE_UNAVAILABLE)?;
        if registered.id().to_string() != *source_id {
            return Err(DENIED.into());
        }
        let (operation, suffix) = match action {
            Action::ReviewSubscriptionSite { allow, .. } if self.directory_resource(source_id) => {
                let site = self.core.gateway(&reader.subject)?
                    .review_http_site(reader.subject.generation(), registered.exact_url())
                    .map_err(|_| ONLINE_UNAVAILABLE)?;
                if site.allowed() == *allow {
                    return Err(DENIED.into());
                }
                (Operation::Site(*allow), "site")
            }
            Action::CancelSubscriptionRefresh { request_id, .. }
                if self.feed.resources.transfer.reading(source_id, request_id) =>
            {
                (Operation::Cancel(request_id.clone()), "cancel")
            }
            Action::ReviewSubscription { .. } => {
                // Check the current grant without starting a read. The desktop
                // still obtains separate native confirmation before delivery.
                drop(self.core.review_http_read(&reader.subject, registered.exact_url())
                    .map_err(|_| ONLINE_UNAVAILABLE)?);
                (Operation::Read, "review")
            }
            _ => return Err(ONLINE_UNAVAILABLE.into()),
        };
        let request = Request {
            target: reader.target,
            source: source_id.clone(),
            operation,
        };
        Ok(Some((request, format!("reader-online-{source_id}-{suffix}"))))
    }

    /// Advertise an independent, native one-read confirmation control.
    /// This grants no access. When the control goes away, retire any
    /// outstanding review of the optional installation immediately.
    ///
    /// # Errors
    /// Propagates failures publishing the change to the mounted generation.
    pub fn set_resource_review_available(
        &mut self,
        runtime: &mut Runtime,
        available: bool,
    ) -> Result<(), String> {
        if self.feed.resources.native_review == available
            && !self.feed.resources.review_update_pending
            && !matches!(self.feed.resources.registrations, Registrations::Clearing)
        {
            return Ok(());
        }
        self.feed.resources.native_review = available;
        self.feed.resources.review_update_pending = true;
        if !available && self.feed.review.as_ref().is_some_and(|r| r.status().version == Some(2)) {
            self.feed.review = None;
        }
        self.refresh_reader_appearance(runtime)?;
        self.publish(runtime)?;
        self.feed.resources.review_update_pending = false;
        Ok(())
    }

    pub(crate) fn feed_has_registrations(&self) -> bool {
        !matches!(self.feed.resources.registrations, Registrations::Absent)
    }

    pub(super) fn directory_resource(&self, id: &str) -> bool {
        self.uses_directory() && self.feed_resource_current(id)
    }

    fn uses_directory(&self) -> bool {
        // Only restore of the exact bundled package enables a local source.
        matches!(self.feed.source, Source::Local | Source::Welcome)
            && self.apps[&READER].subject.version() == 3
    }

    pub(crate) fn sync_resource_registrations(&mut self, runtime: &Runtime) -> Result<(), String> {
        if !self.uses_directory() && !self.feed_has_registrations() {
            return Ok(());
        }
        let mounted = &self.apps[&READER];
        let target = mounted.target;
        let addresses = if self.uses_directory() && self.feed.resources.native_review && self.dashboard.provider_management() {
            self.core
                .data_dir(&mounted.subject)
                .ok()
                .and_then(|dir| self.feed.opml.addresses(&dir))
        } else {
            None
        };
        // Finish a failed clear before registering even the same addresses.
        // Otherwise Core can reuse a handle from the invalidated directory.
        if matches!(self.feed.resources.registrations, Registrations::Clearing)
            || (addresses.is_none() && self.feed_has_registrations())
        {
            self.feed.resources.registrations = Registrations::Clearing;
            self.feed.resources.transfer.reset();
            self.replace_mounted_http_resource_registrations(runtime, target, &[])?;
            self.feed.resources.registrations = Registrations::Absent;
        }
        let Some(addresses) = addresses else { return Ok(()) };
        // Some addresses valid for portable OPML cannot be submitted by
        // this transport. Preserve them in the original directory on disk.
        let candidates: Vec<_> = addresses
            .iter()
            .filter(|url| RegisteredHttpResource::supports_url(url))
            .map(|url| (url.as_str(), url.as_str()))
            .collect();
        let updated = self.replace_mounted_http_resource_registrations(runtime, target, &candidates);
        // A failed replacement leaves the previous handles in Core. Hide a
        // removed source immediately and finish the clear before any re-add.
        if updated.is_err()
            && matches!(&self.feed.resources.registrations, Registrations::Directory(old)
                if old.iter().any(|row| !candidates.iter().any(|&(_, url)| url == row.exact_url())))
        {
            self.feed.resources.registrations = Registrations::Clearing;
            self.feed.resources.transfer.reset();
        }
        self.feed.resources.registrations = Registrations::Directory(updated?);
        if !self.permits_projection(READER) || !self.transfer_current(runtime) {
            self.feed.resources.transfer.reset();
        }
        Ok(())
    }

    pub(crate) fn feed_resource_current(&self, source_id: &str) -> bool {
        // Other opt-in installations can use their own native registry.
        if !self.uses_directory() {
            return !self.feed_has_registrations();
        }
        let Registrations::Directory(items) = &self.feed.resources.registrations else {
            return false;
        };
        self.feed.resources.native_review
            && self.dashboard.provider_management()
            && items.iter().any(|row| row.id().to_string() == source_id)
            && self
                .core
                .data_dir(&self.apps[&READER].subject)
                .is_ok_and(|dir| self.feed.opml.current(&dir))
    }

    pub(super) fn project_resource_review(&self, state: &mut Value) {
        if !self.uses_directory() || !self.feed.resources.native_review || !self.dashboard.provider_management() {
            return;
        }
        let Registrations::Directory(items) = &self.feed.resources.registrations else {
            return;
        };
        let owner = &self.apps[&READER].subject;
        let lease = self.provider_storage(READER, ()).ok();
        let mut rows = Vec::new();
        let mut records = Vec::new();
        for row in items {
            let Ok(entry) = self.core.registered_http_resource(owner, row.id()) else {
                continue;
            };
            let id = entry.id().to_string();
            let url = entry.exact_url();
            let mut view = json!({"sourceId":id, "url":url, "phase":"idle"});
            let mut record =
                json!({"sourceId":id, "url":url, "site":"unavailable", "snapshot":null});
            if let Some(lease) = &lease {
                if let Ok((_, snapshot)) = self.resource_snapshot(url, lease) {
                    record["snapshot"] = snapshot;
                    if let Some(site) = self
                        .core
                        .gateway(owner)
                        .ok()
                        .and_then(|gw| gw.review_http_site(owner.generation(), url).ok())
                    {
                        record["site"] = json!(if site.allowed() {
                            "allowed"
                        } else {
                            "required"
                        });
                    }
                }
            }
            self.feed.resources.transfer.project(&id, &mut view, &mut record);
            rows.push(view);
            records.push(record);
        }
        if lease.is_some_and(|active| !active.permits(owner)) {
            records.clear();
        }
        state["resourceReview"] = json!({"version":1, "sources":rows});
        state["resourceRecords"] = json!({"version":1, "entries":records});
    }
}
