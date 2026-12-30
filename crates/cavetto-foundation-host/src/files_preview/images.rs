//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! The desktop authenticates each button separately. The sender can copy
//! only its displayed preview. Only Board can open or remove a received PNG.
use super::{approval, Index, Recipient, Removal, Runtime, Workspace, BOARD, DENIED, IMAGES};
use serde_json::{json, Value};
use std::time::Instant;

mod gallery;
mod request;
mod sender;

pub(super) use gallery::Gallery;
pub(super) use request::ImageIntent;
pub(super) use sender::Sender;

struct Review {
    token: String,
    expires: Instant,
}

impl Review {
    fn new(token: String) -> Self {
        Self {
            token,
            expires: Instant::now() + approval::REVIEW_TIME,
        }
    }

    fn current(&self) -> bool {
        Instant::now() < self.expires
    }
}

impl Workspace {
    pub(super) fn image_role_ready(&self, role: usize) -> bool {
        self.dashboard.section == crate::workspace::Section::Home
            && (self.active == role || self.companion() == Some(role))
            && self.picker.is_none()
            && self.library.request.is_none()
            && !self.saving()
            && !self.remote.checking()
            && self.home_actor(role).is_some()
    }

    fn image_controls_ready(&self, role: usize) -> bool {
        self.image_role_ready(role)
            && self
                .home_files
                .board
                .as_ref()
                .is_some_and(|binding| binding.image_copies)
            && self.home_actor(BOARD).is_some()
    }

    pub(crate) fn export_image(
        &mut self,
        runtime: &Runtime,
        id: &str,
        copy: bool,
        lease: cavetto_core::storage::AppStorageLease,
    ) -> Result<(), String> {
        use crate::providers::PngExport;
        let offer = self.image_role_ready(IMAGES)
            && self.home_worker_current(runtime, IMAGES)
            && self.home_role_current(IMAGES);
        let mode = match (copy, offer) {
            (true, false) => return Err(DENIED.into()),
            (true, true) => PngExport::Copy,
            (false, true) => PngExport::OfferCopy,
            (false, false) => PngExport::Original,
        };
        let app = &self.apps[&IMAGES];
        let worker = runtime.subject(app.target)?.clone();
        let business = self.core.data_dir(&app.subject)?;
        self.media.images.export_png_file(
            &self.core,
            &business,
            app.subject.installation(),
            id,
            mode,
            || {
                lease.permits(&app.subject)
                    && runtime
                        .subject(app.target)
                        .is_ok_and(|live| live == &worker && live.is_live())
            },
        )?;
        self.status = format!("Images · {}", self.media.images.status);
        Ok(())
    }

    fn image_recipient(&self) -> Result<Recipient, String> {
        Ok(Recipient {
            board: self.home_actor(BOARD).ok_or(DENIED)?.clone(),
            lease: self.provider_storage(BOARD, ())?,
        })
    }

    fn image_index(
        &self,
        runtime: &mut Runtime,
        recipient: &Recipient,
        ids: &[String],
        operation: Option<(&str, &str)>,
    ) -> Result<&'static str, String> {
        if !recipient.current(self) || !self.home_worker_current(runtime, BOARD) {
            return Err(DENIED.into());
        }
        let mut value = json!({"ids":ids});
        let mut expected = ids.to_vec();
        let status = match operation {
            None => "ready",
            Some(("append", id)) if !ids.iter().any(|row| row == id) => {
                value["append"] = json!(id);
                expected.push(id.to_owned());
                expected.sort_unstable();
                "received"
            }
            Some(("remove", id)) if ids.iter().filter(|row| row.as_str() == id).count() == 1 => {
                value["remove"] = json!(id);
                expected.retain(|row| row != id);
                "removed"
            }
            _ => return Err(DENIED.into()),
        };
        let reply = runtime.message(
            self.apps[&BOARD].target,
            &json!({"type":"board_image_index","value":value}),
        )?;
        if !recipient.current(self) || !self.home_worker_current(runtime, BOARD) {
            return Err(DENIED.into());
        }
        if status == "received" && ids.len() == 32 && reply == json!({"status":"full"}) {
            return Ok("full");
        }
        if expected.len() > 32 || reply != json!({"status":status,"ids":expected}) {
            return Err(DENIED.into());
        }
        Ok(status)
    }
}
