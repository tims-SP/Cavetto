//! Linux desktop adapter. Use a dedicated portal connection so cancellation
//! cannot affect another application or the renderer's own D-Bus connection.
//!
//! Before libwayland consumes WAYLAND_SOCKET, Linux backend initialization
//! or the first support query records the process's socket-only configuration.
//! OnceLock shares just that one fact across threads and later app generations.
//! The window owns the connection. No descriptor or bus address is retained,
//! so this observation needs no shutdown or permission revocation hook.
use super::{
    mpsc, oneshot, DialogOwner, FileDialog, FileDialogResult, FileDialogSupport, InstallationFile,
};
use ashpd::desktop::{file_chooser, open_uri, ResponseError};
use ashpd::zbus::Connection;
use std::{
    env,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::OnceLock,
    thread,
    time::Duration,
};
use tokio::time::{sleep, timeout};
use url::Url;

const CHOOSER: &str = "/usr/bin/zenity";
const OPENER: &str = "/usr/bin/gio";
const NO_PORTAL: &str = "desktop file portal unavailable";

fn configured(name: &str) -> bool {
    env::var_os(name).is_some_and(|value| !value.is_empty())
}

fn named_display() -> bool {
    configured("DISPLAY") || configured("WAYLAND_DISPLAY")
}

fn socket_only(
    observed: &OnceLock<bool>,
    named: bool,
    socket: impl FnOnce() -> Option<String>,
) -> bool {
    *observed.get_or_init(|| {
        !named
            && socket().is_some_and(|value| {
                value.bytes().all(|b| b.is_ascii_digit())
                    && value.parse::<std::os::fd::RawFd>().is_ok()
            })
    })
}

pub(crate) fn preconnected_wayland() -> bool {
    static INHERITED: OnceLock<bool> = OnceLock::new();
    socket_only(&INHERITED, named_display(), || {
        env::var("WAYLAND_SOCKET").ok()
    })
}

pub(super) fn support() -> FileDialogSupport {
    let preconnected = preconnected_wayland();
    let desktop = named_display();
    let bus = configured("DBUS_SESSION_BUS_ADDRESS");
    FileDialogSupport {
        select_file: (desktop && (bus || Path::new(CHOOSER).is_file())) || (preconnected && bus),
        open_folder: desktop && (bus || Path::new(OPENER).is_file()),
    }
}

pub(super) fn start(owner: DialogOwner, dir: Option<PathBuf>) -> Result<FileDialog, String> {
    let (title, accept) = match &owner {
        DialogOwner::Document(_, app) => (format!("Open one document for {app}"), "Open"),
        DialogOwner::Application(_) => ("Import a file into Cavetto Home".to_owned(), "Import"),
        DialogOwner::Installer(InstallationFile::Package) => (
            "Select a Cavetto application package".to_owned(),
            "Select package",
        ),
        DialogOwner::Installer(InstallationFile::RegistryAccess) => (
            "Select access to a local Cavetto registry".to_owned(),
            "Select access file",
        ),
        DialogOwner::Installer(InstallationFile::PublisherKey) => (
            "Select the publisher’s public key".to_owned(),
            "Select public key",
        ),
    };
    let (send, response) = mpsc::sync_channel(1);
    let (cancel, mut cancelled) = oneshot::channel();
    let worker = thread::Builder::new()
        .name("cavetto-file-dialog".into())
        .spawn(move || {
            let labels = (title.as_str(), accept);
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "file dialog worker unavailable".to_string())
                .and_then(|runtime| runtime.block_on(async {
                    let mut connection = None;
                    let operation = async {
                        if configured("DBUS_SESSION_BUS_ADDRESS") {
                            connection = Connection::session().await.ok();
                            if let Some(bus) = &connection {
                                match portal(bus, dir.as_deref(), labels).await {
                                    Err(ashpd::Error::PortalNotFound(_)) => {}
                                    Err(error) => return portal_failure(&error, dir.is_some()),
                                    Ok(result) => return result,
                                }
                            }
                        }
                        fallback(dir.as_deref(), labels).await
                    };
                    let result = tokio::select! {
                        biased;
                        _ = &mut cancelled => Ok(FileDialogResult::Cancelled),
                        response = timeout(Duration::from_secs(600), operation) =>
                            response.map_err(|_| "file dialog timed out".to_string()).and_then(|r| r),
                    };
                    if let Some(bus) = connection {
                        let _ = timeout(Duration::from_millis(500), bus.close()).await;
                    }
                    result
                }));
            let _ = send.send(result);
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

fn portal_failure(error: &ashpd::Error, opening_folder: bool) -> Result<FileDialogResult, String> {
    use ashpd::{Error, PortalError};
    // GTK returns response 1 for its Cancel button, but response 2 for
    // Escape and window close. Response 2 can also mean an actual failure.
    // Only an explicit cancellation is silent. Never retry a refused
    // request through a second chooser or expose the provider's message.
    match error {
        Error::Response(ResponseError::Cancelled) | Error::Portal(PortalError::Cancelled(_)) => {
            Ok(FileDialogResult::Cancelled)
        }
        Error::Response(ResponseError::Other) | Error::Portal(PortalError::WindowDestroyed(_)) => {
            Err(if opening_folder {
                "Folder not opened. The request ended before it could finish."
            } else {
                "No file selected. The dialog closed or the request could not finish."
            }
            .into())
        }
        Error::Portal(PortalError::NotAllowed(_)) => {
            Err("File access denied. Check your desktop permissions.".into())
        }
        _ => Err("File request failed. Check the desktop portal and try again.".into()),
    }
}

// Walk from the filesystem root through descriptors. A path with a link
// anywhere in the chain, a FIFO, a device or a hard link is not a selection.
fn checked_open(path: &Path, directory: bool) -> std::io::Result<std::fs::File> {
    use rustix::fs::{open, openat, statat, AtFlags, FileType, Mode, OFlags};
    use std::os::unix::fs::MetadataExt;
    use std::path::Component;

    fn invalid() -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid local selection")
    }

    let mut components = path.components().peekable();
    if components.next() != Some(Component::RootDir)
        || !path
            .canonicalize()
            .is_ok_and(|actual| actual.as_os_str() == path.as_os_str())
    {
        return Err(invalid());
    }
    let safe = OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let walk = safe | OFlags::PATH | OFlags::DIRECTORY;
    let mut parent = open("/", walk, Mode::empty())?;
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err(invalid());
        };
        if components.peek().is_some() {
            parent = openat(&parent, name, walk, Mode::empty())?;
            continue;
        }
        let before = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let kind = FileType::from_raw_mode(before.st_mode);
        let mut flags = safe | OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY;
        if directory {
            if kind != FileType::Directory {
                return Err(invalid());
            }
            flags |= OFlags::DIRECTORY;
        } else if kind != FileType::RegularFile || before.st_nlink != 1 {
            return Err(invalid());
        }
        let file = std::fs::File::from(openat(&parent, name, flags, Mode::empty())?);
        let after = file.metadata()?;
        if after.dev() != before.st_dev
            || after.ino() != before.st_ino
            || if directory {
                !after.is_dir()
            } else {
                !after.is_file() || after.nlink() != 1
            }
        {
            return Err(invalid());
        }
        return Ok(file);
    }
    Err(invalid())
}

pub(super) fn open_selected(path: &Path) -> Result<std::fs::File, String> {
    checked_open(path, false).map_err(|_| "choose a regular local file without links".into())
}

async fn portal(
    bus: &Connection,
    dir: Option<&Path>,
    (title, accept): (&str, &str),
) -> Result<Result<FileDialogResult, String>, ashpd::Error> {
    if let Some(dir) = dir {
        // XDG OpenURI rejects local file:// URLs. Passing the directory
        // itself to OpenFile opens that exact folder. OpenDirectory would
        // reveal its parent, which can also contain private application data.
        let Ok(folder) = checked_open(dir, true) else {
            return Ok(Err("invalid folder".into()));
        };
        open_uri::OpenFileRequest::default()
            .connection(Some(bus.clone()))
            .send_file(&folder)
            .await?
            .response()?;
        return Ok(Ok(FileDialogResult::Opened));
    }
    let response = file_chooser::OpenFileRequest::default()
        .connection(Some(bus.clone()))
        .modal(true)
        .title(title)
        .accept_label(accept)
        .multiple(false)
        .directory(false)
        .send()
        .await?
        .response()?;
    let [uri] = response.uris() else {
        return Ok(Err("expected one local file".into()));
    };
    Ok(local_path(uri.as_str()).map(FileDialogResult::Selected))
}

fn local_path(uri: &str) -> Result<PathBuf, String> {
    Url::parse(uri)
        .ok()
        .filter(|url| url.scheme() == "file" && url.query().is_none() && url.fragment().is_none())
        .and_then(|url| url.to_file_path().ok())
        .filter(|path| path.is_absolute() && !path.as_os_str().as_encoded_bytes().contains(&0))
        .ok_or_else(|| "choose one local file".into())
}

struct Tool(Child);

impl Drop for Tool {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// Only fixed OS executables are accepted on desktops without a portal.
// Never pass imported names, application strings or a token to a shell.
async fn fallback(
    dir: Option<&Path>,
    (title, accept): (&str, &str),
) -> Result<FileDialogResult, String> {
    // A helper cannot reuse the window's inherited connection.
    if !named_display() {
        return Err(NO_PORTAL.into());
    }
    let mut command = if let Some(dir) = dir {
        let mut cmd = Command::new(OPENER);
        cmd.arg("open").arg(dir).stdout(Stdio::null());
        cmd
    } else {
        let mut cmd = Command::new(CHOOSER);
        cmd.args(["--file-selection", "--title", title, "--ok-label", accept])
            .stdout(Stdio::piped());
        cmd
    };
    // Keep only the desktop context required by the OS helper. In particular,
    // never forward a runtime token, publisher credential or build setting.
    command.env_clear().env("PATH", "/usr/bin:/bin");
    for name in [
        "HOME",
        "USER",
        "LANG",
        "LANGUAGE",
        "LC_ALL",
        "LC_CTYPE",
        "LC_MESSAGES",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_RUNTIME_DIR",
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_TYPE",
        "XDG_DATA_HOME",
        "XDG_DATA_DIRS",
        "XDG_CONFIG_HOME",
        "XDG_CONFIG_DIRS",
    ] {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }
    let mut tool = Tool(
        command
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| NO_PORTAL)?,
    );
    let status = loop {
        if let Some(status) = tool.0.try_wait().map_err(|_| NO_PORTAL)? {
            break status;
        }
        sleep(Duration::from_millis(50)).await;
    };
    if dir.is_none() && status.code() == Some(1) {
        return Ok(FileDialogResult::Cancelled);
    }
    if !status.success() {
        return Err("desktop operation failed".into());
    }
    if dir.is_some() {
        return Ok(FileDialogResult::Opened);
    }
    use std::io::Read;
    let mut selection = String::new();
    tool.0
        .stdout
        .take()
        .ok_or(NO_PORTAL)?
        .take(4098)
        .read_to_string(&mut selection)
        .map_err(|_| NO_PORTAL)?;
    let filename = selection
        .strip_suffix('\n')
        .ok_or("invalid file selection")?;
    if filename.chars().any(char::is_control) || !Path::new(filename).is_absolute() {
        return Err("invalid file selection".into());
    }
    Ok(FileDialogResult::Selected(PathBuf::from(filename)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherited_display_is_observed_before_libwayland_consumes_the_socket() {
        let inherited = OnceLock::new();
        assert!(socket_only(&inherited, false, || Some("7".into())));
        assert!(socket_only(&inherited, false, || None));

        let named = OnceLock::new();
        assert!(!socket_only(&named, true, || Some("7".into())));
        assert!(!socket_only(&named, false, || Some("7".into())));
    }

    #[test]
    fn distinguish_gtk_cancel_from_unfinished_or_denied_requests() {
        use ashpd::{Error, PortalError};
        let private = "private provider details";
        for error in [
            Error::Response(ResponseError::Cancelled),
            Error::Portal(PortalError::Cancelled(private.into())),
        ] {
            assert!(matches!(
                portal_failure(&error, false),
                Ok(FileDialogResult::Cancelled)
            ));
        }
        for error in [
            Error::Response(ResponseError::Other),
            Error::Portal(PortalError::WindowDestroyed(private.into())),
        ] {
            for (folder, expected) in [(false, "No file selected"), (true, "Folder not opened")] {
                let message = portal_failure(&error, folder).unwrap_err();
                assert!(message.starts_with(expected) && !message.contains(private));
            }
        }
        let denied = Error::Portal(PortalError::NotAllowed(private.into()));
        let message = portal_failure(&denied, false).unwrap_err();
        assert!(message.contains("denied") && !message.contains(private));
        assert!(portal_failure(&Error::NoResponse, false)
            .unwrap_err()
            .contains("failed"));
    }

    #[test]
    fn selected_files_exclude_intermediate_links_devices_pipes_and_aliases() {
        use rustix::fs::{mkfifoat, Mode, CWD};
        use std::{fs, os::unix::fs::symlink};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let folder = root.join("source files");
        let plain = folder.join("你好.txt");
        fs::create_dir(&folder).unwrap();
        fs::write(&plain, "text").unwrap();
        assert_eq!(open_selected(&plain).unwrap().metadata().unwrap().len(), 4);
        assert!(checked_open(&folder, true).is_ok());
        assert!(open_selected(&folder).is_err());
        symlink(&folder, root.join("alias")).unwrap();
        symlink(&plain, root.join("link.txt")).unwrap();
        let pipe = root.join("pipe.txt");
        mkfifoat(CWD, &pipe, Mode::RUSR | Mode::WUSR).unwrap();
        for invalid in [
            PathBuf::from("relative.txt"),
            PathBuf::from("/dev/null"),
            root.join("alias/你好.txt"),
            root.join("link.txt"),
            pipe,
            folder.join("../source files/你好.txt"),
        ] {
            assert!(open_selected(&invalid).is_err(), "{invalid:?}");
        }
        assert!(checked_open(&root.join("alias"), true).is_err());
        fs::hard_link(&plain, root.join("copy.txt")).unwrap();
        assert!(open_selected(&plain).is_err());
        assert!(open_selected(&root.join("copy.txt")).is_err());
    }

    #[test]
    fn only_a_local_file_can_leave_the_picker() {
        assert_eq!(
            local_path("file:///tmp/A%20B.txt").unwrap(),
            Path::new("/tmp/A B.txt")
        );
        for uri in [
            "https://example.org/a",
            "file://example.org/a",
            "file:///a#b",
            "file:///a?b",
            "file:///tmp/%00.txt",
            "relative.txt",
        ] {
            assert!(local_path(uri).is_err(), "{uri}");
        }
    }
}
