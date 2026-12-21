//! Spec: docs/specs/capability-and-platform.md (CTR-PLATFORM-NATIVE-API).
//! A fixed system chooser on a cancellable worker. The app supplies no command,
//! path or prompt. Only the host receives a selection, never a standing grant.
use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(600);
const MAX_RESPONSE: u64 = 4096;

#[cfg(target_os = "macos")]
fn helper(folder: bool) -> Option<PathBuf> {
    let path = if folder {
        "/usr/bin/open"
    } else {
        "/usr/bin/osascript"
    };
    Some(PathBuf::from(path))
}

#[cfg(windows)]
fn helper(_: bool) -> Option<PathBuf> {
    let root = PathBuf::from(env::var_os("SystemRoot")?);
    root.is_absolute()
        .then(|| root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
}

pub(crate) fn configured(folder: bool) -> bool {
    helper(folder).is_some_and(|p| p.is_file())
}

#[cfg(target_os = "macos")]
fn configure(command: &mut Command, title: &str, folder: Option<&Path>) {
    const CHOOSE: &str = r#"on run argv
        try
            set chosenFile to choose file with prompt (item 1 of argv)
            return POSIX path of chosenFile
        on error number -128
            return ""
        end try
    end run"#;
    command.env("PATH", "/usr/bin:/bin");
    for name in ["HOME", "USER", "LANG", "TMPDIR"] {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }
    if let Some(dir) = folder {
        command.arg(dir);
    } else {
        command.args(["-e", CHOOSE, title]);
    }
}

#[cfg(windows)]
fn configure(command: &mut Command, title: &str, folder: Option<&Path>) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CHOOSE: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
$dialog = New-Object System.Windows.Forms.OpenFileDialog
try {
    $dialog.Title = $env:CAVETTO_DIALOG_TITLE
    $dialog.Multiselect = $false
    $dialog.DereferenceLinks = $false
    $dialog.CheckFileExists = $true
    $dialog.RestoreDirectory = $true
    if ($dialog.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
        $bytes = [Text.Encoding]::UTF8.GetBytes($dialog.FileName)
        if ($bytes.Length -gt 4095) { throw 'Long selection' }
        [Console]::OpenStandardOutput().Write($bytes, 0, $bytes.Length)
    }
} finally { $dialog.Dispose() }
"#;
    const REVEAL: &str = r#"
$ErrorActionPreference = 'Stop'
$folder = $env:CAVETTO_HOME_DIRECTORY
if (![IO.Directory]::Exists($folder)) { throw 'Missing library directory' }
$info = New-Object System.Diagnostics.ProcessStartInfo
$info.FileName = $folder
$info.UseShellExecute = $true
$info.Verb = 'open'
[void][Diagnostics.Process]::Start($info)
"#;
    for key in [
        "SystemRoot",
        "WINDIR",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
    ] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    command.creation_flags(CREATE_NO_WINDOW).args([
        "-NoProfile",
        "-STA",
        "-NonInteractive",
        "-Command",
    ]);
    if let Some(dir) = folder {
        command.env("CAVETTO_HOME_DIRECTORY", dir).arg(REVEAL);
    } else {
        command.env("CAVETTO_DIALOG_TITLE", title).arg(CHOOSE);
    }
}

struct Prompt(Child);

impl Drop for Prompt {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            // The child may finish between try_wait and kill. Always reap it.
            if self.0.kill().is_ok() {
                drop(self.0.wait());
            } else {
                drop(self.0.try_wait());
            }
        }
    }
}

pub(crate) fn run(
    title: &str,
    folder: Option<&Path>,
    mut cancelled: impl FnMut() -> bool,
) -> io::Result<Option<PathBuf>> {
    if cancelled() {
        return Ok(None);
    }
    let tool = helper(folder.is_some()).ok_or(io::ErrorKind::NotFound)?;
    let mut command = Command::new(&tool);
    command
        .env_clear()
        .current_dir(tool.parent().ok_or(io::ErrorKind::NotFound)?)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    configure(&mut command, title, folder);
    let mut child = Prompt(command.spawn()?);
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if cancelled() {
            return Ok(None);
        }
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if let Some(status) = child.0.try_wait()? {
            if !status.success() {
                return Err(io::ErrorKind::Other.into());
            }
            break;
        }
        thread::sleep(Duration::from_millis(40));
    }
    if let Some(dir) = folder {
        return Ok(Some(dir.to_owned()));
    }
    let mut response = String::new();
    child
        .0
        .stdout
        .take()
        .ok_or(io::ErrorKind::BrokenPipe)?
        .take(MAX_RESPONSE + 1)
        .read_to_string(&mut response)?;
    selection(&response)
}

fn selection(response: &str) -> io::Result<Option<PathBuf>> {
    let text = if cfg!(target_os = "macos") {
        response.strip_suffix('\n').unwrap_or(response)
    } else {
        response
    };
    if text.is_empty() {
        return Ok(None);
    }
    if text.chars().any(char::is_control) || response.len() > MAX_RESPONSE as usize {
        return Err(io::ErrorKind::InvalidData.into());
    }
    local_path(Path::new(text)).map(Some)
}

fn local_path(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            || path.components().any(|part| {
                matches!(part, Component::Normal(name)
                if name.as_encoded_bytes().contains(&b':'))
            })
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    let canonical = path.canonicalize()?;
    if canonical != path {
        #[cfg(windows)]
        if canonical
            .to_str()
            .and_then(|s| s.strip_prefix(r"\\?\"))
            .map(Path::new)
            == Some(path)
        {
            return Ok(canonical);
        }
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(canonical)
}

#[cfg(target_os = "macos")]
pub(crate) fn open_selected(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let path = local_path(path)?;
    let before = path.symlink_metadata()?;
    if !before.is_file() || before.nlink() != 1 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    let after = file.metadata()?;
    if !after.is_file()
        || after.nlink() != 1
        || after.ino() != before.ino()
        || after.dev() != before.dev()
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

#[cfg(windows)]
pub(crate) fn open_selected(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const REPARSE_POINT: u32 = 0x400;
    let path = local_path(path)?;
    // Pin the intermediate directories without delete sharing and reject
    // junctions before using the selected regular file.
    let mut handles = Vec::new();
    for dir in path
        .ancestors()
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let handle = OpenOptions::new()
            .access_mode(0)
            .share_mode(3)
            .custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS)
            .open(dir)?;
        let metadata = handle.metadata()?;
        if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        handles.push(handle);
    }
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(&path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.file_attributes() & REPARSE_POINT != 0
        || !winapi_util::file::typ(&file)?.is_disk()
        || winapi_util::file::information(&file)?.number_of_links() != 1
        || local_path(&path)? != path
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_request_never_invokes_a_system_handler() {
        for folder in [None, Some(Path::new("not a directory"))] {
            assert_eq!(run("Cavetto", folder, || true).unwrap(), None);
        }
    }

    #[test]
    fn prompt_is_data_and_never_part_of_the_script() {
        let mut command = Command::new("unused");
        let label = "Open one document for example.reader";
        configure(&mut command, label, None);
        assert!(command
            .get_args()
            .all(|arg| arg == label || !arg.to_string_lossy().contains(label)));
        #[cfg(windows)]
        assert!(command
            .get_envs()
            .any(|(key, value)| key == "CAVETTO_DIALOG_TITLE" && value == Some(label.as_ref())));
        #[cfg(target_os = "macos")]
        assert_eq!(command.get_args().last(), Some(label.as_ref()));
    }

    #[test]
    fn reject_non_selections_and_multiple_results() {
        assert_eq!(selection("").unwrap(), None);
        for text in ["relative.xml", "bad\nname", "bad\0name", "first\nsecond"] {
            assert!(selection(text).is_err());
        }
    }

    #[cfg(windows)]
    #[test]
    fn refuse_non_local_or_alternate_data_streams_before_opening() {
        for path in [
            r"\\server\share\test.xml",
            r"\\.\pipe\Cavetto",
            r"C:\home\file:alternate.xml",
        ] {
            assert_eq!(
                local_path(Path::new(path)).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn path_with_spaces_and_unicode_is_bound_to_one_regular_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().canonicalize().unwrap().join("订阅 源.xml");
        std::fs::write(&path, b"<feed/>").unwrap();
        let result = selection(path.to_str().unwrap()).unwrap().unwrap();
        assert_eq!(result, path);
        assert_eq!(open_selected(&result).unwrap().metadata().unwrap().len(), 7);
        assert!(open_selected(path.parent().unwrap()).is_err());
        std::fs::hard_link(&path, path.with_file_name("alias")).unwrap();
        assert!(open_selected(&result).is_err());
    }
}
