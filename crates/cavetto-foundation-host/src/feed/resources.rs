//! Verified addresses are candidates only. Core issues generation-local
//! handles and the native receiver independently obtains and checks consent.
use super::{Runtime, Source, Workspace, READER};
use cavetto_core::execution::RegisteredHttpResource;
use serde_json::{json, Value};

impl Workspace {
    fn uses_directory(&self) -> bool {
        // Only restore of the exact bundled package enables a local source.
        matches!(self.feed.source, Source::Local | Source::Welcome)
            && self.apps[&READER].subject.version() == 3
    }

    pub(crate) fn sync_resource_registrations(&mut self, runtime: &Runtime) -> Result<(), String> {
        if !self.uses_directory() {
            return Ok(());
        }
        let mounted = &self.apps[&READER];
        let target = mounted.target;
        let addresses = if self.feed.native_review && self.dashboard.provider_management() {
            self.core
                .data_dir(&mounted.subject)
                .ok()
                .and_then(|dir| self.feed.opml.addresses(&dir))
        } else {
            None
        };
        let Some(addresses) = addresses else {
            if self.feed.registrations.is_some() {
                self.replace_mounted_http_resource_registrations(runtime, target, &[])?;
                self.feed.registrations = None;
            }
            return Ok(());
        };
        // Some addresses valid for portable OPML cannot be submitted by
        // this transport. Preserve them in the original directory on disk.
        let candidates: Vec<_> = addresses
            .iter()
            .filter(|url| RegisteredHttpResource::supports_url(url))
            .map(|url| (url.as_str(), url.as_str()))
            .collect();
        self.feed.registrations =
            Some(self.replace_mounted_http_resource_registrations(runtime, target, &candidates)?);
        Ok(())
    }

    pub(crate) fn feed_resource_current(&self, source_id: &str) -> bool {
        // Other opt-in installations can use their own native registry.
        if !self.uses_directory() {
            return true;
        }
        self.feed.native_review
            && self.dashboard.provider_management()
            && self
                .feed
                .registrations
                .as_ref()
                .is_some_and(|items| items.iter().any(|row| row.id().to_string() == source_id))
            && self
                .core
                .data_dir(&self.apps[&READER].subject)
                .is_ok_and(|dir| self.feed.opml.current(&dir))
    }

    pub(super) fn project_resource_review(&self, state: &mut Value) {
        let Some(items) = &self.feed.registrations else {
            return;
        };
        let owner = &self.apps[&READER].subject;
        let rows: Vec<_> = items
            .iter()
            .filter_map(|row| self.core.registered_http_resource(owner, row.id()).ok())
            .map(|entry| {
                json!({
                    "sourceId":entry.id(), "url":entry.exact_url(), "phase":"idle"
                })
            })
            .collect();
        state["resourceReview"] = json!({"version":1, "sources":rows});
    }
}
