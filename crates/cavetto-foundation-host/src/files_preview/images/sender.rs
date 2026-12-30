//! Selection and one-use consent stay with the live Images surface.
use super::*;
use crate::sha256_hex;
use cavetto_core::{storage::AppStorageLease, Subject};
use std::sync::Arc;

#[derive(Default)]
pub(in crate::files_preview) struct Sender {
    generation: u64,
    selection: Option<Selection>,
    focus: Option<Selection>,
}

struct Selection {
    id: String,
    item: String,
    preview: Arc<str>,
    owner: Subject,
    lease: AppStorageLease,
    recipient: Recipient,
    review: Option<Review>,
    delivered: Option<Delivery>,
    notice: Option<&'static str>,
}

struct Delivery {
    shortcut: Review,
    snapshot: String,
    image: Index,
}

impl Selection {
    fn current(&self, workspace: &Workspace) -> bool {
        workspace.image_controls_ready(IMAGES) && self.bound(workspace)
    }

    fn bound(&self, workspace: &Workspace) -> bool {
        workspace.home_actor(IMAGES) == Some(&self.owner)
            && self.lease.permits(&self.owner)
            && self.recipient.current(workspace)
            && workspace
                .media
                .images
                .selected_preview()
                .is_some_and(|(id, preview)| id == self.item && Arc::ptr_eq(preview, &self.preview))
    }

    fn snapshot_id(&self, request: &str) -> String {
        let digest =
            sha256_hex(format!("image-preview/{}/{request}", self.owner.generation()).as_bytes());
        format!(
            "{}-{}-{}-{}-{}",
            &digest[..8],
            &digest[8..12],
            &digest[12..16],
            &digest[16..20],
            &digest[20..32]
        )
    }
}

impl Workspace {
    pub(crate) fn retire_image_selection(&mut self) {
        self.home_files.sender.selection = None;
    }

    pub(crate) fn select_image(
        &mut self,
        id: Option<&str>,
        generation: Option<u64>,
    ) -> Result<(), String> {
        if let Some(next) = generation {
            if self.home_actor(IMAGES).is_none()
                || next <= self.home_files.sender.generation
                || next >= 1 << 53
            {
                return Err(DENIED.into());
            }
            self.home_files.sender.generation = next;
        } else if id.is_none() {
            return Err(DENIED.into());
        }
        let business = self.core.data_dir(&self.apps[&IMAGES].subject)?;
        if let Some(id) = id {
            self.media.images.select(&business, id)
        } else {
            self.media.images.clear_selection(&business)
        }
    }

    fn bind_image_selection(&mut self) -> Option<Selection> {
        let (item, preview) = self.media.images.selected_preview()?;
        let selected = Selection {
            id: self.home_files.next_id().ok()?,
            item: item.to_owned(),
            preview: preview.clone(),
            owner: self.home_actor(IMAGES)?.clone(),
            lease: self.provider_storage(IMAGES, ()).ok()?,
            recipient: self.image_recipient().ok()?,
            review: None,
            delivered: None,
            notice: None,
        };
        selected.current(self).then_some(selected)
    }

    pub(crate) fn image_sharing_payload(&mut self, payload: &mut Value) {
        if self.home_actor(IMAGES).is_none() || payload["storageDenied"] == true {
            self.retire_image_selection();
            return;
        }
        // Keep the selection counter synchronized when Board is unavailable.
        // An empty object grants no delivery action.
        payload["imageSharing"] = json!({});
        // While Images is visible the destination can be offscreen. Observe
        // its permission revision before admission, including a denied grant,
        // so a revoke or regrant can retire the panel without a second click.
        if payload["selected"].as_str().is_none()
            || !self.image_controls_ready(IMAGES)
            || !self.permits_projection(BOARD)
        {
            self.retire_image_selection();
            return;
        }
        if !self
            .home_files
            .sender
            .selection
            .as_ref()
            .is_some_and(|s| s.current(self))
        {
            self.home_files.sender.selection = self.bind_image_selection();
        }
        let sender = &mut self.home_files.sender;
        let Some(selected) = &mut sender.selection else {
            return;
        };
        if payload["selected"] != selected.item {
            sender.selection = None;
            return;
        }
        if selected.review.as_ref().is_some_and(|r| !r.current()) {
            selected.review = None;
            selected.notice = Some("changed");
        }
        let mut sharing = json!({"selection":{
            "id":selected.item,"selectionId":selected.id,"selectionGeneration":sender.generation,
        }});
        if let Some(review) = &selected.review {
            sharing["selection"]["requestId"] = json!(review.token);
            sharing["approval"] = json!(review.token);
        }
        if let Some(copy) = &selected.delivered {
            if !copy.image.current() {
                selected.delivered = None;
                selected.notice = Some("changed");
            } else if copy.shortcut.current() {
                sharing["openId"] = json!(copy.shortcut.token);
            } else {
                selected.delivered = None;
            }
        }
        if let Some(notice) = selected.notice {
            sharing["notice"] = json!(notice);
        }
        payload["imageSharing"] = sharing;
    }

    pub(crate) fn image_approval_expired(&self) -> bool {
        self.home_files
            .sender
            .selection
            .as_ref()
            .is_some_and(|selected| {
                selected
                    .review
                    .as_ref()
                    .is_some_and(|review| !review.current())
                    || selected
                        .delivered
                        .as_ref()
                        .is_some_and(|copy| !copy.shortcut.current())
            })
    }

    pub(super) fn sender_epoch(
        &self,
        selection: &str,
        generation: u64,
        request: Option<&str>,
    ) -> Option<&str> {
        let sender = &self.home_files.sender;
        let shown = sender.selection.as_ref()?;
        (shown.id == selection
            && sender.generation == generation
            && shown.current(self)
            && shown.review.as_ref().is_none_or(Review::current)
            && request == shown.review.as_ref().map(|r| r.token.as_str()))
        .then_some(&shown.id)
    }

    pub(super) fn apply_image_share(
        &mut self,
        runtime: &mut Runtime,
        reply: Option<(String, bool)>,
    ) {
        let Some(mut selected) = self.home_files.sender.selection.take() else {
            return;
        };
        if !selected.current(self)
            || !self.home_worker_current(runtime, BOARD)
            || !self.home_role_current(BOARD)
        {
            return;
        }
        // Take the review before any receiver operation. A failed read-back
        // cannot be retried with the previous consent.
        selected.delivered = None;
        selected.notice = match (reply, selected.review.take()) {
            (None, None) => {
                let Ok(token) = self.home_files.next_id() else {
                    return;
                };
                selected.review = Some(Review::new(token));
                None
            }
            (Some((token, confirm)), Some(review)) if token == review.token && review.current() => {
                Some(if confirm {
                    match self.deliver_image(runtime, &selected, &review) {
                        Ok(Some(delivered)) => {
                            selected.delivered = Some(delivered);
                            "sent"
                        }
                        Ok(None) => "full",
                        Err(_) => "unconfirmed",
                    }
                } else {
                    "cancelled"
                })
            }
            _ => Some("changed"),
        };
        self.home_files.sender.selection = Some(selected);
    }

    fn deliver_image(
        &mut self,
        runtime: &mut Runtime,
        selected: &Selection,
        review: &Review,
    ) -> Result<Option<Delivery>, String> {
        let id = selected.snapshot_id(&review.token);
        let token = self.home_files.next_id()?;
        let png = cavetto_host_images::inline_png_bytes(&selected.preview)?;
        let root = self.core.data_dir(&selected.recipient.board)?;
        let image = Index::image(&root, &id, true).map_err(|_| DENIED)?;
        let ids = image.image_ids().map_err(|_| DENIED)?;
        if image.bytes().is_some() || !review.current() || !selected.current(self) {
            return Err(DENIED.into());
        }
        if self.image_index(runtime, &selected.recipient, &ids, Some(("append", &id)))? == "full" {
            return Ok(None);
        }
        let image = image
            .commit_displayed(png, || {
                review.current()
                    && selected.current(self)
                    && self.home_worker_current(runtime, IMAGES)
                    && self.home_worker_current(runtime, BOARD)
                    && self.home_role_current(IMAGES)
                    && self.home_role_current(BOARD)
            })
            .map_err(|_| DENIED)?;
        Ok(Some(Delivery {
            shortcut: Review::new(token),
            snapshot: id,
            image,
        }))
    }

    pub(super) fn shortcut_changed(&self, id: &str) -> bool {
        self.home_files
            .sender
            .selection
            .as_ref()
            .and_then(|selected| selected.delivered.as_ref())
            .is_some_and(|copy| {
                copy.shortcut.token == id && (!copy.shortcut.current() || !copy.image.current())
            })
    }

    pub(super) fn image_shortcut_epoch(&self, id: &str) -> Option<&str> {
        let selected = self.home_files.sender.selection.as_ref()?;
        let delivered = selected.delivered.as_ref()?;
        (selected.current(self)
            && selected.review.is_none()
            && delivered.shortcut.token == id
            && delivered.shortcut.current()
            && delivered.image.current())
        .then_some(&selected.id)
    }

    pub(super) fn locate_image(&mut self, runtime: &Runtime) {
        let Some(selected) = self.home_files.sender.selection.take() else {
            return;
        };
        if selected.current(self)
            && self.home_worker_current(runtime, BOARD)
            && self.home_role_current(BOARD)
            && selected
                .delivered
                .as_ref()
                .is_some_and(|d| d.shortcut.current() && d.image.current())
            && self.open_app(BOARD).is_ok()
            && self.active == BOARD
        {
            self.home_files.sender.focus = Some(selected);
        }
    }

    // Keep the sending lease and the original file handle alive across exactly
    // one navigation. A normal Board visit never reads an Images selection.
    pub(super) fn image_focus_id(&self) -> Option<String> {
        Some(
            self.home_files
                .sender
                .focus
                .as_ref()?
                .delivered
                .as_ref()?
                .snapshot
                .clone(),
        )
    }

    pub(super) fn image_focus_matches(&self, runtime: &Runtime, id: &str, image: &Index) -> bool {
        self.active == BOARD
            && self.home_worker_current(runtime, IMAGES)
            && self.home_worker_current(runtime, BOARD)
            && self.home_role_current(IMAGES)
            && self.home_role_current(BOARD)
            && self
                .home_files
                .sender
                .focus
                .as_ref()
                .is_some_and(|selected| {
                    selected.bound(self)
                        && selected.delivered.as_ref().is_some_and(|copy| {
                            copy.shortcut.current()
                                && copy.snapshot == id
                                && copy.image.same_revision(image)
                        })
                })
    }

    pub(in crate::files_preview) fn finish_image_focus(&mut self, published: bool) {
        if self.home_files.sender.focus.take().is_some() && !published {
            self.home_files.gallery = Gallery::default();
        }
    }
}
