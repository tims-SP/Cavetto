//! Spec: docs/specs/capability-and-platform.md (CTR-PLATFORM-NATIVE-API)
//! Host-only one-shot dialogs. No path from an application enters the chooser.
//! An OS response is scoped to one gateway and must pass admission again.
use crate::AppGateway;
use cavetto_platform_core::{AvailabilityState, DeploymentReadiness, SupportState};
use std::{
    fs::{File, Metadata},
    io,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    thread::JoinHandle,
};
use tokio::sync::oneshot;

pub(crate) const CONFIRMATION_DESCRIPTION: &str =
    "Accept a trusted host selection. Check file_dialog for interactive support.";

#[derive(Clone, Copy, Debug, Default)]
pub struct FileDialogSupport {
    pub select_file: bool,
    pub open_folder: bool,
}

/// Interactive route on this host, independent of a caller's declarations
/// and grants. A configured route can still be rejected by the OS at use.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FileDialogReport {
    pub support: SupportState,
    pub select_file: AvailabilityState,
    pub open_folder: AvailabilityState,
    pub deployment: DeploymentReadiness,
}

impl FileDialogReport {
    pub(crate) fn unavailable(target: &str) -> Self {
        let reason = match target {
            "web" => "The preview bridge has no native dialog. The browser page negotiates selection separately.",
            "linux" => "The Linux file dialog adapter is absent from this build.",
            "windows" => "No Windows system file dialog is connected.",
            "macos" => "No macOS system file dialog is connected.",
            "android" => "No Android document picker is connected.",
            "ios" => "No iOS document picker is connected.",
            _ => "No system file dialog is connected.",
        };
        let unavailable = AvailabilityState::Unavailable {
            reason: reason.into(),
        };
        Self {
            support: SupportState::Unsupported {
                reason: reason.into(),
            },
            select_file: unavailable.clone(),
            open_folder: unavailable,
            deployment: DeploymentReadiness::Unknown,
        }
    }

    pub(crate) fn linux() -> Self {
        if !cfg!(all(target_os = "linux", feature = "linux-file-portal")) {
            return Self::unavailable("linux");
        }
        Self::desktop("linux", "linux-file-portal")
    }

    pub(crate) fn desktop(target: &str, implementation: &str) -> Self {
        if target != std::env::consts::OS {
            return Self::unavailable(target);
        }
        let route = FileDialog::system_support();
        let availability = |configured| {
            if configured {
                AvailabilityState::Available
            } else {
                AvailabilityState::TemporarilyUnavailable {
                    reason: "No graphical session or desktop handler is configured.".into(),
                }
            }
        };
        Self {
            support: SupportState::Supported {
                provider_id: format!("{target}.storage.file_picker"),
                implementation: implementation.into(),
            },
            select_file: availability(route.select_file),
            open_folder: availability(route.open_folder),
            // This read-only probe neither starts a portal nor prompts the user.
            deployment: DeploymentReadiness::Unknown,
        }
    }
}

#[derive(Debug)]
pub enum FileDialogResult<P = PathBuf> {
    Selected(P),
    Opened,
    Cancelled,
}

/// Files requested by the trusted installer. Never accepted from application JS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallationFile {
    Package,
    PublisherKey,
    RegistryAccess,
}

enum DialogOwner {
    Application(Arc<()>),
    Document(Arc<()>, String),
    Installer(InstallationFile),
}

/// Drop to cancel. Never forward this object or a selected OS path to JS.
pub struct FileDialog {
    owner: DialogOwner,
    selected: bool,
    response: mpsc::Receiver<Result<FileDialogResult, String>>,
    cancel: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

/// The path and original picker authorization for one background file read.
pub struct SelectedFileRead {
    gateway: Arc<AppGateway>,
    generation: String,
    lease: Arc<()>,
    path: PathBuf,
    state: FileReadState,
}

enum FileReadState {
    Pending,
    Open(File),
    Spent,
}

impl SelectedFileRead {
    /// The exact OS selection, for the trusted host's path and type policy.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Recheck the original selection before exposing or validating its bytes.
    pub fn is_active(&self) -> bool {
        self.authorized_io(|| Ok(())).is_ok()
    }

    /// Open the OS selection once with the original authorization.
    ///
    /// # Errors
    /// Returns permission denied for a retired selection or repeated open, and
    /// a file error if the platform cannot open the selected regular file.
    pub fn open(&mut self) -> io::Result<()> {
        self.open_with(|path| FileDialog::open_selected(path).map_err(io::Error::other))
    }

    /// Get the metadata of the opened file under its original authorization.
    ///
    /// # Errors
    /// Returns permission denied if the selection is retired or unopened.
    pub fn metadata(&self) -> io::Result<Metadata> {
        self.authorized_io(|| self.open_file()?.metadata())
    }

    fn open_with(&mut self, open: impl FnOnce(&Path) -> io::Result<File>) -> io::Result<()> {
        if !matches!(self.state, FileReadState::Pending) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.state = FileReadState::Spent;
        let file = self.authorized_io(|| open(&self.path))?;
        self.state = FileReadState::Open(file);
        Ok(())
    }

    fn open_file(&self) -> io::Result<&File> {
        match &self.state {
            FileReadState::Open(file) => Ok(file),
            _ => Err(io::ErrorKind::PermissionDenied.into()),
        }
    }

    fn authorized_io<T>(&self, action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        self.gateway
            .under_dialog_lease(&self.generation, &self.lease, || Ok(action()))
            .map_err(|_| io::ErrorKind::PermissionDenied)?
    }
}

impl io::Read for &SelectedFileRead {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.authorized_io(|| io::Read::read(&mut self.open_file()?, buffer))
    }
}

/// One outstanding browser chooser. No OS path or bytes cross this boundary.
/// Only the trusted page coordinator can request consent, and the host must
/// consume this handle after validation and before releasing any text.
pub struct WebSelection(Arc<()>);

impl Drop for FileDialog {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl FileDialog {
    /// Read the host's configured native routes without prompting or granting
    /// access. Applications must still use their gateway for each request.
    #[must_use]
    pub fn system_support() -> FileDialogSupport {
        platform::support()
    }

    /// Open a local path supplied by a trusted native file dialog. Callers
    /// still enforce their own allowed roots, file types and byte limits.
    ///
    /// # Errors
    /// Rejects non-regular files, aliases and unsupported host platforms.
    pub fn open_selected(path: &Path) -> Result<std::fs::File, String> {
        platform::open_selected(path)
    }

    /// Whether the host OS can be asked to choose a local installation file.
    #[must_use]
    pub fn can_select_for_installation() -> bool {
        platform::support().select_file
    }

    /// Prompt from the trusted installation UI, outside any app session.
    ///
    /// # Errors
    /// The OS has no native chooser or the worker could not start.
    pub fn select_for_installation(kind: InstallationFile) -> Result<Self, String> {
        if !Self::can_select_for_installation() {
            return Err("installation file chooser unavailable".into());
        }
        platform::start(DialogOwner::Installer(kind), None)
    }

    /// Resolve the trusted prompt's purpose without using any application data.
    #[must_use]
    pub fn installation_kind(&self) -> Option<InstallationFile> {
        match self.owner {
            DialogOwner::Installer(kind) => Some(kind),
            DialogOwner::Application(_) | DialogOwner::Document(..) => None,
        }
    }

    /// Poll a trusted installation prompt exactly once per response.
    /// The installer must validate the selected file before opening it.
    ///
    /// # Errors
    /// Rejects application dialogs, disconnected workers and platform errors.
    pub fn poll_for_installation(&mut self) -> Result<Option<FileDialogResult>, String> {
        if self.installation_kind().is_none() {
            return Err("not an installation dialog".into());
        }
        self.try_response()
    }

    fn app_lease(&self) -> Result<&Arc<()>, String> {
        match &self.owner {
            DialogOwner::Application(lease) => Ok(lease),
            DialogOwner::Document(lease, app) if !app.is_empty() => Ok(lease),
            DialogOwner::Document(..) => Err("missing document recipient".into()),
            DialogOwner::Installer(_) => Err("foreign file dialog".into()),
        }
    }

    fn try_response(&mut self) -> Result<Option<FileDialogResult>, String> {
        match self.response.try_recv() {
            Ok(result) => result.map(Some),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err("file dialog unavailable".into()),
        }
    }
}

impl AppGateway {
    /// Admit one local browser selection without asking the desktop portal.
    /// The browser is responsible for trusted activation and prompting.
    ///
    /// # Errors
    /// Rejects retired generations, revoked permissions and OS denials.
    pub fn begin_web_selection(&self, generation: &str) -> Result<WebSelection, String> {
        self.file_dialog_lease(generation).map(WebSelection)
    }

    /// Consume this selection once after the browser returns a document.
    ///
    /// # Errors
    /// A late response cannot survive revocation, even after a new grant.
    pub fn confirm_web_selection(
        &self,
        generation: &str,
        selection: WebSelection,
    ) -> Result<(), String> {
        self.under_dialog_lease(generation, &selection.0, || Ok(()))
    }

    /// Query available, authorized platform entry points without prompting.
    ///
    /// # Errors
    /// Rejects stale generations and denied, revoked or unavailable pickers.
    pub fn file_dialog_support(&self, generation: &str) -> Result<FileDialogSupport, String> {
        self.file_dialog_lease(generation)?;
        Ok(FileDialog::system_support())
    }

    /// Prompt for one regular file. Only the OS can provide a selection.
    ///
    /// # Errors
    /// Returns an error if admission, the platform or startup is unavailable.
    pub fn select_file(&self, generation: &str) -> Result<FileDialog, String> {
        let lease = self.file_dialog_lease(generation)?;
        if !platform::support().select_file {
            return Err("file chooser unavailable".into());
        }
        platform::start(DialogOwner::Application(lease), None)
    }

    /// Choose one document for the named application. The trusted host binds
    /// the ID to the verified subject. User-supplied titles are never accepted.
    ///
    /// # Errors
    /// Rejects invalid IDs, retired generations and unavailable pickers.
    pub fn select_document(&self, generation: &str, app: &str) -> Result<FileDialog, String> {
        let lease = self.file_dialog_lease(generation)?;
        if app.len() > 128
            || !app
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !app
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return Err("invalid file recipient".into());
        }
        if !platform::support().select_file {
            return Err("file chooser unavailable".into());
        }
        platform::start(DialogOwner::Document(lease, app.into()), None)
    }

    /// Reveal a directory chosen by the trusted Host. The caller must confine
    /// this path to its own authenticated user library before calling.
    ///
    /// # Errors
    /// Rejects missing, redirected or relative directories and invalid callers.
    pub fn open_folder(&self, generation: &str, dir: &Path) -> Result<FileDialog, String> {
        let lease = self.file_dialog_lease(generation)?;
        if !platform::support().open_folder {
            return Err("folder opener unavailable".into());
        }
        if !dir.is_absolute() || !dir.is_dir() || !dir.canonicalize().is_ok_and(|p| p == dir) {
            return Err("invalid library directory".into());
        }
        platform::start(DialogOwner::Application(lease), Some(dir.to_owned()))
    }

    /// Receive a single result on the host thread. A stale, revoked or foreign
    /// request does not yield a path, even after the user selected the file.
    ///
    /// # Errors
    /// Rejects a denied selection or an unavailable worker.
    pub fn poll_file_dialog(
        &self,
        generation: &str,
        dialog: &mut FileDialog,
    ) -> Result<Option<FileDialogResult>, String> {
        self.check_file_selection(generation, dialog)?;
        let response = dialog.try_response()?;
        if let Some(FileDialogResult::Selected(path)) = &response {
            self.picked_file(generation, path)?;
            self.check_file_selection(generation, dialog)?;
            dialog.selected = true;
        }
        Ok(response)
    }

    /// Poll a result for background reading, retaining the dialog's original
    /// authorization with the OS-selected path.
    ///
    /// # Errors
    /// Rejects a denied selection or an unavailable worker.
    pub fn poll_file_dialog_for_read(
        self: &Arc<Self>,
        generation: &str,
        dialog: &mut FileDialog,
    ) -> Result<Option<FileDialogResult<SelectedFileRead>>, String> {
        Ok(match self.poll_file_dialog(generation, dialog)? {
            Some(FileDialogResult::Selected(path)) => {
                Some(FileDialogResult::Selected(SelectedFileRead {
                    gateway: self.clone(),
                    generation: generation.to_owned(),
                    lease: dialog.app_lease()?.clone(),
                    path,
                    state: FileReadState::Pending,
                }))
            }
            Some(FileDialogResult::Opened) => Some(FileDialogResult::Opened),
            Some(FileDialogResult::Cancelled) => Some(FileDialogResult::Cancelled),
            None => None,
        })
    }

    /// Check a trusted chooser's ordered batch of already opened selections.
    /// The caller supplies all three limits before starting its chooser. Zero
    /// is a literal limit. Validate sizes again during bounded reads and use
    /// the original authorization for final delivery.
    ///
    /// # Errors
    /// Drops the whole batch on an invalid result, exceeded limit, stale or
    /// foreign authorization, or unreadable item. Cancellation stays distinct.
    pub fn validate_selected_file_batch(
        &self,
        generation: &str,
        result: FileDialogResult<Vec<SelectedFileRead>>,
        max_items: usize,
        max_item_bytes: u64,
        max_total_bytes: u64,
    ) -> io::Result<FileDialogResult<Vec<SelectedFileRead>>> {
        let files = match result {
            FileDialogResult::Selected(files) => files,
            FileDialogResult::Cancelled => return Ok(FileDialogResult::Cancelled),
            FileDialogResult::Opened => return Err(io::ErrorKind::InvalidInput.into()),
        };
        let first = files.first().ok_or(io::ErrorKind::InvalidInput)?;
        if files.len() > max_items {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "too many selected files",
            ));
        }
        if !std::ptr::eq(self, first.gateway.as_ref()) || first.generation != generation {
            return Err(io::ErrorKind::PermissionDenied.into());
        }

        // Inspect the existing descriptors under their original shared lease.
        first.authorized_io(|| {
            let mut remaining = max_total_bytes;
            for selection in &files {
                if !Arc::ptr_eq(&first.gateway, &selection.gateway)
                    || selection.generation != generation
                    || !Arc::ptr_eq(&first.lease, &selection.lease)
                {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                let metadata = selection.open_file()?.metadata()?;
                if !metadata.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "selection is not a regular file",
                    ));
                }
                let size = metadata.len();
                if size > max_item_bytes {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "selected file exceeds its limit",
                    ));
                }
                remaining = remaining.checked_sub(size).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "selected files exceed the total limit")
                })?;
            }
            Ok(())
        })?;
        Ok(FileDialogResult::Selected(files))
    }

    /// Check a pending dialog without granting access or issuing a prompt.
    ///
    /// # Errors
    /// No result can be reused after revocation, even if access was re-granted.
    pub fn check_file_selection(
        &self,
        generation: &str,
        dialog: &FileDialog,
    ) -> Result<(), String> {
        self.under_dialog_lease(generation, dialog.app_lease()?, || Ok(()))
    }

    /// Consume one selection under the original authorization. Invoke only
    /// the final atomic publication here. Do not re-enter this gateway.
    ///
    /// # Errors
    /// Rejects retired, foreign or unconfirmed requests and publication errors.
    pub fn commit_file_selection<T>(
        &self,
        generation: &str,
        dialog: &mut FileDialog,
        publish: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        if !std::mem::take(&mut dialog.selected) {
            return Err("no pending file selection".into());
        }
        self.under_dialog_lease(generation, dialog.app_lease()?, publish)
    }
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "android",
    all(target_os = "linux", feature = "linux-file-portal")
)))]
mod platform {
    use super::*;

    pub(super) fn support() -> FileDialogSupport {
        FileDialogSupport::default()
    }

    pub(super) fn open_selected(_: &Path) -> Result<std::fs::File, String> {
        Err("native file dialogs unsupported".into())
    }

    pub(super) fn start(_: DialogOwner, _: Option<PathBuf>) -> Result<FileDialog, String> {
        Err("native file dialogs unsupported".into())
    }
}

#[cfg(all(target_os = "linux", feature = "linux-file-portal"))]
#[path = "file_dialog_linux.rs"]
mod platform;

#[cfg(all(target_os = "linux", feature = "linux-file-portal"))]
pub(crate) use platform::preconnected_wayland;

#[cfg(any(target_os = "windows", target_os = "macos"))]
#[path = "file_dialog_desktop.rs"]
mod desktop;

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod platform {
    use super::*;

    pub(super) fn support() -> FileDialogSupport {
        FileDialogSupport {
            select_file: desktop::configured(false),
            open_folder: desktop::configured(true),
        }
    }

    pub(super) fn open_selected(path: &Path) -> Result<std::fs::File, String> {
        desktop::open_selected(path).map_err(|_| "choose a regular local file without links".into())
    }

    pub(super) fn start(owner: DialogOwner, dir: Option<PathBuf>) -> Result<FileDialog, String> {
        let title = match &owner {
            DialogOwner::Document(_, app) => format!("Open one document for {app}"),
            DialogOwner::Application(_) => "Import a file into Cavetto Home".to_owned(),
            DialogOwner::Installer(InstallationFile::Package) => {
                "Select a Cavetto application package".to_owned()
            }
            DialogOwner::Installer(InstallationFile::PublisherKey) => {
                "Select the publisher’s public key".to_owned()
            }
            DialogOwner::Installer(InstallationFile::RegistryAccess) => {
                "Select access to a local Cavetto registry".to_owned()
            }
        };
        let (send, response) = mpsc::sync_channel(1);
        let (cancel, mut cancelled) = oneshot::channel();
        let worker = std::thread::Builder::new()
            .name("cavetto-file-dialog".into())
            .spawn(move || {
                let result = desktop::run(&title, dir.as_deref(), || {
                    !matches!(
                        cancelled.try_recv(),
                        Err(oneshot::error::TryRecvError::Empty)
                    )
                });
                let response = match result {
                    Ok(None) => Ok(FileDialogResult::Cancelled),
                    Ok(Some(_)) if dir.is_some() => Ok(FileDialogResult::Opened),
                    Ok(Some(path)) => Ok(FileDialogResult::Selected(path)),
                    Err(_) => Err("desktop operation failed".into()),
                };
                // The owner may already have retired the request.
                drop(send.send(response));
            })
            .map_err(|_| "could not start file dialog")?;
        Ok(FileDialog {
            owner,
            selected: false,
            response,
            cancel: Some(cancel),
            worker: Some(worker),
        })
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::GrantScope;

    fn dialog(owner: DialogOwner) -> FileDialog {
        let (send, response) = mpsc::channel();
        send.send(Ok(FileDialogResult::Selected(
            Path::new("/tmp/selected.txt").into(),
        )))
        .unwrap();
        FileDialog {
            owner,
            selected: false,
            response,
            cancel: None,
            worker: None,
        }
    }

    fn prompt(gateway: &AppGateway) -> FileDialog {
        dialog(DialogOwner::Application(
            gateway.file_dialog_lease("g").unwrap(),
        ))
    }

    #[test]
    fn browser_choices_are_bound_to_the_grant_and_generation_that_requested_them() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppGateway::session(dir.path().join("app"), "g").unwrap();
        let other = AppGateway::session(dir.path().join("other"), "g").unwrap();
        let begin = || app.begin_web_selection("g").unwrap();
        assert!(app.begin_web_selection("retired").is_err());
        assert!(app.confirm_web_selection("g", begin()).is_ok());
        assert!(other.confirm_web_selection("g", begin()).is_err());
        assert!(app.confirm_web_selection("old", begin()).is_err());
        let pending = begin();
        app.revoke("g", "file.picker").unwrap();
        assert!(app.begin_web_selection("g").is_err());
        app.grant("g", "file.picker", GrantScope::Session).unwrap();
        assert!(app.confirm_web_selection("g", pending).is_err());
        let late = begin();
        app.set_os_denied("g", "file.picker", true).unwrap();
        assert!(app.confirm_web_selection("g", late).is_err());
        assert!(app.begin_web_selection("g").is_err());
    }

    #[test]
    fn trusted_prompts_and_app_selections_are_not_interchangeable() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppGateway::session(dir.path().join("app"), "g").unwrap();
        let other = AppGateway::session(dir.path().join("other"), "g").unwrap();
        let mut installer = dialog(DialogOwner::Installer(InstallationFile::PublisherKey));
        assert!(app.poll_file_dialog("g", &mut installer).is_err());
        assert_eq!(
            installer.installation_kind(),
            Some(InstallationFile::PublisherKey)
        );
        assert!(matches!(
            installer.poll_for_installation(),
            Ok(Some(FileDialogResult::Selected(_)))
        ));
        let mut selection = prompt(&app);
        assert!(selection.poll_for_installation().is_err());
        assert!(other.poll_file_dialog("g", &mut selection).is_err());
        assert!(app.poll_file_dialog("old", &mut selection).is_err());
        assert!(app
            .commit_file_selection::<()>("g", &mut selection, || panic!("no result"))
            .is_err());
        assert!(matches!(
            app.poll_file_dialog("g", &mut selection),
            Ok(Some(FileDialogResult::Selected(_)))
        ));
        app.commit_file_selection::<()>("g", &mut selection, || Ok(()))
            .unwrap();
        assert!(app
            .commit_file_selection::<()>("g", &mut selection, || panic!("replay"))
            .is_err());
    }

    #[test]
    fn document_prompts_only_accept_a_verified_id_and_cannot_grant_installs() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppGateway::session(dir.path().to_path_buf(), "g").unwrap();
        for id in [
            "",
            "-file",
            "Reader\nAllow",
            "org.example/reader",
            &"a".repeat(129),
        ] {
            assert_eq!(
                app.select_document("g", id).err().as_deref(),
                Some("invalid file recipient")
            );
        }
        let mut request = dialog(DialogOwner::Document(
            app.file_dialog_lease("g").unwrap(),
            "org.example.reader".into(),
        ));
        assert!(request.poll_for_installation().is_err());
        assert!(app.poll_file_dialog("other", &mut request).is_err());
        assert!(matches!(
            app.poll_file_dialog("g", &mut request),
            Ok(Some(FileDialogResult::Selected(_)))
        ));
        app.revoke("g", "file.picker").unwrap();
        assert!(app
            .commit_file_selection::<()>("g", &mut request, || panic!("revoked"))
            .is_err());
    }

    #[test]
    fn background_read_requires_the_original_picker_authorization() {
        use std::io::Read;

        let dir = tempfile::tempdir().unwrap();
        let app = Arc::new(AppGateway::session(dir.path().join("app"), "g").unwrap());
        let path = dir.path().join("selected.opml");
        std::fs::write(&path, b"<opml/>").unwrap();
        let choose = || {
            let mut request = prompt(&app);
            let (send, response) = mpsc::channel();
            send.send(Ok(FileDialogResult::Selected(path.clone())))
                .unwrap();
            request.response = response;
            let Some(FileDialogResult::Selected(selection)) =
                app.poll_file_dialog_for_read("g", &mut request).unwrap()
            else {
                panic!("expected the selected file");
            };
            (request, selection)
        };

        let (_request, mut old) = choose();
        let (_reading_request, mut reading) = choose();
        reading.open_with(|path| File::open(path)).unwrap();
        let mut byte = [0];
        (&reading).read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"<");

        app.revoke("g", "file.picker").unwrap();
        app.restore_file_requests("g").unwrap();

        assert!(!old.is_active());
        assert_eq!(
            (&reading).read_exact(&mut byte).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(byte, *b"<");
        assert_eq!(
            old.open_with(|_| panic!("stale selection reached the opener"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );

        let (mut fresh_dialog, mut fresh) = choose();
        #[cfg(all(target_os = "linux", feature = "linux-file-portal"))]
        fresh.open().unwrap();
        #[cfg(not(all(target_os = "linux", feature = "linux-file-portal")))]
        fresh.open_with(|path| File::open(path)).unwrap();
        let mut contents = Vec::new();
        (&fresh).read_to_end(&mut contents).unwrap();
        assert_eq!(contents, b"<opml/>");
        assert!(fresh.is_active());
        assert!(fresh
            .open_with(|_| panic!("selection opened twice"))
            .is_err());
        app.commit_file_selection("g", &mut fresh_dialog, || Ok(()))
            .unwrap();

        let mut cancelled = prompt(&app);
        let (send, response) = mpsc::channel();
        send.send(Ok(FileDialogResult::Cancelled)).unwrap();
        cancelled.response = response;
        assert!(matches!(
            app.poll_file_dialog_for_read("g", &mut cancelled).unwrap(),
            Some(FileDialogResult::Cancelled)
        ));
    }

    fn batch_read(app: &Arc<AppGateway>, path: &Path, opened: bool) -> SelectedFileRead {
        let mut request = prompt(app);
        let (send, response) = mpsc::channel();
        send.send(Ok(FileDialogResult::Selected(path.to_path_buf())))
            .unwrap();
        request.response = response;
        let Some(FileDialogResult::Selected(mut selection)) =
            app.poll_file_dialog_for_read("g", &mut request).unwrap()
        else {
            panic!("expected a selected file");
        };
        if opened {
            selection.open_with(|path| File::open(path)).unwrap();
        }
        selection
    }

    #[test]
    fn batch_preserves_order_and_keeps_cancellation_distinct() {
        let root = tempfile::tempdir().unwrap();
        let app = Arc::new(AppGateway::session(root.path().join("app"), "g").unwrap());
        let first = root.path().join("z.txt");
        let second = root.path().join("a.txt");
        std::fs::write(&first, b"abc").unwrap();
        std::fs::write(&second, b"xy").unwrap();
        let selected = FileDialogResult::Selected(vec![
            batch_read(&app, &first, true),
            batch_read(&app, &second, true),
        ]);
        let FileDialogResult::Selected(files) = app
            .validate_selected_file_batch("g", selected, 2, 3, 5)
            .unwrap()
        else {
            panic!("expected a validated batch");
        };
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path(), first);
        assert_eq!(files[1].path(), second);
        assert!(matches!(
            app.validate_selected_file_batch("g", FileDialogResult::Cancelled, 0, 0, 0),
            Ok(FileDialogResult::Cancelled)
        ));
        for invalid in [FileDialogResult::Opened, FileDialogResult::Selected(vec![])] {
            let error = app.validate_selected_file_batch("g", invalid, 2, 3, 5).err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn batch_enforces_each_explicit_limit_without_returning_a_prefix() {
        let root = tempfile::tempdir().unwrap();
        let app = Arc::new(AppGateway::session(root.path().join("app"), "g").unwrap());
        let first = root.path().join("first.txt");
        let second = root.path().join("second.txt");
        std::fs::write(&first, b"xy").unwrap();
        std::fs::write(&second, b"abc").unwrap();
        for (count, item, total, expected) in [
            (0, 3, 5, "too many selected files"),
            (1, 3, 5, "too many selected files"),
            (2, 2, 5, "selected file exceeds its limit"),
            (2, 3, 4, "selected files exceed the total limit"),
            (2, 3, 0, "selected files exceed the total limit"),
        ] {
            let selected = FileDialogResult::Selected(vec![
                batch_read(&app, &first, true),
                batch_read(&app, &second, true),
            ]);
            let error = app
                .validate_selected_file_batch("g", selected, count, item, total)
                .err()
                .unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn batch_rejects_foreign_unopened_and_retired_items() {
        let root = tempfile::tempdir().unwrap();
        let app = Arc::new(AppGateway::session(root.path().join("app"), "g").unwrap());
        let other = Arc::new(AppGateway::session(root.path().join("other"), "g").unwrap());
        let path = root.path().join("selected.txt");
        std::fs::write(&path, b"file").unwrap();
        let check_rejected = |generation, files| {
            let error = app
                .validate_selected_file_batch(generation, FileDialogResult::Selected(files), 2, 4, 8)
                .err()
                .unwrap();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        };
        check_rejected("other-generation", vec![batch_read(&app, &path, true)]);
        check_rejected("g", vec![batch_read(&other, &path, true)]);
        check_rejected("g", vec![batch_read(&app, &path, true), batch_read(&other, &path, true)]);
        check_rejected("g", vec![batch_read(&app, &path, true), batch_read(&app, &path, false)]);

        let old = batch_read(&app, &path, true);
        app.revoke("g", "file.picker").unwrap();
        app.restore_file_requests("g").unwrap();
        check_rejected("g", vec![batch_read(&app, &path, true), old]);
    }

    #[test]
    fn neither_polled_nor_pending_results_survive_revocation_and_regrant() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppGateway::session(dir.path().to_path_buf(), "g").unwrap();
        let mut pending = prompt(&app);
        let mut polled = prompt(&app);
        app.poll_file_dialog("g", &mut polled).unwrap();
        app.revoke("g", "file.picker").unwrap();
        assert!(app.file_dialog_support("g").is_err());
        app.grant("g", "file.picker", GrantScope::Session).unwrap();
        assert!(app.poll_file_dialog("g", &mut pending).is_err());
        assert!(app
            .commit_file_selection::<()>("g", &mut polled, || panic!("revoked"))
            .is_err());
        let mut next = prompt(&app);
        app.set_os_denied("g", "file.picker", true).unwrap();
        assert!(app.poll_file_dialog("g", &mut next).is_err());
        app.shutdown();
        assert!(app.file_dialog_support("g").is_err());
    }
}

#[cfg(any(target_os = "android", test))]
#[path = "file_dialog_android.rs"]
pub mod android;
#[cfg(target_os = "android")]
use android as platform;
