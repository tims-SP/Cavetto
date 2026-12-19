//! Spec: docs/specs/runtime-and-core.md (CON-THREE-SPACE-STORAGE)
//! A host gesture requests the OS picker. No application-supplied path,
//! ambient directory access or standing grant is part of this operation.
use crate::{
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

pub enum LibraryAction {
    Import(ImportLimit),
    OpenFolder,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LibraryResult {
    Imported(HomeEntry),
    Opened,
    Cancelled,
}

/// No error projected into the application contains an OS path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryError {
    Denied,
    Unavailable,
    InvalidFile,
    Unsupported,
    SizeLimit,
    Conflict,
    Storage,
    PublicationUnconfirmed,
}

use LibraryError as Error;

/// One request, owned by one live application generation. Drop to cancel
/// the OS interaction and discard any uncommitted background copy.
pub struct LibraryRequest {
    subject: Subject,
    dialog: FileDialog,
    action: LibraryAction,
    preparing: Option<Receiver<Result<PreparedHomeFile, Error>>>,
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
        let gateway = self.library_gateway(subject)?;
        let home = checked_directory(self.home_root())?;
        let dialog = match action {
            LibraryAction::Import(_) => gateway.select_file(subject.generation()),
            LibraryAction::OpenFolder => gateway.open_folder(subject.generation(), &home),
        }
        .map_err(|_| Error::Unavailable)?;
        Ok(LibraryRequest {
            subject: subject.clone(),
            dialog,
            action,
            preparing: None,
            cancelled: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Non-blocking observation. Import IO runs off the host thread. Only
    /// the confirmed owner may publish a fully verified copy into Home.
    ///
    /// # Errors
    /// A stale, denied, failed or conflicting request must be discarded.
    pub fn poll_library_request(
        &self,
        request: &mut LibraryRequest,
    ) -> Result<Option<LibraryResult>, Error> {
        let gateway = self.library_gateway(&request.subject)?;
        let generation = request.subject.generation();
        gateway
            .check_file_selection(generation, &request.dialog)
            .map_err(|_| Error::Denied)?;
        if let Some(worker) = &request.preparing {
            let prepared = match worker.try_recv() {
                Ok(prepared) => prepared?,
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(mpsc::TryRecvError::Disconnected) => return Err(Error::Storage),
            };
            let published = gateway
                .commit_file_selection(generation, &mut request.dialog, || Ok(prepared.publish()))
                .map_err(|_| Error::Denied)?;
            return published
                .map(|entry| Some(LibraryResult::Imported(entry)))
                .map_err(|error| map_storage_error(&error, Error::PublicationUnconfirmed));
        }

        match gateway
            .poll_file_dialog(generation, &mut request.dialog)
            .map_err(|_| Error::Unavailable)?
        {
            None => Ok(None),
            Some(FileDialogResult::Cancelled) => Ok(Some(LibraryResult::Cancelled)),
            Some(FileDialogResult::Opened)
                if matches!(request.action, LibraryAction::OpenFolder) =>
            {
                Ok(Some(LibraryResult::Opened))
            }
            Some(FileDialogResult::Selected(path)) => {
                let LibraryAction::Import(limit) = request.action else {
                    return Err(Error::Denied);
                };
                let spaces = self.spaces().clone();
                let subject = request.subject.clone();
                let cancelled = request.cancelled.clone();
                let (send, response) = mpsc::channel();
                thread::Builder::new()
                    .name("cavetto-file-import".into())
                    .spawn(move || {
                        let active = || subject.is_live() && !cancelled.load(Ordering::Acquire);
                        let result = stage_selection(&spaces, &path, limit, active);
                        let _ = send.send(result);
                    })
                    .map_err(|_| Error::Unavailable)?;
                request.preparing = Some(response);
                Ok(None)
            }
            Some(FileDialogResult::Opened) => Err(Error::Denied),
        }
    }
}

fn checked_directory(path: &Path) -> Result<PathBuf, Error> {
    let absolute = std::path::absolute(path).map_err(|_| Error::Storage)?;
    let actual = absolute.canonicalize().map_err(|_| Error::Storage)?;
    if actual != absolute || !actual.is_dir() {
        return Err(Error::Storage);
    }
    Ok(actual)
}

fn destination(
    spaces: &StorageSpaces,
    path: &Path,
    limit: ImportLimit,
) -> Result<(String, u64), Error> {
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
    spaces: &StorageSpaces,
    path: &Path,
    limit: ImportLimit,
    active: impl Fn() -> bool,
) -> Result<PreparedHomeFile, Error> {
    if !active() {
        return Err(Error::Denied);
    }
    let (relative, max) = destination(spaces, path, limit)?;
    let file = FileDialog::open_selected(path).map_err(|_| Error::InvalidFile)?;
    let content = read_selection(file, max, &active)?;
    if !active() {
        return Err(Error::Denied);
    }
    prepare_home_file(&spaces.home_root, &relative, &content)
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
mod tests {
    use super::*;
    use crate::package::Manifest;
    use sha2::{Digest, Sha256};
    use std::fs;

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
        for path in [
            profile.join("installed-apps/user/notes.txt"),
            profile.join("credentials.txt"),
            spaces.system_root.join("key.txt"),
            spaces.sandbox_root.join("app/private.txt"),
            spaces.home_root.join("already.txt"),
        ] {
            assert_eq!(destination(&spaces, &path, text), Err(Error::Denied));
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
                destination(&spaces, &root.join(name), text),
                Err(Error::InvalidFile)
            );
        }
        assert_eq!(
            destination(&spaces, &root.join("movie.mp4"), text),
            Err(Error::Unsupported)
        );
        assert_eq!(
            destination(&spaces, &root.join("中文.TXT"), text),
            Ok(("Imports/中文.TXT".into(), MAX_HOME_FILE_BYTES as u64))
        );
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
