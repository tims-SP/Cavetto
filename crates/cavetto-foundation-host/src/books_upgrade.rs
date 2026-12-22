//! Native provenance and installation review for the fixed bundled Books role.
//! Application data and JS artifacts are preserved; no sharing grant is implied.
use super::{bundled_manifest, install_bundled, provider_access::ProviderAccess, workspace::Section,
    Action, Core, HostEvent, Manifest, Mounted, Runtime, Subject, Workspace, BOOKS};
use cavetto_core::install::InstallReview;
use cavetto_scene_mutation::contract::EventPhase;
use serde_json::{json, Value};

const ROLE: &str = "books";
const PAYLOAD: &[u8] = b"books:books:foundation";
const DENIED: &str = "Books update request expired or unavailable";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Intent { Review, Confirm, Cancel }

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BooksUpdateRequest { intent: Intent, caller: Subject, revision: u64 }

pub(super) fn role_manifest(version: u64) -> Result<Manifest, String> {
    let mut manifest = bundled_manifest(ROLE)?;
    manifest.version = version;
    if version == 1 { manifest.dependencies.retain(|dependency| dependency.provider != "staging-board"); }
    Ok(manifest)
}

fn matches_role(core: &Core, owner: &Subject, version: u64) -> bool {
    owner.version() == version && role_manifest(version)
        .is_ok_and(|manifest| core.matches_active_package(owner, &manifest, PAYLOAD) == Ok(true))
}

impl Workspace {
    fn books_installation(&self) -> Option<InstallReview> {
        let owner = &self.apps.get(&BOOKS)?.subject;
        let record = self.core.review_installation(ROLE).ok()??;
        let status = record.status();
        (status.enabled && !status.needs_confirmation && status.version == Some(1) && status.highest <= 2
            && matches_role(&self.core, owner, 1)).then_some(record)
    }

    fn books_interface_ready(&self) -> bool {
        self.apps.get(&BOOKS).and_then(|owner| self.core.presentation_state().scene(owner.mount).ok())
            .and_then(|scene| scene.find_by_public_id("books").and_then(|id| scene.node(id)))
            .and_then(|node| node.attrs.get("data-books-sharing")).and_then(Value::as_str) == Some("v2")
    }

    pub(super) fn books_update_state(&mut self) -> Value {
        let current = self.apps.get(&BOOKS).is_some_and(|owner| matches_role(&self.core, &owner.subject, 2));
        let interface_ready = self.books_interface_ready();
        let upgrade = if interface_ready && self.dashboard.provider_management() && self.books_installation().is_some() {
            Some(if self.books_update_review.is_some() { "confirm" } else { "available" })
        } else { None };
        let sharing = if !current { "needs_update" }
            else if self.provider_allowed(super::provider_access::Link::BooksCollect) { "allowed" } else { "review" };
        json!({"update":upgrade,"sharing":sharing,"interfaceReady":interface_ready,"status":self.books_update_status})
    }

    fn accepts_books_update(&self, intent: Intent) -> bool {
        self.books_interface_ready() && self.dashboard.provider_management() && self.dashboard.section == Section::Home &&
            (self.active == BOOKS || self.companion() == Some(BOOKS)) &&
            !self.saving() && self.picker.is_none() && self.library.request.is_none() &&
            !self.feed.selecting() && !self.access.reviewing() && self.books_installation().is_some() &&
            (intent == Intent::Review) == self.books_update_review.is_none()
    }

    pub(super) fn books_update_request(&self, owner: usize, event: &HostEvent, action: &Action)
        -> Result<Option<BooksUpdateRequest>, String> {
        let (intent, id) = match action {
            Action::ReviewBooksUpdate {} => (Intent::Review, "book-update-review"),
            Action::ConfirmBooksUpdate {} => (Intent::Confirm, "book-update-confirm"),
            Action::CancelBooksUpdate {} => (Intent::Cancel, "book-update-cancel"),
            _ => return Ok(None),
        };
        let node = self.scene.node(event.target_node_id).ok_or(DENIED)?;
        if owner != BOOKS || event.event_type != "click" || event.phase != EventPhase::Target ||
            event.origin_node_id.is_some() || !self.scene.matches_surface_control(event.target_node_id, id, event.scene_revision) ||
            node.name != "button" || node.attrs.get("disabled").and_then(Value::as_bool) == Some(true) ||
            !self.accepts_books_update(intent) { return Err(DENIED.into()); }
        Ok(Some(BooksUpdateRequest {intent, caller:self.apps[&BOOKS].subject.clone(),
            revision:self.scene.revision().checked_add(1).ok_or(DENIED)?}))
    }

    /// Consume one native gesture, bound to the exact role and displayed revision.
    pub fn apply_books_update_request(&mut self, runtime: &mut Runtime, request: BooksUpdateRequest) -> Result<(), String> {
        if request.revision != self.scene.revision() || request.caller != self.apps[&BOOKS].subject ||
            !self.accepts_books_update(request.intent) { return Err(DENIED.into()); }
        match request.intent {
            Intent::Review => { self.books_update_review = self.books_installation(); self.books_update_status = None; }
            Intent::Cancel => { self.books_update_review = None; self.books_update_status = Some("Books unchanged.".into()); }
            Intent::Confirm => self.upgrade_books(runtime)?,
        }
        self.publish(runtime)
    }

    fn upgrade_books(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        let expected = self.books_update_review.take().ok_or(DENIED)?;
        if self.books_installation().as_ref() != Some(&expected) { return Err(DENIED.into()); }
        self.book_scan = None;
        let selected = install_bundled(&mut self.core, ROLE);
        if selected.is_err() && self.apps[&BOOKS].subject.is_live() {
            self.books_update_status = Some("Update failed. The previous Books is still active.".into());
            return Ok(());
        }
        let upgraded = selected.is_ok() && self.bind_books(runtime, 2).is_ok();
        if !upgraded {
            self.core.close(ROLE);
            if self.core.install_status(ROLE).map_err(|_| DENIED)?.is_some_and(|status| status.version == Some(2)) {
                self.core.rollback(ROLE)?;
            }
            self.bind_books(runtime, 1)?;
        }
        self.access = ProviderAccess::activate_with_mounts(
            &mut self.core, runtime, &mut self.apps, self.signed_save.as_ref(),
        )?;
        self.books_update_status = Some(if upgraded { "Books updated. Your library is unchanged." }
            else { "Update failed. The previous Books was restored." }.into());
        self.refresh_connections(runtime)
    }

    fn bind_books(&mut self, runtime: &Runtime, version: u64) -> Result<(), String> {
        let target = self.apps[&BOOKS].target;
        let subject = self.core.activate(ROLE, |release| {
            if release.version != version || release.publisher != "cavetto" || release.artifact != PAYLOAD {
                return Err(DENIED.into());
            }
            Ok(())
        })?;
        if !matches_role(&self.core, &subject, version) { return Err(DENIED.into()); }
        let mount = self.core.presentation().mount(&subject, runtime.scene(target)?.clone(), true)?;
        self.apps.insert(BOOKS, Mounted {target, subject, mount});
        Ok(())
    }
}
