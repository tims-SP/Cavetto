//! Board owns received copies even after Images is closed or uninstalled.
//! Keep a handle to only the displayed PNG. Never project the source name.
use super::*;

#[derive(Default)]
pub(in crate::files_preview) struct Gallery {
    view: Option<View>,
    status: Option<&'static str>,
    error: Option<&'static str>,
}

struct View {
    recipient: Recipient,
    epoch: String,
    ids: Vec<String>,
    opened: Option<Opened>,
}

struct Opened {
    id: String,
    epoch: String,
    image: Index,
    preview: String,
    review: Option<Review>,
}

impl Workspace {
    pub(crate) fn board_images_payload(&mut self, runtime: &mut Runtime, payload: &mut Value) {
        if !self.image_controls_ready(BOARD)
            || payload["storageDenied"] == true
            || payload["unavailable"] == true
        {
            self.home_files.gallery = Gallery::default();
            return;
        }
        if self.refresh_image_view(runtime).is_err() {
            self.home_files.gallery = Gallery::default();
            payload["boardItemError"] = json!("Could not read shared images. Reopen Board.");
            return;
        }
        if let Some(id) = self.image_focus_id() {
            let Some(mut view) = self.home_files.gallery.view.take() else {
                return;
            };
            view.opened = self
                .open_board_image(&view, id)
                .ok()
                .filter(|open| self.image_focus_matches(runtime, &open.id, &open.image));
            self.home_files.gallery.status = None;
            self.home_files.gallery.error = view
                .opened
                .is_none()
                .then_some("This shared preview changed or is unavailable. Check Shared images.");
            self.home_files.gallery.view = Some(view);
        }
        let gallery = &self.home_files.gallery;
        if let Some(view) = &gallery.view {
            payload["boardImages"] = json!(view.ids);
            if let Some(open) = &view.opened {
                payload["boardItemEpoch"] = json!(open.epoch);
                payload["boardSnapshot"] = json!({"kind":"image-item","snapshotId":open.id,
                    "bytes":open.image.bytes().map(<[u8]>::len),"preview":open.preview});
                if let Some(review) = &open.review {
                    payload["boardItemRemoval"] =
                        json!({"kind":"image-item","id":open.id,"token":review.token});
                }
            }
        }
        if let Some(status) = gallery.status {
            payload["boardItemRemovalStatus"] = json!(status);
        }
        if let Some(error) = gallery.error {
            payload["boardItemError"] = json!(error);
        }
    }

    fn refresh_image_view(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        let recipient = self.image_recipient()?;
        let root = self.core.data_dir(&recipient.board)?;
        let ids = Index::list_images(&root).map_err(|_| DENIED)?;
        if !recipient.current(self) || !self.home_worker_current(runtime, BOARD) {
            return Err(DENIED.into());
        }
        let gallery = &mut self.home_files.gallery;
        let mut previous = gallery.view.take();
        if let Some(view) = &mut previous {
            if view.ids == ids && view.recipient.current(self) {
                let changed = view
                    .opened
                    .as_ref()
                    .is_some_and(|open| !open.image.current());
                if changed {
                    view.opened = None;
                    self.home_files.gallery.status = Some("changed");
                } else if let Some(opened) = &mut view.opened {
                    if opened.review.as_ref().is_some_and(|r| !r.current()) {
                        opened.review = None;
                        self.home_files.gallery.status = Some("changed");
                    }
                }
                self.home_files.gallery.view = previous;
                return Ok(());
            }
            if view.opened.is_some() {
                self.home_files.gallery.status = Some("changed");
            }
        }
        self.image_index(runtime, &recipient, &ids, None)?;
        self.home_files.gallery.view = Some(View {
            recipient,
            epoch: self.home_files.next_id()?,
            ids,
            opened: None,
        });
        Ok(())
    }

    pub(super) fn open_preview_changed(&self) -> bool {
        self.home_files
            .gallery
            .view
            .as_ref()
            .and_then(|view| view.opened.as_ref())
            .is_some_and(|open| !open.image.current())
    }

    pub(crate) fn image_removal_expired(&self) -> bool {
        self.home_files
            .gallery
            .view
            .as_ref()
            .and_then(|view| view.opened.as_ref())
            .and_then(|opened| opened.review.as_ref())
            .is_some_and(|review| !review.current())
    }

    pub(super) fn gallery_epoch(&self, intent: &ImageIntent) -> Option<&str> {
        let view = self.home_files.gallery.view.as_ref()?;
        if !view.recipient.current(self) {
            return None;
        }
        if let ImageIntent::Open(id) = intent {
            return view.ids.contains(id).then_some(&view.epoch);
        }
        let open = view.opened.as_ref()?;
        if !open.image.current() {
            return None;
        }
        let matches = match intent {
            ImageIntent::Close => true,
            ImageIntent::Remove(Removal::Review { id, epoch }) => {
                id == &open.id && epoch == &open.epoch && open.review.is_none()
            }
            ImageIntent::Remove(Removal::Cancel { id, token } | Removal::Confirm { id, token }) => {
                id == &open.id
                    && open
                        .review
                        .as_ref()
                        .is_some_and(|r| r.token == *token && r.current())
            }
            _ => false,
        };
        matches.then_some(&open.epoch)
    }

    pub(super) fn apply_image_view(&mut self, runtime: &mut Runtime, intent: ImageIntent) {
        let Some(mut view) = self.home_files.gallery.view.take() else {
            return;
        };
        self.home_files.gallery.status = None;
        self.home_files.gallery.error = None;
        match intent {
            ImageIntent::Open(id) => {
                view.opened = self.open_board_image(&view, id).ok();
                if view.opened.is_none() {
                    self.home_files.gallery.error =
                        Some("Could not open this shared preview. Check the copy on Board.");
                }
            }
            ImageIntent::Close => view.opened = None,
            ImageIntent::Remove(Removal::Confirm { .. }) => {
                self.home_files.gallery.status =
                    Some(match self.delete_board_image(runtime, &view) {
                        Ok(()) => "removed",
                        Err(reason) => reason,
                    });
                // Always consume the open copy and its approval. The next
                // projection reads the store even on an uncertain commit.
                return;
            }
            ImageIntent::Remove(Removal::Review { .. }) => {
                if let Some(open) = &mut view.opened {
                    open.review = self.home_files.next_id().ok().map(Review::new);
                }
            }
            ImageIntent::Remove(Removal::Cancel { .. }) => {
                if let Some(open) = &mut view.opened {
                    open.review = None;
                }
            }
            ImageIntent::Share { .. } | ImageIntent::Locate(_) | ImageIntent::Copy(_) => return,
        }
        self.home_files.gallery.view = Some(view);
    }

    fn open_board_image(&mut self, view: &View, id: String) -> Result<Opened, String> {
        if !view.ids.contains(&id) || !view.recipient.current(self) {
            return Err(DENIED.into());
        }
        let root = self.core.data_dir(&view.recipient.board)?;
        let image = Index::image(&root, &id, false).map_err(|_| DENIED)?;
        let preview = cavetto_host_images::checked_inline_png(image.bytes().ok_or(DENIED)?)?;
        if !view.recipient.current(self)
            || !image.current()
            || image.image_ids().map_err(|_| DENIED)? != view.ids
        {
            return Err(DENIED.into());
        }
        Ok(Opened {
            id,
            epoch: self.home_files.next_id()?,
            image: image.displayed().map_err(|_| DENIED)?,
            preview,
            review: None,
        })
    }

    fn delete_board_image(&self, runtime: &mut Runtime, view: &View) -> Result<(), &'static str> {
        let open = view.opened.as_ref().ok_or("changed")?;
        let review = open.review.as_ref().ok_or("changed")?;
        let root = self
            .core
            .data_dir(&view.recipient.board)
            .map_err(|_| "changed")?;
        let image = Index::image(&root, &open.id, true).map_err(|_| "failed")?;
        let ids = image.image_ids().map_err(|_| "failed")?;
        if ids != view.ids || !open.image.same_revision(&image) {
            return Err("changed");
        }
        self.image_index(runtime, &view.recipient, &ids, Some(("remove", &open.id)))
            .map_err(|_| "changed")?;
        image
            .remove_image(&open.image, || {
                view.recipient.current(self)
                    && review.current()
                    && self.home_role_current(BOARD)
                    && self.home_worker_current(runtime, BOARD)
            })
            .map_err(|_| "failed")
    }
}
