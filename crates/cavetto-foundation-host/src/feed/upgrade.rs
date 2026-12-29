//! A capability change is a separate, opt-in update to the host-bound role.
//! It must never replace a signed VM artifact or infer permission from its ID.
use super::{Core, Feed, InstallReview, Runtime, Source, Subject, Workspace, DENIED, READER};
use crate::{bundled_manifest, install_bundled, provider_access::ProviderAccess, storage, Mounted};

const ROLE: &str = "feed-reader";
const PAYLOAD: &[u8] = b"feed-reader:feed-reader:foundation";

pub(super) fn matches_role(core: &Core, owner: &Subject, version: u64) -> bool {
    let Ok(mut manifest) = bundled_manifest(ROLE) else {
        return false;
    };
    if version == 1 {
        manifest.version = 1;
        manifest.capabilities.clear();
    }
    owner.version() == version && core.matches_active_package(owner, &manifest, PAYLOAD) == Ok(true)
}

impl Workspace {
    pub(super) fn reader_installation(&self) -> Option<InstallReview> {
        let owner = &self.apps[&READER].subject;
        let record = self.core.review_installation(ROLE).ok()??;
        let status = record.status();
        (status.enabled
            && !status.needs_confirmation
            && status.version == Some(1)
            && status.highest <= 2
            && matches_role(&self.core, owner, 1))
        .then_some(record)
    }

    pub(super) fn review_reader(&mut self) {
        self.feed.review = self.reader_installation();
        self.feed.status = self
            .feed
            .review
            .is_none()
            .then(|| "Reader changed. Reopen Cavetto to check its current version.".into());
    }

    pub(super) fn upgrade_reader(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        let expected = self.feed.review.take().ok_or(DENIED)?;
        if self.reader_installation().as_ref() != Some(&expected) {
            self.feed.status = Some("Reader changed. Reopen Cavetto before updating.".into());
            return Ok(());
        }
        // The store is exclusively held by this Core. Pack only the compiled
        // role and preserve the JS installation, business data and sandbox.
        let selected = install_bundled(&mut self.core, ROLE);
        if selected.is_err() && self.apps[&READER].subject.is_live() {
            self.feed.status = Some("Update failed. The previous Reader is still active.".into());
            return Ok(());
        }
        let upgraded = selected.is_ok() && self.bind_reader(runtime, 2).is_ok();
        if !upgraded {
            // Core can already have rolled back a failed activation. Reopen
            // only the exact original v1 role, never another candidate.
            self.core.close(ROLE);
            if self
                .core
                .install_status(ROLE)
                .map_err(|_| DENIED)?
                .is_some_and(|status| status.version == Some(2))
            {
                self.core.rollback(ROLE)?;
            }
            self.bind_reader(runtime, 1)?;
        }
        // Existing policy compares both VM identity and role version. v1
        // Reader → Board grants become tombstones. Other matching links stay.
        self.access = ProviderAccess::activate_with_mounts(
            &mut self.core, runtime, &mut self.apps, self.signed_save.as_ref(),
        )?;
        self.feed.status = Some(
            if upgraded {
                "Reader updated. You can now open a local feed."
            } else {
                "Update failed. The previous Reader was restored."
            }
            .into(),
        );
        self.refresh_connections(runtime)
    }

    fn bind_reader(&mut self, runtime: &Runtime, version: u64) -> Result<(), String> {
        let target = self.apps[&READER].target;
        let subject = self.core.activate(ROLE, |release| {
            if release.version != version
                || release.publisher != "cavetto"
                || release.artifact != PAYLOAD
            {
                return Err(DENIED.into());
            }
            Ok(())
        })?;
        if !matches_role(&self.core, &subject, version) {
            return Err(DENIED.into());
        }
        let mut articles =
            storage::parse_feed(include_str!("../../../../apps/foundation/welcome.xml"))?;
        let mut feed = Feed::new(true);
        feed.restore(&self.core, &subject, &mut articles);
        if feed.source == Source::Unavailable {
            return Err(DENIED.into());
        }
        let resources = articles
            .iter_mut()
            .map(|item| {
                self.core
                    .exchange()
                    .publish(&subject, &item.id, std::mem::take(&mut item.bytes))
            })
            .collect::<Result<_, _>>()?;
        let mount =
            self.core
                .presentation()
                .mount(&subject, runtime.scene(target)?.clone(), true)?;
        self.apps.insert(
            READER,
            Mounted {
                target,
                subject,
                mount,
            },
        );
        self.articles = articles;
        self.resources = resources;
        self.feed = feed;
        Ok(())
    }
}
