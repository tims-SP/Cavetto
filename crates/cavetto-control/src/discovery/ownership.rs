//! Retire only the exact, unchanged file published by this server.
//! Keep the creation handle alive so that its file ID cannot be recycled.
use super::{parent, publish_file, SEQUENCE};
use std::{
    fs::{self, File},
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

pub(super) struct Record {
    pub(super) path: PathBuf,
    file: File,
    directory: File,
    bytes: Vec<u8>,
}

#[cfg(unix)]
fn same(file: &File, path: &Path, directory: bool) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let held = file.metadata()?;
    let now = path.symlink_metadata()?;
    #[cfg(target_os = "linux")]
    if !directory && now.uid() != fs::metadata("/proc/self")?.uid() {
        return Ok(false);
    }
    Ok(held.dev() == now.dev()
        && held.ino() == now.ino()
        && if directory {
            now.is_dir()
        } else {
            now.is_file() && now.nlink() == 1 && now.mode() & 0o077 == 0
        })
}

#[cfg(windows)]
fn open_directory(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    };
    File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(windows)]
fn same_handle(file: &File, current: &File, directory: bool) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_REPARSE_POINT,
    };
    fn info(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
        let mut data = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the borrowed handle stays open and the output is writable
        // for this synchronous call. Only use the result on success.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut data) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(data)
    }
    let a = info(file)?;
    let b = info(current)?;
    Ok(b.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
        && (b.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) == directory
        && (directory || b.nNumberOfLinks == 1)
        && a.dwVolumeSerialNumber == b.dwVolumeSerialNumber
        && a.nFileIndexHigh == b.nFileIndexHigh
        && a.nFileIndexLow == b.nFileIndexLow)
}

#[cfg(windows)]
fn open_record(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(windows)]
fn same(file: &File, path: &Path, directory: bool) -> io::Result<bool> {
    let current = if directory {
        open_directory(path)?
    } else {
        open_record(path)?
    };
    same_handle(file, &current, directory)
}

// A Windows consumer need not grant write sharing. Bind a read-only handle
// to the staged object before the name becomes visible to that consumer.
pub(super) fn retain(file: File, _path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        let reader = open_record(_path)?;
        if !same_handle(&file, &reader, false)? {
            return Err(io::Error::other("control publication changed"));
        }
        Ok(reader)
    }
    #[cfg(not(windows))]
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
fn same(_: &File, _: &Path, _: bool) -> io::Result<bool> {
    Ok(false)
}

impl Record {
    pub(super) fn publish(path: PathBuf, bytes: Vec<u8>) -> io::Result<Self> {
        #[cfg(not(unix))]
        super::ensure_directory(parent(&path))?;
        #[cfg(windows)]
        let directory = open_directory(parent(&path))?;
        #[cfg(not(windows))]
        let directory = File::open(parent(&path))?;
        let file = publish_file(&path, &bytes, true)?
            .ok_or_else(|| io::Error::other("missing control publication handle"))?;
        Ok(Self {
            path,
            file,
            directory,
            bytes,
        })
    }

    fn owns(&self, path: &Path) -> bool {
        same(&self.directory, parent(&self.path), true).unwrap_or(false)
            && same(&self.file, path, false).unwrap_or(false)
    }

    fn unchanged(&self) -> io::Result<bool> {
        let mut reader = &self.file;
        reader.rewind()?;
        let mut bytes = Vec::with_capacity(self.bytes.len());
        reader
            .take(self.bytes.len() as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(bytes == self.bytes)
    }

    pub(super) fn retire(self) -> io::Result<()> {
        if !self.owns(&self.path) || !self.unchanged()? {
            return Ok(());
        }
        // As in Registry, check the object actually moved before unlinking.
        // A replacement in the rename window must not be deleted or restored
        // over another publisher. Never recursively remove the staging area.
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = parent(&self.path).join(format!(".cavetto-retire-{}-{seq}", std::process::id()));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700).create(&dir)?;
        }
        #[cfg(not(unix))]
        builder.create(&dir)?;
        let result = self.take_down(&dir.join("record"));
        result.and(fs::remove_dir(dir))
    }

    fn take_down(self, staged: &Path) -> io::Result<()> {
        if !self.owns(&self.path) {
            return Ok(());
        }
        fs::rename(&self.path, staged)?;
        if !self.owns(staged) || !self.unchanged()? {
            if !same(&self.directory, parent(&self.path), true)?
                || !staged.symlink_metadata()?.is_file()
            {
                return Err(io::Error::other("control publication changed"));
            }
            fs::hard_link(staged, &self.path)?;
        }
        drop(self.file);
        fs::remove_file(staged)
    }
}
