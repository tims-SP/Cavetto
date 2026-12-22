//! Spec: docs/specs/runtime-and-core.md (CON-THREE-SPACE-STORAGE)
//! A host gesture requests the OS picker. No application-supplied path,
//! ambient directory access or standing grant is part of this operation.
use crate::{
    execution::SourceGeneration,
    storage::{prepare_home_file, HomeEntry, PreparedHomeFile, StorageSpaces, MAX_HOME_FILE_BYTES},
    Core, Subject,
};
use cavetto_capability_gateway::{AppGateway, FileDialog, FileDialogResult, FileDialogSupport};
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    thread,
};

/// The trusted host chooses a filter from existing provider support.
/// Its only input is a lowercase extension, never the native path.
pub type ImportLimit = fn(&str) -> Option<u64>;

/// A host-supplied, pure format check. It must never forward, persist, or
/// log private bytes. A successful check is not permission to publish them.
pub type DocumentCheck = fn(&[u8]) -> Result<(), LibraryError>;

/// Upper bound for an RSS or Atom source, before any decoding.
pub const FEED_BYTES: usize = 2 * 1024 * 1024;

/// Shared RSS and Atom policy selected by the host. An application cannot
/// supply file extensions or increase the byte budget.
#[must_use]
pub fn feed_limit(extension: &str) -> Option<u64> {
    matches!(extension, "rss" | "atom" | "xml").then_some(FEED_BYTES as u64)
}

/// A local subscription preview has its own picker filter and the feed byte cap.
#[must_use]
pub fn opml_limit(extension: &str) -> Option<u64> {
    (extension == "opml").then_some(FEED_BYTES as u64)
}

#[derive(Clone, Copy)]
pub enum LibraryAction {
    Import(ImportLimit),
    /// Return only the selected contents. No file is created in Home.
    ReadOnly(ImportLimit),
    OpenFolder,
}

/// Ephemeral document contents. Do not include a chosen path in any result,
/// and keep the contents out of traces and diagnostic formatting.
#[derive(PartialEq, Eq)]
pub struct SelectedDocument(Vec<u8>);

impl std::fmt::Debug for SelectedDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SelectedDocument(..)")
    }
}

impl SelectedDocument {
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum LibraryResult {
    Selected(SelectedDocument),
    Imported(HomeEntry),
    Opened,
    Cancelled,
}

/// No error projected into the application contains an OS path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryError {
    Denied,
    Unavailable,
    NoPicker,
    InvalidFile,
    InvalidEncoding,
    InvalidContent,
    Unsupported,
    SizeLimit,
    Conflict,
    Storage,
    PublicationUnconfirmed,
}

use LibraryError as Error;

#[derive(Clone)]
enum Scope {
    Installed(StorageSpaces),
    Source(PathBuf),
}

enum Prepared {
    Import(PreparedHomeFile),
    Document(SelectedDocument),
}

/// One request, owned by one live application generation. Drop to cancel
/// the OS interaction and discard any uncommitted background copy.
pub struct LibraryRequest {
    subject: Subject,
    dialog: FileDialog,
    action: LibraryAction,
    scope: Scope,
    preparing: Option<Receiver<Result<Prepared, Error>>>,
    validate: Option<DocumentCheck>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for LibraryRequest {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Core {
    fn library_gateway(&self, subject: &Subject) -> Result<&AppGateway, Error> {
        let gateway = self.gateway(subject).map_err(|_| Error::Denied)?;
        let declared = self.running[subject.app()]
            .manifest
            .as_ref()
            .is_some_and(|manifest| {
                manifest
                    .capabilities
                    .iter()
                    .any(|item| item == "file.picker")
            });
        if !declared || self.spaces().legacy_inline_installs {
            return Err(Error::Denied);
        }
        Ok(gateway)
    }

    /// Query only the entry points this installed app may expose.
    ///
    /// # Errors
    /// Requires an active, declared and authorized three-space caller.
    pub fn library_support(&self, subject: &Subject) -> Result<FileDialogSupport, Error> {
        self.library_gateway(subject)?
            .file_dialog_support(subject.generation())
            .map_err(|_| Error::Denied)
    }

    /// The host authenticates a user gesture before entering this method.
    /// The only directory that can be revealed is this Core's own Home.
    ///
    /// # Errors
    /// Rejects stale owners, unsupported platforms and redirected storage.
    pub fn begin_library_request(
        &self,
        subject: &Subject,
        action: LibraryAction,
    ) -> Result<LibraryRequest, Error> {
        LibraryRequest::begin(
            subject,
            self.library_gateway(subject)?,
            action,
            Scope::Installed(self.spaces().clone()),
        )
    }

    /// Non-blocking observation. Only the same live, declared caller may
    /// receive bytes or publish a fully verified copy into Home.
    ///
    /// # Errors
    /// A stale, denied, failed or conflicting request must be discarded.
    pub fn poll_library_request(
        &self,
        request: &mut LibraryRequest,
    ) -> Result<Option<LibraryResult>, Error> {
        if !matches!(request.scope, Scope::Installed(_)) {
            return Err(Error::Denied);
        }
        request.poll(self.library_gateway(&request.subject)?)
    }
}

impl LibraryRequest {
    /// Narrow a read-only request with a trusted host format check. The check
    /// runs on the file preparation thread before the final grant check.
    #[must_use]
    pub fn with_document_validation(mut self, validate: DocumentCheck) -> Self {
        self.validate = Some(validate);
        self
    }

    /// Select one document for a trusted host's verified source generation.
    /// The host supplies the protected profile directory and checks the
    /// physical input. Application code may supply neither a path nor a UID.
    ///
    /// # Errors
    /// Rejects missing declarations, stale generations and redirected roots.
    pub fn begin_read_only(
        source: &SourceGeneration,
        excluded: &Path,
        limit: ImportLimit,
    ) -> Result<Self, Error> {
        if !source.subject().is_live() || !source.declares("file.picker") {
            return Err(Error::Denied);
        }
        let profile = checked_directory(excluded)?;
        Self::begin(
            source.subject(),
            &source.gateway(),
            LibraryAction::ReadOnly(limit),
            Scope::Source(profile),
        )
    }

    /// Check the same generation again when delivering a single result.
    ///
    /// # Errors
    /// Rejects foreign or retired generations, revoked access and invalid files.
    pub fn poll_read_only(
        &mut self,
        source: &SourceGeneration,
    ) -> Result<Option<LibraryResult>, Error> {
        if !matches!(self.scope, Scope::Source(_))
            || !matches!(self.action, LibraryAction::ReadOnly(_))
            || !source.declares("file.picker")
            || source.subject() != &self.subject
        {
            return Err(Error::Denied);
        }
        self.poll(&source.gateway())
    }

    fn begin(
        subject: &Subject,
        gateway: &AppGateway,
        action: LibraryAction,
        scope: Scope,
    ) -> Result<Self, Error> {
        if !subject.is_live() {
            return Err(Error::Denied);
        }
        let generation = subject.generation();
        let support = gateway
            .file_dialog_support(generation)
            .map_err(|_| Error::Denied)?;
        if matches!(action, LibraryAction::ReadOnly(_)) && !support.select_file {
            return Err(Error::NoPicker);
        }
        let dialog = match action {
            LibraryAction::Import(_) => gateway.select_file(generation),
            LibraryAction::ReadOnly(_) => gateway.select_document(generation, subject.app()),
            LibraryAction::OpenFolder => {
                let Scope::Installed(spaces) = &scope else {
                    return Err(Error::Denied);
                };
                gateway.open_folder(generation, &checked_directory(&spaces.home_root)?)
            }
        }
        .map_err(|_| Error::Unavailable)?;
        Ok(LibraryRequest {
            subject: subject.clone(),
            dialog,
            action,
            scope,
            preparing: None,
            validate: None,
            cancelled: Arc::new(AtomicBool::new(false)),
        })
    }

    fn poll(&mut self, gateway: &AppGateway) -> Result<Option<LibraryResult>, Error> {
        if !self.subject.is_live() {
            return Err(Error::Denied);
        }
        let generation = self.subject.generation();
        gateway
            .check_file_selection(generation, &self.dialog)
            .map_err(|_| Error::Denied)?;
        if let Some(worker) = &self.preparing {
            let prepared = match worker.try_recv() {
                Ok(prepared) => prepared?,
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(mpsc::TryRecvError::Disconnected) => return Err(Error::Storage),
            };
            let result = gateway
                .commit_file_selection(generation, &mut self.dialog, || {
                    Ok(match prepared {
                        Prepared::Import(file) => file
                            .publish()
                            .map(LibraryResult::Imported)
                            .map_err(|error| {
                                map_storage_error(&error, Error::PublicationUnconfirmed)
                            }),
                        Prepared::Document(document) => Ok(LibraryResult::Selected(document)),
                    })
                })
                .map_err(|_| Error::Denied)?;
            return result.map(Some);
        }

        match gateway
            .poll_file_dialog(generation, &mut self.dialog)
            .map_err(|_| Error::Unavailable)?
        {
            None => Ok(None),
            Some(FileDialogResult::Cancelled) => Ok(Some(LibraryResult::Cancelled)),
            Some(FileDialogResult::Opened) if matches!(self.action, LibraryAction::OpenFolder) => {
                Ok(Some(LibraryResult::Opened))
            }
            Some(FileDialogResult::Selected(path)) => {
                let action = self.action;
                let validate = self.validate;
                let scope = self.scope.clone();
                let subject = self.subject.clone();
                let cancelled = self.cancelled.clone();
                let (send, response) = mpsc::channel();
                thread::Builder::new()
                    .name("cavetto-file-import".into())
                    .spawn(move || {
                        let active = || subject.is_live() && !cancelled.load(Ordering::Acquire);
                        let result = stage_selection(&scope, &path, action, active)
                            .and_then(|prepared| validate_document(prepared, validate, active));
                        let _ = send.send(result);
                    })
                    .map_err(|_| Error::Unavailable)?;
                self.preparing = Some(response);
                Ok(None)
            }
            Some(FileDialogResult::Opened) => Err(Error::Denied),
        }
    }
}

fn validate_document(
    prepared: Prepared,
    check: Option<DocumentCheck>,
    active: impl Fn() -> bool,
) -> Result<Prepared, Error> {
    if !active() {
        return Err(Error::Denied);
    }
    if let (Prepared::Document(document), Some(check)) = (&prepared, check) {
        let result = check(document.as_bytes());
        if !active() {
            return Err(Error::Denied);
        }
        result?;
    }
    Ok(prepared)
}

fn checked_directory(path: &Path) -> Result<PathBuf, Error> {
    let absolute = std::path::absolute(path).map_err(|_| Error::Storage)?;
    let actual = absolute.canonicalize().map_err(|_| Error::Storage)?;
    // Windows canonicalization adds the verbatim disk prefix even to a
    // regular absolute path. Keep it for matching against the OS selection.
    let direct = actual == absolute;
    #[cfg(windows)]
    let direct = direct
        || actual
            .to_str()
            .and_then(|path| path.strip_prefix(r"\\?\"))
            .is_some_and(|path| Path::new(path) == absolute);
    if !direct || !actual.is_dir() {
        return Err(Error::Storage);
    }
    Ok(actual)
}

fn destination(scope: &Scope, path: &Path, limit: ImportLimit) -> Result<(String, u64), Error> {
    if !path.is_absolute()
        || path.components().any(|part| match part {
            Component::RootDir | Component::Prefix(_) => false,
            Component::Normal(name) => name.as_encoded_bytes().starts_with(b"."),
            _ => true,
        })
        || ["/proc", "/sys", "/dev"]
            .iter()
            .any(|root| path.starts_with(root))
    {
        return Err(Error::InvalidFile);
    }
    match scope {
        Scope::Source(profile) => {
            if path.starts_with(checked_directory(profile)?) {
                return Err(Error::Denied);
            }
        }
        Scope::Installed(spaces) => {
            let system = checked_directory(&spaces.system_root)?;
            let sandboxes = checked_directory(&spaces.sandbox_root)?;
            let home = checked_directory(&spaces.home_root)?;
            // The desktop profile also holds sibling installations, signing metadata,
            // controller credentials and other private state outside the three roots.
            let profile = system
                .parent()
                .filter(|parent| parent.parent().is_some() && Some(*parent) == sandboxes.parent());
            if [system.as_path(), sandboxes.as_path(), home.as_path()]
                .iter()
                .any(|root| path.starts_with(root))
                || profile.is_some_and(|parent| path.starts_with(parent))
            {
                return Err(Error::Denied);
            }
        }
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(Error::InvalidFile)?;
    if name.trim() != name || name.contains('\\') || name.chars().any(char::is_control) {
        return Err(Error::InvalidFile);
    }
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .ok_or(Error::Unsupported)?;
    let max = limit(&extension.to_ascii_lowercase()).ok_or(Error::Unsupported)?;
    Ok((
        format!("Imports/{name}"),
        max.min(MAX_HOME_FILE_BYTES as u64),
    ))
}

fn stage_selection(
    scope: &Scope,
    path: &Path,
    action: LibraryAction,
    active: impl Fn() -> bool,
) -> Result<Prepared, Error> {
    if !active() {
        return Err(Error::Denied);
    }
    let (LibraryAction::Import(limit) | LibraryAction::ReadOnly(limit)) = action else {
        return Err(Error::Denied);
    };
    let (relative, max) = destination(scope, path, limit)?;
    let file = FileDialog::open_selected(path).map_err(|_| Error::InvalidFile)?;
    let content = read_selection(file, max, &active)?;
    if !active() {
        return Err(Error::Denied);
    }
    if matches!(action, LibraryAction::ReadOnly(_)) {
        return Ok(Prepared::Document(SelectedDocument(content)));
    }
    let Scope::Installed(spaces) = scope else {
        return Err(Error::Denied);
    };
    prepare_home_file(&spaces.home_root, &relative, &content)
        .map(Prepared::Import)
        .map_err(|error| map_storage_error(&error, Error::Storage))
}

fn read_selection(file: File, max: u64, active: impl Fn() -> bool) -> Result<Vec<u8>, Error> {
    let before = file.metadata().map_err(|_| Error::InvalidFile)?;
    if before.len() == 0 || !before.is_file() {
        return Err(Error::InvalidFile);
    }
    if before.len() > max {
        return Err(Error::SizeLimit);
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    let mut input = (&file).take(before.len() + 1);
    let mut buf = [0; 32 * 1024];
    while active() {
        let n = input.read(&mut buf).map_err(|_| Error::InvalidFile)?;
        if n == 0 {
            let after = file.metadata().map_err(|_| Error::InvalidFile)?;
            if bytes.len() as u64 != before.len()
                || before.len() != after.len()
                || before.modified().ok() != after.modified().ok()
            {
                return Err(Error::InvalidFile);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if after.nlink() != 1 {
                    return Err(Error::InvalidFile);
                }
            }
            if bytes.starts_with(b"-----BEGIN ")
                && bytes[..bytes.len().min(100)]
                    .windows(b"PRIVATE KEY-----".len())
                    .any(|part| part == b"PRIVATE KEY-----")
            {
                return Err(Error::Denied);
            }
            return Ok(bytes);
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    Err(Error::Denied)
}

fn map_storage_error(error: &str, other: Error) -> Error {
    if error.starts_with("conflict:") {
        Error::Conflict
    } else {
        other
    }
}

#[cfg(test)]
mod opml_policy_tests {
    use super::*;
    #[test]
    fn opml_policy_keeps_rss_filter_and_byte_budget_separate() {
        assert_eq!(opml_limit("opml"), Some(FEED_BYTES as u64));
        assert_eq!(feed_limit("opml"), None);
        for extension in ["xml", "rss", "atom", "opml.zip", "opml\n", "html"] {
            assert_eq!(opml_limit(extension), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::Manifest;
    use sha2::{Digest, Sha256};
    use std::fs;

    #[cfg(windows)]
    #[test]
    fn normal_drive_and_verbatim_profile_paths_protect_the_same_tree() {
        let temp = tempfile::tempdir().unwrap();
        let actual = temp.path().canonicalize().unwrap();
        let plain = Path::new(actual.to_str().unwrap().strip_prefix(r"\\?\").unwrap());
        assert_eq!(checked_directory(plain).unwrap(), actual);
        let profile = Scope::Source(plain.to_path_buf());
        assert_eq!(
            destination(&profile, &actual.join("private.txt"), text),
            Err(Error::Denied)
        );
    }

    #[test]
    fn private_checks_can_only_narrow_the_selection_before_publication() {
        use std::cell::Cell;
        let document = || Prepared::Document(SelectedDocument(vec![0xff]));
        let encoding: DocumentCheck = |bytes| {
            std::str::from_utf8(bytes)
                .map(|_| ())
                .map_err(|_| Error::InvalidEncoding)
        };
        assert!(matches!(
            validate_document(document(), Some(encoding), || true),
            Err(Error::InvalidEncoding)
        ));
        assert!(matches!(
            validate_document(document(), None, || true),
            Ok(Prepared::Document(_))
        ));
        assert!(matches!(
            validate_document(document(), Some(|_| panic!()), || false),
            Err(Error::Denied)
        ));
        let live = Cell::new(true);
        assert!(matches!(
            validate_document(document(), Some(encoding), || live.replace(false)),
            Err(Error::Denied)
        ));
    }

    fn text(ext: &str) -> Option<u64> {
        (ext == "txt").then_some(u64::MAX)
    }

    #[test]
    fn filters_are_bounded_and_cannot_copy_from_the_desktop_profile() {
        let tmp = tempfile::Builder::new()
            .prefix("cavetto-import-")
            .tempdir()
            .unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let profile = root.join("desktop");
        let spaces = StorageSpaces::unified(&profile);
        spaces.ensure_layout().unwrap();
        let scope = Scope::Installed(spaces.clone());
        let source = Scope::Source(profile.clone());
        for path in [
            profile.join("installed-apps/user/notes.txt"),
            profile.join("credentials.txt"),
            spaces.system_root.join("key.txt"),
            spaces.sandbox_root.join("app/private.txt"),
            spaces.home_root.join("already.txt"),
        ] {
            assert_eq!(destination(&source, &path, text), Err(Error::Denied));
            assert_eq!(destination(&scope, &path, text), Err(Error::Denied));
        }
        for name in [
            ".hidden.txt",
            ".secret/public.txt",
            "file.txt ",
            "bad\n.txt",
            "bad\\.txt",
            "../hidden.txt",
        ] {
            assert_eq!(
                destination(&scope, &root.join(name), text),
                Err(Error::InvalidFile)
            );
        }
        assert_eq!(
            destination(&scope, &root.join("movie.mp4"), text),
            Err(Error::Unsupported)
        );
        assert_eq!(
            destination(&scope, &root.join("中文.TXT"), text),
            Ok(("Imports/中文.TXT".into(), MAX_HOME_FILE_BYTES as u64))
        );
    }

    #[test]
    fn feed_selections_are_bounded_and_do_not_leak_contents_in_diagnostics() {
        for ext in ["rss", "atom", "xml"] {
            assert_eq!(feed_limit(ext), Some(2 * 1024 * 1024));
        }
        for ext in ["html", "txt", "feed", "xml\n", "rss.zip"] {
            assert_eq!(feed_limit(ext), None);
        }
        let selected = SelectedDocument(b"private".to_vec());
        assert!(!format!("{selected:?}").contains("private"));
        assert_eq!(selected.as_bytes(), b"private");
        assert_eq!(selected.into_bytes(), b"private");
    }

    #[test]
    fn document_requests_check_the_source_manifest_liveness_and_gateway_before_prompt() {
        let tmp = tempfile::tempdir().unwrap();
        let source = |names: &[&str]| {
            SourceGeneration::prepare(
                "org.example.reader",
                "installation",
                1,
                None,
                tmp.path().join("profile"),
                names,
            )
            .unwrap()
            .0
        };
        let begin = |source: &SourceGeneration| {
            LibraryRequest::begin_read_only(source, tmp.path(), feed_limit).err()
        };
        let undeclared = source(&["storage.app"]);
        assert_eq!(begin(&undeclared), Some(Error::Denied));
        drop(undeclared);
        let mut declared = source(&["file.picker"]);
        assert!(declared.declares("file.picker"));
        declared
            .gateway()
            .set_os_denied(declared.subject().generation(), "file.picker", true)
            .unwrap();
        assert_eq!(begin(&declared), Some(Error::Denied));
        declared.retire();
        assert_eq!(begin(&declared), Some(Error::Denied));
    }

    #[test]
    fn only_active_bounded_nonempty_files_can_be_prepared() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("picked.txt");
        let open = || File::open(&path).unwrap();
        fs::write(&path, b"").unwrap();
        assert_eq!(read_selection(open(), 3, || true), Err(Error::InvalidFile));
        fs::write(&path, b"abc").unwrap();
        assert_eq!(read_selection(open(), 3, || false), Err(Error::Denied));
        assert_eq!(read_selection(open(), 2, || true), Err(Error::SizeLimit));
        assert_eq!(read_selection(open(), 3, || true).unwrap(), b"abc");
        fs::write(&path, b"-----BEGIN OPENSSH PRIVATE KEY-----").unwrap();
        assert_eq!(read_selection(open(), 100, || true), Err(Error::Denied));
    }

    #[test]
    fn undeclared_os_denied_and_retired_callers_never_get_a_dialog() {
        let tmp = tempfile::tempdir().unwrap();
        let mut core = Core::open_spaces(StorageSpaces::unified(tmp.path())).unwrap();
        let mut activate = |app: &str, declared: bool| {
            let mut manifest = Manifest::new(app, "publisher", 1, 1);
            if declared {
                manifest.capabilities.push("file.picker".into());
            }
            let bytes = manifest.pack(b"test").unwrap();
            core.import_package(&bytes, &format!("{:x}", Sha256::digest(&bytes)))
                .unwrap();
            core.activate(app, |_| Ok(())).unwrap()
        };
        let omitted = activate("omitted", false);
        let files = activate("files", true);
        assert_eq!(core.library_support(&omitted).unwrap_err(), Error::Denied);
        assert!(core
            .begin_library_request(&omitted, LibraryAction::OpenFolder)
            .is_err());
        core.gateway(&files)
            .unwrap()
            .set_os_denied(files.generation(), "file.picker", true)
            .unwrap();
        assert_eq!(core.library_support(&files).unwrap_err(), Error::Denied);
        assert!(core
            .begin_library_request(&files, LibraryAction::Import(text))
            .is_err());
        core.close(files.app());
        assert_eq!(core.library_support(&files).unwrap_err(), Error::Denied);
    }
}

/// Host-owned coordinated read. Dropping the owner retires all worker handles.
/// No borrowed security-scoped path may outlive `read`; only Core staging survives.
pub struct CoordinatedDocumentRequest(Arc<CoordinatedDocumentState>);
#[derive(Clone)]
pub struct CoordinatedDocumentRead(Arc<CoordinatedDocumentState>);
struct CoordinatedDocumentState {
    subject: Subject,
    gateway: Arc<AppGateway>,
    selection: std::sync::Mutex<Option<cavetto_capability_gateway::CoordinatedSelection>>,
    prepared: std::sync::Mutex<Option<Prepared>>,
    scope: Scope,
    action: LibraryAction,
    validate: Option<DocumentCheck>,
    cancelled: AtomicBool,
    reading: AtomicBool,
}
impl CoordinatedDocumentState {
    fn active(&self) -> bool {
        !self.cancelled.load(Ordering::Acquire) && self.subject.is_live() &&
        self.selection.lock().ok().is_some_and(|selection| selection.as_ref().is_some_and(|selection|
            self.gateway.check_coordinated_selection(self.subject.generation(), selection).is_ok()))
    }
}
impl Drop for CoordinatedDocumentRequest {
    fn drop(&mut self) {
        self.0.cancelled.store(true, Ordering::Release);
        if let Ok(mut prepared) = self.0.prepared.lock() { prepared.take(); }
    }
}
impl CoordinatedDocumentRequest {
    pub fn reader(&self) -> CoordinatedDocumentRead { CoordinatedDocumentRead(self.0.clone()) }
}
impl CoordinatedDocumentRead {
    /// Observe the same subject and admission without issuing or granting anything.
    pub fn is_active(&self) -> bool { self.0.active() }
    /// Retire immediately from the native Done callback, even while Read unwinds.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
        if let Ok(mut prepared) = self.0.prepared.lock() { prepared.take(); }
    }
    /// Call synchronously inside the OS security-scope/coordinator accessor.
    /// Core retains original private-root, link, size, encoding and content checks.
    pub fn read(&self, path: &Path) -> Result<(), LibraryError> {
        if !self.0.active() || self.0.reading.swap(true, Ordering::AcqRel) { return Err(Error::Denied); }
        self.0.gateway.picked_file(self.0.subject.generation(), path).map_err(|_| Error::Denied)?;
        if !self.0.active() { return Err(Error::Denied); }
        let prepared = stage_selection(&self.0.scope, path, self.0.action, || self.0.active())?;
        let prepared = validate_document(prepared, self.0.validate, || self.0.active())?;
        let mut staged = self.0.prepared.lock().map_err(|_| Error::Denied)?;
        if !self.0.active() { return Err(Error::Denied); }
        *staged = Some(prepared);
        Ok(())
    }
}
impl Core {
    /// Trusted native gesture only. The platform capability gate stays authoritative.
    pub fn begin_coordinated_document(&self, subject: &Subject, limit: ImportLimit,
        validate: Option<DocumentCheck>) -> Result<CoordinatedDocumentRequest, LibraryError> {
        let gateway = self.library_gateway(subject)?;
        let selection = gateway.begin_coordinated_selection(subject.generation()).map_err(|_| Error::NoPicker)?;
        let gateway = self.running.get(subject.app()).filter(|app| &app.subject == subject)
            .ok_or(Error::Denied)?.gateway.clone();
        Ok(CoordinatedDocumentRequest(Arc::new(CoordinatedDocumentState {
            subject: subject.clone(), gateway, selection: std::sync::Mutex::new(Some(selection)),
            prepared: std::sync::Mutex::new(None), scope: Scope::Installed(self.spaces().clone()),
            action: LibraryAction::ReadOnly(limit), validate, cancelled: AtomicBool::new(false), reading: AtomicBool::new(false),
        })))
    }
    /// Consume staging once on the Host thread after rechecking the same live subject.
    pub fn finish_coordinated_document(&self, request: CoordinatedDocumentRequest) -> Result<LibraryResult, LibraryError> {
        let gateway = self.library_gateway(&request.0.subject)?;
        if !request.0.active() { return Err(Error::Denied); }
        let selection = request.0.selection.lock().map_err(|_| Error::Denied)?.take().ok_or(Error::Denied)?;
        let prepared = request.0.prepared.lock().map_err(|_| Error::Denied)?.take().ok_or(Error::Denied)?;
        gateway.commit_coordinated_selection(request.0.subject.generation(), selection, || match prepared {
            Prepared::Document(document) => Ok(LibraryResult::Selected(document)),
            Prepared::Import(_) => Err("foreign coordinated operation".into()),
        }).map_err(|_| Error::Denied)
    }
}
