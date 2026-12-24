//! Verified addresses are candidates only. Core issues generation-local
//! handles and the native receiver independently obtains and checks consent.
use super::{Runtime, Source, Workspace, READER};
use cavetto_core::execution::RegisteredHttpResource;
use serde_json::{json, Value};
mod delivery;
pub use delivery::ResourceEvent;
pub(super) use delivery::Transfer;

#[cfg(all(test, target_os = "linux"))]
mod tests;

impl Workspace {
    pub(crate) fn feed_has_registrations(&self) -> bool {
        self.feed.registrations.is_some()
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
        if !self.uses_directory() && self.feed.registrations.is_none() {
            return Ok(());
        }
        let mounted = &self.apps[&READER];
        let target = mounted.target;
        let addresses = if self.uses_directory() && self.feed.native_review && self.dashboard.provider_management() {
            self.core
                .data_dir(&mounted.subject)
                .ok()
                .and_then(|dir| self.feed.opml.addresses(&dir))
        } else {
            None
        };
        let Some(addresses) = addresses else {
            if self.feed.registrations.is_some() {
                self.feed.registrations = None;
                self.feed.transfer.reset();
                self.replace_mounted_http_resource_registrations(runtime, target, &[])?;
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
        if !self.permits_projection(READER) || !self.transfer_current(runtime) {
            self.feed.transfer.reset();
        }
        Ok(())
    }

    pub(crate) fn feed_resource_current(&self, source_id: &str) -> bool {
        // Other opt-in installations can use their own native registry.
        if !self.uses_directory() {
            return self.feed.registrations.is_none();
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
        if !self.uses_directory() || !self.feed.native_review || !self.dashboard.provider_management() {
            return;
        }
        let Some(items) = &self.feed.registrations else {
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
            self.feed.transfer.project(&id, &mut view, &mut record);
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
