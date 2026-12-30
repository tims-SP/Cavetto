//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! Linux desktop mediation for the built-in Files, Images and Board roles.
use crate::{sha256_hex, Mounted, Runtime, Subject, Target, Workspace, BOARD, FILES, IMAGES};
use cavetto_core::storage::{AppStorageLease, HomeText, HomeTextReview};
use serde_json::{json, Value};
use std::time::Instant;

mod approval;
mod board;
mod images;
mod projection;
mod removal;
mod request;
mod store;

use removal::{Removal, Removals};
pub use request::HomeTextRequest;
use request::Intent;
use store::{Index, Policy};

const DENIED: &str = "Home selection or sharing permission changed";

#[derive(Default)]
pub(crate) struct HomeFiles {
    enabled: bool,
    sequence: u64,
    files: Option<Binding>,
    images: Option<Binding>,
    sender: images::Sender,
    gallery: images::Gallery,
    board: Option<Binding>,
    frame: Option<Frame>,
    pending: Option<Review>,
    selected: Option<Selection>,
    policy: Option<Policy>,
    notice: Option<String>,
    receipt: Option<Value>,
    focus: Option<Selection>,
    removals: Removals,
}

struct Binding {
    target: Target,
    owner: Subject,
    worker: Subject,
    supported: bool,
    remove: bool,
    image_copies: bool,
}

impl Binding {
    fn current(&self, app: &Mounted) -> bool {
        self.owner == app.subject
            && self.owner.is_live()
            && app.target == self.target
            && self.worker.is_live()
    }
}

struct Frame {
    epoch: String,
    names: Vec<String>,
}

struct Review {
    id: String,
    file: String,
    expires: Instant,
    decision: Decision,
}

enum Decision {
    Read(HomeTextReview),
    Share { selection: String, policy: Policy },
}

struct Selection {
    id: String,
    file: String,
    text: HomeText,
    recipient: Option<Recipient>,
    shared: Option<(String, Policy)>,
}

struct Recipient {
    board: Subject,
    lease: AppStorageLease,
}

impl Recipient {
    fn current(&self, workspace: &Workspace) -> bool {
        workspace.home_actor(BOARD) == Some(&self.board) && self.lease.permits(&self.board)
    }
}

impl HomeFiles {
    fn clear_selection(&mut self) {
        self.selected = None;
        self.pending = None;
        self.receipt = None;
        self.notice = None;
    }

    fn leave(&mut self) {
        self.clear_selection();
        self.frame = None;
        self.policy = None;
    }

    fn next_id(&mut self) -> Result<String, String> {
        self.sequence = self.sequence.checked_add(1).ok_or(DENIED)?;
        Ok(format!("h{:016x}", self.sequence))
    }

    fn snapshot_id(&self, request: &str) -> Result<String, String> {
        let owner = &self.files.as_ref().ok_or(DENIED)?.owner;
        let digest = sha256_hex(format!("home-text/{}/{request}", owner.generation()).as_bytes());
        Ok(format!(
            "{}-{}-{}-{}-{}",
            &digest[..8],
            &digest[8..12],
            &digest[12..16],
            &digest[16..20],
            &digest[20..32]
        ))
    }
}

impl Workspace {
    /// Only the bundled desktop can distinguish window clicks from RPC input.
    pub fn set_home_text_available(&mut self, enabled: bool) {
        if !enabled {
            self.home_files.leave();
            self.home_files.focus = None;
            self.home_files.removals = Removals::default();
        }
        if !enabled {
            self.retire_image_selection();
            self.home_files.gallery = images::Gallery::default();
        }
        self.home_files.enabled = enabled;
    }

    fn home_actor(&self, role: usize) -> Option<&Subject> {
        if !self.home_files.enabled
            || !self.dashboard.provider_management()
            || self.signed_save.is_some()
        {
            return None;
        }
        let binding = match role {
            BOARD => self.home_files.board.as_ref()?,
            FILES => self.home_files.files.as_ref()?,
            IMAGES => self.home_files.images.as_ref()?,
            _ => return None,
        };
        (binding.supported && binding.current(self.apps.get(&role)?)).then_some(&binding.owner)
    }

    fn home_ready(&self) -> bool {
        self.dashboard.section == crate::workspace::Section::Home
            && (self.active == FILES || self.companion() == Some(FILES))
            && self.picker.is_none()
            && self.library.request.is_none()
            && !self.saving()
            && !self.remote.checking()
            && self.home_actor(FILES).is_some()
    }

    fn share_current(&self, selected: &Selection, policy: Policy) -> bool {
        !policy.blocked
            && self
                .home_actor(FILES)
                .is_some_and(|owner| selected.text.is_current(owner))
            && selected
                .recipient
                .as_ref()
                .is_some_and(|target| target.current(self))
    }
}
