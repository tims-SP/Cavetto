//! Keep directory descriptors alive across both validation and publication.
use rustix::fs::{self, AtFlags, Mode, OFlags};
use std::{
    fs::File,
    io::{self, Write},
    os::unix::fs::MetadataExt,
    path::{Component, Path},
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) struct Directory(File);

const SAFE: OFlags = OFlags::CLOEXEC.union(OFlags::NOFOLLOW);
const DIR: OFlags = SAFE.union(OFlags::RDONLY).union(OFlags::DIRECTORY);

impl Directory {
    pub fn open(path: &Path) -> io::Result<Self> {
        let root = Self(fs::open("/", DIR, Mode::empty())?.into());
        root.child(path.strip_prefix("/").map_err(io::Error::other)?)
    }

    pub fn child(&self, path: &Path) -> io::Result<Self> {
        let mut dir = fs::openat(&self.0, ".", DIR, Mode::empty())?;
        for part in path.components() {
            match part {
                Component::CurDir => {}
                Component::Normal(next) => dir = fs::openat(&dir, next, DIR, Mode::empty())?,
                _ => return Err(super::invalid("Invalid relative directory")),
            }
        }
        Ok(Self(dir.into()))
    }

    pub fn file(&self, name: &str) -> io::Result<File> {
        let flags = SAFE | OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY;
        let file = File::from(fs::openat(&self.0, name, flags, Mode::empty())?);
        let meta = file.metadata()?;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(super::invalid("Expected a regular file without links"));
        }
        Ok(file)
    }

    pub fn publish(
        &self,
        name: &str,
        bytes: &[u8],
        replace: bool,
        check: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        // Each writer gets its own open file description. Dropping it releases
        // the advisory lock, even on early error or a failed conditional write.
        let dir = self.child(Path::new(""))?.0;
        dir.try_lock().map_err(io::Error::from)?;
        let (tmp, mut file) = stage(&dir)?;
        let result = (|| -> io::Result<()> {
            file.write_all(bytes)?;
            file.sync_all()?;
            check()?;
            let opened = file.metadata()?;
            let current = self.file(&tmp)?.metadata()?;
            if opened.nlink() != 1 || opened.ino() != current.ino() || opened.dev() != current.dev()
            {
                return Err(super::invalid("Staged file changed before publication"));
            }
            if replace {
                fs::renameat(&dir, &tmp, &dir, name)?;
            } else {
                create(&dir, &tmp, name)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            let _ = fs::unlinkat(&dir, &tmp, AtFlags::empty());
            return Err(error);
        }
        dir.sync_all()
    }
}

fn stage(dir: &File) -> io::Result<(String, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let flags = SAFE | OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY;
    for _ in 0..64 {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = format!(".cavetto-publish-{}-{id}", std::process::id());
        match fs::openat(dir, &tmp, flags, Mode::RUSR | Mode::WUSR) {
            Ok(file) => return Ok((tmp, file.into())),
            Err(rustix::io::Errno::EXIST) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn create(dir: &File, tmp: &str, name: &str) -> io::Result<()> {
    fs::renameat_with(dir, tmp, dir, name, fs::RenameFlags::NOREPLACE)?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn create(dir: &File, tmp: &str, name: &str) -> io::Result<()> {
    fs::linkat(dir, tmp, dir, name, AtFlags::empty())?;
    fs::unlinkat(dir, tmp, AtFlags::empty())?;
    Ok(())
}
