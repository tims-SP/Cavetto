//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
//! A mounted surface may outlive a grant. Hold the exact storage authority
//! used to expose a projection until that surface is hidden or re-published.
//! A save keeps its own lease across the picker and worker, independent of UI.
use super::{
    provider_access::Link, Action, Runtime, Workspace, APPS, BOARD, BOOKS, HOME, IMAGES, READER,
    VIDEO,
};
use cavetto_core::storage::AppStorageLease;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) const DENIED: &str = "Storage access is unavailable for this app.";

// One opaque document per installed provider. Only the application interprets
// it. The mounted caller cannot name another sandbox or choose a storage key.
const VIEW_KEY: &str = "cavetto.view.preferences.v1";
const VIEW_LIMIT: usize = 512;

fn valid_snapshot(value: &Value) -> bool {
    value.is_null() || value.as_str().is_some_and(|s| s.len() <= VIEW_LIMIT)
}

enum Projection {
    Visible(AppStorageLease),
    Denied(u64),
}

#[derive(Default)]
pub(super) struct Projections {
    visible: BTreeMap<usize, Projection>,
    pub(super) board_denied: bool,
}

fn owns_private_data(role: usize) -> bool {
    matches!(role, HOME | BOARD | IMAGES | BOOKS | VIDEO)
}

impl Workspace {
    pub(super) fn view_preferences(&self, role: usize) -> Option<Value> {
        let lease = self.provider_storage(role, ()).ok()?;
        let subject = &self.apps.get(&role)?.subject;
        let result = self.core.gateway(subject).ok()?.invoke(
            subject.generation(), "storage.app", "get", &json!({"key":VIEW_KEY}),
        ).ok()?;
        let value = result.get("value")?;
        (lease.permits(subject) && result["key"] == VIEW_KEY && valid_snapshot(value))
            .then(|| json!({"version":1, "value":value}))
    }

    pub(super) fn store_view_preferences(
        &self,
        role: usize,
        expected: Value,
        value: String,
        lease: &AppStorageLease,
    ) -> Result<(), String> {
        if !self.current_storage(role, lease) {
            return Err(DENIED.into());
        }
        if !valid_snapshot(&expected) || value.len() > VIEW_LIMIT {
            return Err("Invalid view preferences".into());
        }
        let subject = &self.apps[&role].subject;
        let receipt = self.core.gateway(subject)?.invoke(
            subject.generation(), "storage.app", "set",
            &json!({"key":VIEW_KEY,"expected":expected,"value":value}),
        )?;
        if receipt["key"] != VIEW_KEY || receipt["ok"] != true || !lease.permits(subject) {
            return Err("Could not confirm view preferences".into());
        }
        Ok(())
    }

    pub(super) fn provider_storage<T: Send + 'static>(
        &self,
        role: usize,
        resource: T,
    ) -> Result<AppStorageLease, String> {
        let owner = self.apps.get(&role).ok_or(DENIED)?;
        if (!owns_private_data(role) && role != READER) || owner.subject.app() != APPS[role] {
            return Err(DENIED.into());
        }
        self.core
            .hold_app_storage(&owner.subject, resource)
            .map_err(|_| DENIED.to_owned())
    }

    fn current_storage(&self, role: usize, lease: &AppStorageLease) -> bool {
        self.apps
            .get(&role)
            .is_some_and(|app| lease.permits(&app.subject))
    }

    fn picker_expired(&self) -> bool {
        self.picker
            .as_ref()
            .is_some_and(|picker| !self.current_storage(BOARD, &picker.storage) ||
                picker.source_storage.as_ref().is_some_and(|(owner, lease)| !lease.permits(owner)))
    }

    /// Wake the owner when a storage decision changes, even without input.
    pub fn set_storage_waker(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.storage_waker = Some(std::sync::Arc::new(move |capability| {
            if capability == "storage.app" {
                wake();
            }
        }));
        for &role in self.projections.visible.keys() {
            self.observe_storage(role);
        }
    }

    fn observe_storage(&self, role: usize) {
        if let (Some(owner), Some(wake)) = (self.apps.get(&role), &self.storage_waker) {
            if let Ok(gateway) = self.core.gateway(&owner.subject) {
                gateway.permissions().set_change_waker(wake);
            }
        }
    }

    pub(super) fn grant_revision(&self, role: usize) -> Option<u64> {
        let owner = self.apps.get(&role)?;
        Some(
            self.core
                .gateway(&owner.subject)
                .ok()?
                .permissions()
                .grant_revision(),
        )
    }

    pub(super) fn storage_expired(&self) -> bool {
        self.picker_expired()
            || self
                .projections
                .visible
                .iter()
                .any(|(&role, projection)| match projection {
                    Projection::Visible(lease) => !self.current_storage(role, lease),
                    Projection::Denied(revision) => self.grant_revision(role) != Some(*revision),
                })
    }

    pub(super) fn reconcile_storage(
        &mut self,
        runtime: &mut Runtime,
        visible: &[usize],
    ) -> Result<(), String> {
        if self.picker_expired() {
            self.cancel();
            self.status = "Save cancelled. Storage access expired.".into();
        }
        let reader = visible.contains(&READER);
        let sharing = reader && self.provider_allowed(Link::Collect);
        let books_to_board = visible.contains(&BOOKS) && self.provider_allowed(Link::BooksCollect);
        let board_from_books = visible.contains(&BOARD) && self.provider_allowed(Link::BooksCollect);
        self.projections
            .visible
            .retain(|&role, _| visible.contains(&role) || (role == BOARD && (sharing || books_to_board)) || (role == BOOKS && board_from_books));
        if reader {
            // Do not inspect Board's storage on behalf of a disconnected Reader.
            let denied = sharing && !self.permits_projection(BOARD);
            let renew = self.feed_has_registrations() && match self.projections.visible.get(&READER) {
                Some(Projection::Visible(lease)) => !self.current_storage(READER, lease),
                Some(Projection::Denied(revision)) => self.grant_revision(READER) != Some(*revision),
                None => true,
            };
            if self.projections.board_denied != denied || renew {
                self.projections.board_denied = denied;
                self.refresh_reader_appearance(runtime)?;
            }
        }
        Ok(())
    }

    fn projection_lease(&mut self, role: usize) -> Result<AppStorageLease, String> {
        let lease = self.provider_storage(role, ())?;
        // Both indices may have changed while hidden or between polls
        // during a revoke/regrant. Live projections reuse their lease.
        if role == IMAGES {
            self.media.defer_images();
            self.media
                .resume_images(&self.core, &self.apps[&role].subject, &lease)?;
        }
        if role == BOOKS {
            self.media.defer_books();
            self.media
                .resume_books(&self.core, &self.apps[&role].subject, &lease)?;
        }
        if role == VIDEO {
            if !self.media.videos_authorized(&self.apps[&role].subject) {
                self.release_video_access();
            }
            self.media
                .resume_videos(&self.core, &self.apps[&role].subject, &lease)?;
        }
        Ok(lease)
    }

    fn projection_current(&self, role: usize) -> bool {
        matches!(self.projections.visible.get(&role),
            Some(Projection::Visible(lease)) if self.current_storage(role, lease))
    }

    pub(super) fn permits_projection(&mut self, role: usize) -> bool {
        if self.projection_current(role) {
            return true;
        }
        self.projections.visible.remove(&role);
        // Observe before admission so a grant racing the failed check is not
        // missed. Never retain private data or a revoked handle while denied.
        self.observe_storage(role);
        let revision = self.grant_revision(role);
        if let Ok(lease) = self.projection_lease(role) {
            self.projections
                .visible
                .insert(role, Projection::Visible(lease));
            return true;
        }
        if role == IMAGES {
            self.media.defer_images();
        }
        if role == BOOKS {
            self.media.defer_books();
        }
        if role == VIDEO && !self.apps.get(&VIDEO)
            .is_some_and(|app| self.media.videos_authorized(&app.subject))
        {
            self.media.defer_videos();
            self.release_video_access();
        }
        if let Some(revision) = revision {
            self.projections
                .visible
                .insert(role, Projection::Denied(revision));
        }
        false
    }

    pub(super) fn storage_for_action(
        &mut self,
        owner: usize,
        action: &Action,
    ) -> Result<Option<AppStorageLease>, String> {
        if owner == VIDEO && !self.permits_projection(VIDEO) {
            return Err(DENIED.into());
        }
        let role = match (owner, action) {
            // The launcher remains useful even without the private canvas.
            (HOME, Action::OpenWorkspaceApp { .. }) => return Ok(None),
            (READER, Action::Collect { .. }) => {
                if !self.provider_allowed(Link::Collect) {
                    return Err("article sharing unavailable".into());
                }
                BOARD
            }
            (VIDEO, _) if self.media.videos.has_player() => {
                if self.video_access_live() {
                    return Ok(None);
                }
                self.stop_playback()?;
                return Err(DENIED.into());
            }
            (IMAGES, _) if self.media.images_deferred => return Err(DENIED.into()),
            #[cfg(target_os = "linux")]
            (BOOKS, Action::BooksRemoveExcerpt { .. }) if !self.projection_current(BOOKS) => {
                return Err(DENIED.into());
            }
            (BOOKS, _) if !self.permits_projection(BOOKS) => return Err(DENIED.into()),
            // Opening a decoder takes a separate cancellable stream lease.
            (VIDEO, Action::VideoPlay) => return Ok(None),
            _ if owns_private_data(owner) => owner,
            _ => return Ok(None),
        };
        let lease = self.provider_storage(role, ())?;
        // A new grant cannot authorize a command from the previous gallery.
        // Let the next projection reload the index before accepting edits.
        if role == IMAGES && !self.projection_current(role) {
            return Err(DENIED.into());
        }
        Ok(Some(lease))
    }

    pub(super) fn denied_projection(&mut self, role: usize) -> Option<Value> {
        if !owns_private_data(role) {
            return None;
        }
        let stopped = role == VIDEO && self.media.videos.has_player() && !self.video_access_live();
        if stopped {
            self.media.videos.stop();
            self.release_video_access();
            self.projections.visible.remove(&VIDEO);
        }
        if self.permits_projection(role) {
            return None;
        }
        Some(match role {
            BOARD => json!({
                "items": [], "unavailable": true, "saveBlocked": true, "storageDenied": true
            }),
            HOME => json!({
                "placements": [], "next_id": 1, "primary": self.primary_home(),
                "recent": [], "storageDenied": true, "status": "Canvas storage access is unavailable."
            }),
            IMAGES => json!({
                "items": [], "available": [], "selected": null,
                "status": "Image storage access is unavailable."
            }),
            BOOKS => json!({
                "shelf": [], "available": [], "current": null, "excerpts": [],
                "status": "Book storage access is unavailable."
            }),
            VIDEO => json!({
                    "playlist": [], "available": [], "current": null,
                    "position": 0, "playing": false, "surface": false,
                    "playback": "unsupported", "subtitle_files": [],
                    "status": "Video storage access is unavailable."
            }),
            _ => return None,
        })
    }
}
