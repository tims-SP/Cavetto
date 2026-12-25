//! A capability change is a separate, opt-in update to the host-bound role.
//! It must never replace a signed VM artifact or infer permission from its ID.
use super::{Action, Core, Feed, InstallReview, Runtime, Source, Subject, Workspace, DENIED, READER};
use crate::{bundled_manifest, provider_access::ProviderAccess, sha256_hex, storage, Mounted};
use cavetto_core::package::{Manifest, ResourceReview};

const ROLE: &str = "feed-reader";
const PAYLOAD: &[u8] = b"feed-reader:feed-reader:foundation";

// New installations still start at v2. The one-read declaration is separate
// from ambient network capabilities. Neither v2 nor v3 declares network.http.
fn manifest(version: u64) -> Result<Manifest, String> {
    let mut selected = bundled_manifest(ROLE)?;
    selected.version = version;
    match version {
        1 => selected.capabilities.clear(),
        2 => {}
        3 => {
            selected.capabilities.push("storage.app".into());
            selected.resource_review = Some(ResourceReview::V1);
        }
        _ => return Err(DENIED.into()),
    }
    Ok(selected)
}

pub(super) fn matches_role(core: &Core, owner: &Subject, version: u64) -> bool {
    owner.version() == version && manifest(version).is_ok_and(|selected| {
        core.matches_active_package(owner, &selected, PAYLOAD) == Ok(true)
    })
}

pub(super) fn local_files(core: &Core, owner: &Subject) -> bool {
    matches!(owner.version(), 2 | 3) && matches_role(core, owner, owner.version())
}

/// The confirmation must name the exact transition reviewed by the user.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Gesture {
    ReviewFiles,
    ConfirmFiles,
    ReviewResources,
    ConfirmResources,
    Cancel,
}

impl Gesture {
    pub(super) fn binding(action: &Action) -> Option<(Self, &'static str)> {
        Some(match action {
            Action::ReviewFeedUpdate {} => (Self::ReviewFiles, "reader-feed-upgrade"),
            Action::ConfirmFeedUpdate {} => (Self::ConfirmFiles, "reader-feed-confirm"),
            Action::ReviewSubscriptionUpdate {} => (Self::ReviewResources, "reader-subscriptions-upgrade"),
            Action::ConfirmSubscriptionUpdate {} => (Self::ConfirmResources, "reader-subscriptions-confirm"),
            Action::CancelFeedUpdate {} => (Self::Cancel, "reader-feed-cancel"),
            _ => return None,
        })
    }
}

impl Workspace {
    pub(super) fn can_update_resources(&self) -> bool {
        self.feed.resources.available() && self.dashboard.provider_management()
            && matches!(self.feed.source, Source::Welcome | Source::Local)
            && self.apps[&READER].subject.version() == 2
            && self.reader_installation().is_some()
    }

    pub(super) fn accepts_upgrade(&self, gesture: Gesture) -> bool {
        let review = self.feed.review.as_ref();
        match gesture {
            Gesture::ReviewFiles => review.is_none() && self.can_upgrade_reader(),
            Gesture::ReviewResources => review.is_none() && self.can_update_resources(),
            Gesture::ConfirmFiles => {
                review.is_some_and(|r| r.status().version == Some(1))
                    && (self.can_upgrade_reader() || self.dashboard.android_connections())
            }
            Gesture::ConfirmResources => {
                review.is_some_and(|r| r.status().version == Some(2)) && self.can_update_resources()
            }
            Gesture::Cancel => review.is_some(),
        }
    }

    pub(super) fn apply_upgrade(&mut self, runtime: &mut Runtime, gesture: Gesture) -> Result<(), String> {
        match gesture {
            Gesture::ReviewFiles | Gesture::ReviewResources => self.review_reader(),
            Gesture::ConfirmFiles if !self.can_upgrade_reader() => {
                self.feed.review = None;
                self.feed.status =
                    Some("File selection is unavailable. Review the update again later.".into());
                self.refresh_reader_appearance(runtime)?;
                self.publish(runtime)?;
                return Err(DENIED.into());
            }
            Gesture::ConfirmFiles | Gesture::ConfirmResources => self.upgrade_reader(runtime)?,
            Gesture::Cancel => self.feed.dismiss(),
        }
        Ok(())
    }

    pub(super) fn reader_installation(&self) -> Option<InstallReview> {
        let owner = &self.apps[&READER].subject;
        let record = self.core.review_installation(ROLE).ok()??;
        let status = record.status();
        let version = owner.version();
        (matches!(version, 1 | 2)
            && status.enabled
            && !status.needs_confirmation
            && status.version == Some(version)
            && status.highest <= version + 1
            && matches_role(&self.core, owner, version))
        .then_some(record)
    }

    fn review_reader(&mut self) {
        self.feed.review = self.reader_installation();
        self.feed.status = self
            .feed
            .review
            .is_none()
            .then(|| "Reader changed. Reopen Cavetto to check its current version.".into());
    }

    fn upgrade_reader(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        let expected = self.feed.review.take().ok_or(DENIED)?;
        if self.reader_installation().as_ref() != Some(&expected) {
            self.feed.status = Some("Reader changed. Reopen Cavetto before updating.".into());
            return Ok(());
        }
        // The store is exclusively held by this Core. Pack only the compiled
        // role and preserve the JS installation, business data and sandbox.
        let prior = expected.status().version.ok_or(DENIED)?;
        let next = prior + 1;
        let bytes = manifest(next)?.pack(PAYLOAD)?;
        let selected = self.core.import_package(&bytes, &sha256_hex(&bytes));
        if selected.is_err() && self.apps[&READER].subject.is_live() {
            self.feed.status = Some("Update failed. The previous Reader is still active.".into());
            return Ok(());
        }
        let upgraded = selected.is_ok() && self.bind_reader(runtime, next).is_ok();
        if !upgraded {
            // Core can already have rolled back a failed activation. Reopen
            // only the exact original role, never another candidate.
            self.core.close(ROLE);
            if self
                .core
                .install_status(ROLE)
                .map_err(|_| DENIED)?
                .is_some_and(|status| status.version == Some(next))
            {
                self.core.rollback(ROLE)?;
            }
            self.bind_reader(runtime, prior)?;
        }
        // Existing policy compares both VM identity and role version.
        // Reader → Board grants become tombstones. Other matching links stay.
        self.access = ProviderAccess::activate_with_mounts(
            &mut self.core, runtime, &mut self.apps, self.signed_save.as_ref(),
        )?;
        self.feed.status = Some(
            if upgraded && next == 3 {
                "Reader updated. Review each address before refreshing. No request was sent."
            } else if upgraded {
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
        feed.resources = self.feed.resources.for_next_generation();
        feed.restore(&self.core, &subject, &mut articles);
        if feed.source == self.feed.source && feed.digest == self.feed.digest {
            feed.revision = self.feed.revision;
        }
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
