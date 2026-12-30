//! Spec: docs/specs/runtime-and-core.md, docs/specs/rune-backend.md.
//! Native installation authority. A separate window and process isolate the
//! confirmation buttons from application JS, RPC and developer hot reload.
mod confirmation;
mod model;
mod registry;
#[cfg(test)]
mod tests;
mod view;

use super::DESKTOP_ID;
use anyhow::{bail, ensure, Context, Result};
use cavetto_capability_gateway::{FileDialog, FileDialogResult, InstallationFile};
use cavetto_dev_host::desktop::{
    managed::{ManagedApp, RetiredLaunch},
    matches_visible_click,
};
use cavetto_install::Lease;
use cavetto_rune_host_renderer::RuneUiBackend;
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{publish_ui_host_state, UiBackendHost, UiEventSink, UiHostState, UiWindowSpec},
    Scene,
};
use confirmation::{Confirmation, ReviewId, ReviewIds};
use model::{Change, Draft, Entry, Pending, Permission};
use parking_lot::{Condvar, Mutex};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
enum Action {
    Library,
    Add,
    Browse,
    ToggleUpdates,
    Registry(registry::Action),
    Select(InstallationFile),
    Verify,
    Approve,
    Details(usize),
    Open(usize),
    Access(Permission),
    Request(Change),
    Confirm(ReviewId),
    CancelReview(ReviewId),
    Cancel,
}

enum Page {
    Library,
    Unavailable,
    Registry(Box<registry::Browser>),
    Review(Box<Draft>),
    Details {
        index: usize,
        pending: Option<Confirmation<Pending>>,
    },
}

const CLOSE_APP: &str = "Close this app to make changes.";

struct Manager {
    root: PathBuf,
    library: Vec<Entry>,
    unavailable: usize,
    page: Page,
    review_ids: ReviewIds,
    dialog: Option<FileDialog>,
    children: BTreeMap<String, ManagedApp>,
    retired: BTreeMap<String, RetiredLaunch>,
    notice: String,
    pending_uninstall_receipt: Option<&'static str>,
    error: bool,
}

impl Manager {
    fn new(root: PathBuf, package: Option<&Path>, key: Option<&Path>) -> Result<Self> {
        let (library, unavailable) = Entry::list(&root)?;
        let page = match package {
            Some(path) => Page::Review(Box::new(Draft::from_paths(path, key)?)),
            None => Page::Library,
        };
        Ok(Self {
            root,
            library,
            unavailable,
            page,
            review_ids: ReviewIds::default(),
            dialog: None,
            children: BTreeMap::new(),
            retired: BTreeMap::new(),
            notice: String::new(),
            pending_uninstall_receipt: None,
            error: false,
        })
    }

    fn reload(&mut self) -> Result<()> {
        // Never render stale action buttons or an empty inventory as a
        // successful refresh after an I/O error or conflicting writer.
        self.page = Page::Unavailable;
        self.library.clear();
        self.unavailable = 0;
        (self.library, self.unavailable) = Entry::list(&self.root)?;
        self.retired.retain(|id, _| {
            self.library.iter().any(|entry| &entry.status.id == id)
        });
        self.page = Page::Library;
        if let Some(receipt) = self.pending_uninstall_receipt.take() {
            self.notice = receipt.into();
        }
        Ok(())
    }

    fn refresh_after_uninstall(&mut self, receipt: &'static str) -> Result<()> {
        // The uninstall already committed. Retry only the inventory read.
        self.pending_uninstall_receipt = Some(receipt);
        #[cfg(test)]
        tests::before_uninstall_inventory_reload(&self.root)?;
        self.reload()
    }

    fn reload_details(&mut self, id: &str) -> Result<()> {
        self.reload()?;
        if let Some(index) = self.library.iter().position(|entry| entry.status.id == id) {
            self.page = Page::Details {
                index,
                pending: None,
            };
        }
        Ok(())
    }

    fn refresh_registry_inventory(&mut self, toggle_updates: bool) -> Result<()> {
        // Keep the catalog and selection only if the local inventory is readable.
        // A separate trial may have rolled back while the registry was open.
        let page = std::mem::replace(&mut self.page, Page::Unavailable);
        let previous = std::mem::take(&mut self.library);
        self.reload()?;
        self.page = page;
        if let Page::Registry(browser) = &mut self.page {
            if toggle_updates {
                browser.toggle_updates(&self.library)?;
            } else if browser.updates_only() && previous != self.library {
                // Only the filtered indices change. The selected catalog row
                // and independent key still refer to the original release.
                browser.set_updates(&self.library, true)?;
            }
        }
        Ok(())
    }

    fn act(&mut self, action: Action) -> Result<()> {
        self.notice.clear();
        self.error = false;
        if self.dialog.is_some() {
            ensure!(
                matches!(action, Action::Cancel),
                "Finish the current file selection."
            );
            self.dialog = None;
            return Ok(());
        }
        match (action, &mut self.page) {
            (Action::Library, _) => self.reload()?,
            (Action::Add, Page::Library) => self.page = Page::Review(Box::default()),
            (Action::Browse, Page::Library) if FileDialog::can_select_for_installation() => {
                self.page = Page::Registry(Box::default());
            }
            (Action::ToggleUpdates, Page::Registry(_)) => self.refresh_registry_inventory(true)?,
            (Action::Registry(action), Page::Registry(browser)) => browser.act(action)?,
            (Action::Select(kind), Page::Registry(browser)) if browser.accepts(kind) => {
                self.dialog =
                    Some(FileDialog::select_for_installation(kind).map_err(anyhow::Error::msg)?);
            }
            (Action::Select(kind), Page::Review(_)) if kind != InstallationFile::RegistryAccess => {
                self.dialog =
                    Some(FileDialog::select_for_installation(kind).map_err(anyhow::Error::msg)?);
            }
            (Action::Verify, Page::Review(draft)) => draft.verify(&self.root)?,
            (Action::Approve, Page::Review(draft)) => {
                ensure!(
                    !draft
                        .review()
                        .is_some_and(|review| self.children.contains_key(&review.app().id)),
                    CLOSE_APP
                );
                self.notice = draft.commit(&self.root)?.into();
                self.reload()?;
            }
            (Action::Details(index), Page::Library) if index < self.library.len() => {
                self.page = Page::Details {
                    index,
                    pending: None,
                };
            }
            (Action::Open(index), Page::Library) => {
                let entry = self
                    .library
                    .get(index)
                    .context("Refresh the list before opening this app.")?;
                let app = entry
                    .info
                    .as_ref()
                    .context("Cannot verify the installed app.")?;
                ensure!(
                    entry.status.enabled && !self.children.contains_key(&app.id),
                    "The app is disabled or already open."
                );
                let child = ManagedApp::open(&self.root, &app.id, &app.digest)?;
                self.children.insert(app.id.clone(), child);
                self.notice = "Opening in a separate window…".into();
            }
            (Action::Access(_) | Action::Request(_), Page::Details { index, pending })
                if pending.is_none() =>
            {
                let entry = self
                    .library
                    .get(*index)
                    .context("Refresh the application list.")?;
                ensure!(!self.children.contains_key(&entry.status.id), CLOSE_APP);
                let reviewed = match action {
                    Action::Access(permission) => entry.review_access(&self.root, permission)?,
                    Action::Request(change) => entry.request(&self.root, change)?,
                    _ => bail!("Invalid permission request."),
                };
                *pending = Some(
                    self.review_ids.issue(reviewed).context("Too many reviews.")?,
                );
            }
            (Action::CancelReview(id), Page::Details { pending, .. }) => {
                let request = Confirmation::take_current(pending, id)
                    .context("This review has expired.")?;
                if matches!(request.change, Change::Access(..)) {
                    self.notice = "Cancelled. No permission changes were made.".into();
                }
            }
            (Action::Confirm(id), Page::Details { index, pending }) => {
                let change = Confirmation::take_current(pending, id)
                    .context("This review has expired. Review the action before confirming.")?;
                let entry = self
                    .library
                    .get(*index)
                    .context("Refresh the list before changing this app.")?;
                ensure!(!self.children.contains_key(&entry.status.id), CLOSE_APP);
                let kind = change.change;
                #[cfg(test)]
                if matches!(kind, Change::Remove(_)) {
                    tests::record_uninstall_attempt();
                }
                let result = entry.apply(&self.root, change);
                if let Ok(&receipt) = result.as_ref() {
                    if matches!(kind, Change::Remove(_)) {
                        return self.refresh_after_uninstall(receipt);
                    }
                    self.reload()?;
                } else {
                    // Any review can outlive its installation, even when data
                    // is kept. Re-read by app ID before offering another action.
                    let id = entry.status.id.clone();
                    self.reload_details(&id)?;
                }
                self.notice = result?.into();
            }
            _ => bail!("This action has expired. Refresh the application list."),
        }
        Ok(())
    }

    fn waiting(&self) -> bool {
        self.dialog.is_some() || matches!(&self.page, Page::Registry(browser) if browser.busy())
    }

    fn poll(&mut self) -> Result<bool> {
        if let Some(dialog) = self.dialog.as_mut() {
            let kind = dialog.installation_kind().context("Invalid selection.")?;
            let result = dialog.poll_for_installation();
            if matches!(result, Ok(None)) {
                return Ok(false);
            }
            self.dialog = None;
            let selected = result.map_err(|error| {
                match &mut self.page {
                    Page::Review(draft) => draft.clear(kind),
                    Page::Registry(browser) => browser.clear(kind),
                    _ => {}
                }
                anyhow::Error::msg(error)
            })?;
            match (selected, &mut self.page) {
                (Some(FileDialogResult::Selected(path)), Page::Review(draft)) => {
                    draft.select(kind, &path)?;
                }
                (Some(FileDialogResult::Selected(path)), Page::Registry(browser)) => {
                    browser.select(kind, &path)?;
                }
                (Some(FileDialogResult::Cancelled), _) => {}
                _ => bail!("The file selector did not return a file."),
            }
            return Ok(true);
        }
        if let Page::Registry(browser) = &mut self.page {
            if browser.busy() {
                match browser.poll(&self.root)? {
                    registry::Update::Pending => return Ok(false),
                    registry::Update::Listed => self.refresh_registry_inventory(false)?,
                    registry::Update::Review(draft) => self.page = Page::Review(draft),
                }
                return Ok(true);
            }
        }
        let count = self.children.len();
        let mut failed = false;
        let mut selected = match self.page {
            Page::Details {
                index,
                pending: None,
            } => self.library.get(index).map(|entry| entry.status.id.clone()),
            _ => None,
        };
        let mut closed = None;
        let retired = &mut self.retired;
        self.children.retain(|id, child| match child.poll_exit() {
            Ok(None) => true,
            result => {
                match result {
                    Ok(Some(exit)) => {
                        failed |= !exit.status.success();
                        if let Some(proof) = exit.retired {
                            retired.insert(id.clone(), proof);
                        }
                    }
                    _ => failed = true,
                }
                if selected.as_ref() == Some(id) {
                    closed = selected.take();
                }
                false
            }
        });
        if self.children.len() == count {
            return Ok(false);
        }
        // Never replace the selected record behind a confirmation.
        let library = matches!(self.page, Page::Library);
        if let Some(id) = closed {
            self.reload_details(&id)?;
        } else if library {
            self.reload()?;
        } else if matches!(self.page, Page::Registry(_)) {
            self.refresh_registry_inventory(false)?;
        }
        if failed {
            // Exit status alone cannot distinguish an existing window from a crash.
            bail!("App failed to start or closed unexpectedly. If already open, close its window and try again.");
        }
        if library {
            self.error = false;
            self.notice = "App closed.".into();
        }
        Ok(true)
    }

    fn fault(&mut self, error: &anyhow::Error) {
        self.error = true;
        // Never put untrusted strings or full local paths in window titles.
        self.notice = format!("{error}")
            .chars()
            .filter(|c| !c.is_control())
            .take(230)
            .collect();
    }
}

type Shared = Arc<(Mutex<UiHostState>, Condvar)>;
struct Gesture {
    received: Instant,
    generation: u64,
    scene: Scene,
    events: Vec<HostEvent>,
}
struct Sink(mpsc::SyncSender<Gesture>);

impl UiEventSink for Sink {
    fn dispatch_native_events(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        if events
            .first()
            .is_some_and(|event| event.event_type == "click")
        {
            self.0
                .try_send(Gesture {
                    received: Instant::now(),
                    generation,
                    scene: origin.clone(),
                    events,
                })
                .map_err(|_| "The application manager is busy or closed.")?;
        }
        Ok(())
    }

    fn dispatch_events(
        &self,
        _: u64,
        _: Vec<HostEvent>,
        _: Option<mpsc::Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        Err("Only trusted window input can control the application manager.".into())
    }
}

// A fast second click at the position of Verify or Uninstall can land on
// a new screen. Ignore that continuation, including queued input delivered
// after a long verification. A distinct pointer gesture remains immediate.
fn repeated_activation(
    last: Option<(Instant, Option<[f32; 2]>)>,
    now: Instant,
    point: Option<[f32; 2]>,
) -> bool {
    last.is_some_and(|(then, prior)| {
        now.saturating_duration_since(then) < Duration::from_millis(500)
            && match (point, prior) {
                (Some([x, y]), Some([a, b])) => (x - a).hypot(y - b) <= 8.,
                (None, None) => true,
                _ => false,
            }
    })
}

fn suppress_repeat(
    last: &mut Option<(Instant, Option<[f32; 2]>)>,
    action: Action,
    received: Instant,
    point: Option<[f32; 2]>,
) -> bool {
    let previous = last.replace((received, point));
    if !repeated_activation(previous, received, point) {
        return false;
    }
    match action {
        Action::Approve
        | Action::Confirm(_)
        | Action::Registry(registry::Action::Connect | registry::Action::Download) => true,
        // The same point can cancel a review or reopen it on the settings
        // page. Keyboard and accessibility actions have no pointer position.
        Action::CancelReview(_)
        | Action::Cancel
        | Action::Open(_)
        | Action::Request(_)
        | Action::Access(_) => point.is_some(),
        _ => false,
    }
}

fn serve(
    mut manager: Manager,
    shared: Shared,
    rx: mpsc::Receiver<Gesture>,
    wake: async_channel::Sender<()>,
) -> Result<()> {
    let mut generation = 0u64;
    let mut last = None;
    loop {
        let (scene, actions) = view::render(&manager).map_err(anyhow::Error::msg)?;
        generation = generation.checked_add(1).context("Too many updates.")?;
        publish_ui_host_state(&shared, &scene, generation, |_| {});
        let _ = wake.try_send(());
        loop {
            let message = if manager.waiting() || !manager.children.is_empty() {
                let wait = if manager.waiting() { 50 } else { 500 };
                match rx.recv_timeout(Duration::from_millis(wait)) {
                    Ok(input) => Some(input),
                    Err(mpsc::RecvTimeoutError::Timeout) => match manager.poll() {
                        Ok(false) => continue,
                        Ok(true) => break,
                        Err(error) => {
                            manager.fault(&error);
                            break;
                        }
                    },
                    Err(mpsc::RecvTimeoutError::Disconnected) => None,
                }
            } else {
                rx.recv().ok()
            };
            let Some(input) = message else { return Ok(()) };
            if input.generation != generation
                || !input.scene.same_snapshot(&scene)
                || !matches_visible_click(&shared.0.lock(), &scene, generation, &input.events)
            {
                continue;
            }
            let Some(action) = actions.get(&input.events[0].target_node_id) else {
                continue;
            };
            if suppress_repeat(&mut last, *action, input.received, input.events[0].point) {
                continue;
            }
            if let Err(error) = manager.act(*action) {
                manager.fault(&error);
            }
            break;
        }
    }
}

pub(super) fn show(root: PathBuf, package: Option<&Path>, key: Option<&Path>) -> Result<()> {
    super::ensure_profile(&root)?;
    let _lease = Lease::acquire(&root.join("app-manager.lock"))
        .context("Close the other application manager for this profile.")?;
    let manager = Manager::new(root, package, key)?;
    // Capture the inherited display before libwayland consumes WAYLAND_SOCKET.
    // FileDialog checks the current portal configuration again at use.
    #[cfg(target_os = "linux")]
    let _ = FileDialog::system_support();
    let host = UiHostState {
        started_at: Some(Instant::now()),
        ..Default::default()
    };
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let (wake, channel) = async_channel::bounded(1);
    let (sink, input) = mpsc::sync_channel(8);
    let worker = std::thread::Builder::new()
        .name("app-manager".into())
        .spawn({
            let shared = shared.clone();
            move || serve(manager, shared, input, wake)
        })?;
    let backend = RuneUiBackend::for_application(DESKTOP_ID).with_review_fonts();
    let result = backend.run_window(
        UiWindowSpec {
            title: "Manage apps — Cavetto".into(),
            width_px: 820.,
            height_px: 680.,
            status_bar_dark: true,
        },
        shared.clone(),
        Arc::new(Sink(sink)),
        channel,
    );
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("Application manager stopped unexpectedly."))??;
    result.map_err(|error| super::window_error(error, shared.0.lock().frame_seq))
}
