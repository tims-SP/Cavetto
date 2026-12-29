//! Private, unindexed staging for a verified first install.
use super::digest;
use std::{fs, io, path::Path};
use tempfile::TempDir;

pub(super) struct Stage {
    temp: TempDir,
    #[cfg(target_os = "linux")]
    directory: same_file::Handle,
    #[cfg(target_os = "linux")]
    archive: Option<same_file::Handle>,
}

fn staging_dir(system: &Path, prefix: &str) -> io::Result<TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        // TempDir otherwise inherits the process umask and may fail private().
        builder.permissions(fs::Permissions::from_mode(0o700));
        // A failed ownership check must never recursively remove a replacement.
        builder.disable_cleanup(true);
    }
    builder.tempdir_in(system)
}

impl Stage {
    pub(super) fn prepare(
        system: &Path,
        app: &str,
        publisher: &str,
        digest_hex: &str,
        artifact: &[u8],
    ) -> io::Result<Self> {
        let key = digest(&serde_json::to_vec(&(app, publisher, digest_hex))?);
        #[cfg(target_os = "linux")]
        let prefix = linux::prepare(system, &key, artifact)?;
        #[cfg(not(target_os = "linux"))]
        let prefix = {
            let _ = (key, artifact);
            ".install-".to_string()
        };
        let temp = staging_dir(system, &prefix)?;
        #[cfg(target_os = "linux")]
        let directory = linux::directory_handle(temp.path())?;
        Ok(Self {
            temp,
            #[cfg(target_os = "linux")]
            directory,
            #[cfg(target_os = "linux")]
            archive: None,
        })
    }

    pub(super) fn path(&self) -> &Path {
        self.temp.path()
    }

    pub(super) fn write_archive(&mut self, archive: &Path, artifact: &[u8]) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            self.check_directory()?;
            self.archive = Some(linux::write_owned_fragment(
                &mut self.temp,
                archive,
                artifact,
            )?);
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        super::publish(self.path(), archive, artifact)
    }

    pub(super) fn move_to(
        mut self,
        destination: &Path,
        release: &super::Revision,
        record: &[u8],
    ) -> io::Result<()> {
        use std::io::Write;
        #[cfg(target_os = "linux")]
        self.check_directory()?;
        // The directory rename commits both files. Never replace an entry
        // or run cleanup on an unindexed first installation.
        let path = self.path().join("record.json");
        #[cfg(target_os = "linux")]
        let mut file = linux::create(self.directory.as_file(), "record.json")?;
        #[cfg(not(target_os = "linux"))]
        let mut file = fs::File::create_new(&path)?;
        file.write_all(record)?;
        file.sync_all()?;
        #[cfg(target_os = "linux")]
        let selection = same_file::Handle::from_file(file)?;
        #[cfg(not(target_os = "linux"))]
        drop(file);
        super::sync_dir(self.path())?;
        release.verify(self.path()).map_err(io::Error::other)?;
        let entries = fs::read_dir(self.path())?
            .take(3)
            .collect::<io::Result<Vec<_>>>()?;
        if entries.len() != 2
            || crate::app::read_bounded(&path, record.len()).map_err(io::Error::other)? != record
        {
            return Err(io::Error::other("unexpected first install contents"));
        }
        #[cfg(target_os = "linux")]
        {
            self.check_directory()?;
            let dir = self.directory.as_file();
            let live = linux::file_handle(dir, &release.archive_name())?;
            if self.archive.as_ref() != Some(&live)
                || selection != linux::file_handle(dir, "record.json")?
            {
                return Err(io::Error::other("staged selection changed"));
            }
        }
        rename_new(self.path(), destination)?;
        self.temp.disable_cleanup(true);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn check_directory(&self) -> io::Result<()> {
        if linux::directory_handle(self.path())? != self.directory {
            return Err(io::Error::other(
                "first install staging directory was replaced",
            ));
        }
        Ok(())
    }
}

// Publishing a verified first install must not replace a directory that
// appeared while the application was being staged.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    // Reject an occupied entry (including a dangling link) before relying
    // on the platform's directory rename semantics.
    match fs::symlink_metadata(to) {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::rename(from, to),
        Err(e) => Err(e),
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::install::sync_dir;
    use rustix::fs::{self as at, AtFlags, Mode, OFlags, RenameFlags};
    use std::{
        ffi::OsStr,
        fs::{File, Metadata},
        io::{Read, Write},
        os::unix::fs::MetadataExt,
        path::PathBuf,
        time::UNIX_EPOCH,
    };

    const PREFIX: &str = ".install-write-v1-";
    const OWNER: &str = ".owner";
    const PENDING: &str = ".pending";
    const ID_BYTES: usize = 32;
    const KEY_BYTES: usize = 64;
    const OWNER_BYTES: usize = KEY_BYTES + 4 * ID_BYTES;

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    struct Identity([u8; ID_BYTES]);

    impl Identity {
        fn read(meta: &Metadata) -> Option<Self> {
            let birth = meta.created().ok()?.duration_since(UNIX_EPOCH).ok()?;
            let mut bytes = [0; ID_BYTES];
            let fields = [
                meta.dev(),
                meta.ino(),
                birth.as_secs(),
                u64::from(birth.subsec_nanos()),
            ];
            for (out, field) in bytes.chunks_exact_mut(8).zip(fields) {
                out.copy_from_slice(&field.to_le_bytes());
            }
            Some(Self(bytes))
        }
    }

    fn ownership(key: &str, ids: [Identity; 4]) -> [u8; OWNER_BYTES] {
        let mut bytes = [0; OWNER_BYTES];
        bytes[..KEY_BYTES].copy_from_slice(key.as_bytes());
        for (out, id) in bytes[KEY_BYTES..].chunks_exact_mut(ID_BYTES).zip(ids) {
            out.copy_from_slice(&id.0);
        }
        bytes
    }

    fn private(meta: &Metadata, uid: u32) -> bool {
        meta.uid() == uid && meta.mode() & 0o077 == 0
    }

    fn single_file(meta: &Metadata, uid: u32) -> bool {
        meta.is_file() && private(meta, uid) && meta.nlink() == 1
    }

    fn open_dir(path: &Path) -> io::Result<File> {
        Ok(File::from(at::open(
            path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?))
    }

    pub(super) fn directory_handle(path: &Path) -> io::Result<same_file::Handle> {
        let dir = open_dir(path)?;
        if dir.metadata()?.mode() & 0o077 != 0 {
            return Err(io::Error::other("staging directory is not private"));
        }
        same_file::Handle::from_file(dir)
    }

    fn open_file(parent: &File, name: &str, flags: OFlags) -> io::Result<File> {
        Ok(File::from(at::openat(
            parent,
            name,
            flags | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?))
    }

    pub(super) fn file_handle(dir: &File, name: &str) -> io::Result<same_file::Handle> {
        let file = open_file(dir, name, OFlags::PATH)?;
        if !single_file(&file.metadata()?, dir.metadata()?.uid()) {
            return Err(io::Error::other("invalid staged file"));
        }
        same_file::Handle::from_file(file)
    }

    fn named_id(parent: &File, name: &str, uid: u32) -> Option<Identity> {
        let meta = open_file(parent, name, OFlags::PATH)
            .ok()?
            .metadata()
            .ok()?;
        single_file(&meta, uid)
            .then(|| Identity::read(&meta))
            .flatten()
    }

    fn key_from_name(name: &OsStr) -> Option<&str> {
        let key = name.to_str()?.strip_prefix(PREFIX)?.get(..KEY_BYTES)?;
        key.bytes().all(|b| b.is_ascii_hexdigit()).then_some(key)
    }

    pub(super) fn create(parent: &File, name: &str) -> io::Result<File> {
        Ok(File::from(at::openat(
            parent,
            name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )?))
    }

    fn prefix_matches(file: &mut File, original: &[u8]) -> Option<()> {
        let meta = file.metadata().ok()?;
        let len = usize::try_from(meta.len()).ok()?;
        // A complete archive may be a ready stage. Only a truncated package
        // from a dead writer is retired here.
        if len >= original.len() {
            return None;
        }
        let mut buffer = [0; 8192];
        for part in original[..len].chunks(buffer.len()) {
            file.read_exact(&mut buffer[..part.len()]).ok()?;
            if buffer[..part.len()] != *part {
                return None;
            }
        }
        let after = file.metadata().ok()?;
        (after.len() == meta.len() && after.modified().ok() == meta.modified().ok()).then_some(())
    }

    struct Fragment {
        dir: File,
        marker: Identity,
        pending: Identity,
        uid: u32,
        directory: Identity,
    }

    impl Fragment {
        fn inspect(system: &File, path: &Path, key: &str, artifact: &[u8]) -> Option<Self> {
            let system_meta = system.metadata().ok()?;
            let dir = open_dir(path).ok()?;
            let dir_meta = dir.metadata().ok()?;
            let uid = system_meta.uid();
            if !private(&dir_meta, uid) {
                return None;
            }
            for entry in fs::read_dir(path).ok()? {
                let name = entry.ok()?.file_name();
                if name != PENDING && name != OWNER {
                    return None;
                }
            }
            let mut pending_fd = open_file(&dir, PENDING, OFlags::RDONLY).ok()?;
            let owner_fd = open_file(&dir, OWNER, OFlags::RDONLY).ok()?;
            let pending_meta = pending_fd.metadata().ok()?;
            let owner_meta = owner_fd.metadata().ok()?;
            if !single_file(&pending_meta, uid) || !single_file(&owner_meta, uid) {
                return None;
            }
            let directory = Identity::read(&dir_meta)?;
            let marker = Identity::read(&owner_meta)?;
            let pending = Identity::read(&pending_meta)?;
            let expected = ownership(
                key,
                [Identity::read(&system_meta)?, directory, marker, pending],
            );
            let mut bytes = Vec::new();
            owner_fd
                .take((OWNER_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes != expected {
                return None;
            }
            prefix_matches(&mut pending_fd, artifact)?;
            Some(Self {
                dir,
                marker,
                pending,
                uid,
                directory,
            })
        }

        fn retire(self, system: &File, path: &Path, key: &str, artifact: &[u8]) -> io::Result<()> {
            // All publishers of this profile hold the same store lease.
            // Recheck at disposal, using the opened parent to avoid acting
            // through a directory that was replaced after inspection.
            let Some(now) = Self::inspect(system, path, key, artifact) else {
                return Ok(());
            };
            if now.directory != self.directory
                || now.marker != self.marker
                || now.pending != self.pending
            {
                return Ok(());
            }
            if named_id(&self.dir, PENDING, self.uid) != Some(self.pending)
                || named_id(&self.dir, OWNER, self.uid) != Some(self.marker)
            {
                return Ok(());
            }
            at::unlinkat(&self.dir, PENDING, AtFlags::empty())?;
            if named_id(&self.dir, OWNER, self.uid) != Some(self.marker) {
                return Ok(());
            }
            at::unlinkat(&self.dir, OWNER, AtFlags::empty())?;
            // Only remove an empty directory and only at its original name.
            let current = path.symlink_metadata()?;
            if current.is_dir() && Identity::read(&current) == Some(self.directory) {
                at::unlinkat(
                    system,
                    path.file_name().expect("staging name"),
                    AtFlags::REMOVEDIR,
                )?;
                system.sync_all()?;
            }
            Ok(())
        }
    }

    pub(super) fn prepare(system: &Path, key: &str, artifact: &[u8]) -> io::Result<String> {
        let prefix = format!("{PREFIX}{key}-");
        let system_fd = open_dir(system)?;
        for entry in fs::read_dir(system)? {
            let entry = entry?;
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(&prefix))
            {
                let path = entry.path();
                if let Some(fragment) = Fragment::inspect(&system_fd, &path, key, artifact) {
                    fragment.retire(&system_fd, &path, key, artifact)?;
                }
            }
        }
        Ok(prefix)
    }

    struct Writer {
        path: PathBuf,
        dir: File,
        pending: File,
        uid: u32,
        directory_id: Identity,
        pending_id: Identity,
        marker_id: Identity,
    }

    impl Writer {
        fn begin(temp: &mut TempDir) -> io::Result<Option<Self>> {
            temp.disable_cleanup(true);
            let path = temp.path().to_path_buf();
            let system = path.parent().expect("system parent");
            let Some(key) = path.file_name().and_then(key_from_name) else {
                return Ok(None);
            };
            let system_meta = open_dir(system)?.metadata()?;
            let dir = open_dir(&path)?;
            let dir_meta = dir.metadata()?;
            let (Some(system_id), Some(directory_id)) =
                (Identity::read(&system_meta), Identity::read(&dir_meta))
            else {
                return Ok(None);
            };
            let uid = system_meta.uid();
            if !private(&dir_meta, uid) {
                return Ok(None);
            }

            let pending = create(&dir, PENDING)?;
            let mut marker = create(&dir, OWNER)?;
            let not_proven = || io::Error::other("could not identify first install staging files");
            let pending_id = Identity::read(&pending.metadata()?).ok_or_else(not_proven)?;
            let marker_id = Identity::read(&marker.metadata()?).ok_or_else(not_proven)?;
            marker.write_all(&ownership(
                key,
                [system_id, directory_id, marker_id, pending_id],
            ))?;
            marker.sync_all()?;
            dir.sync_all()?;
            sync_dir(system)?;
            Ok(Some(Self {
                path,
                dir,
                pending,
                uid,
                directory_id,
                pending_id,
                marker_id,
            }))
        }

        fn finish(mut self, archive: &Path, artifact: &[u8]) -> io::Result<same_file::Handle> {
            self.pending.write_all(artifact)?;
            self.pending.sync_all()?;
            if named_id(&self.dir, PENDING, self.uid) != Some(self.pending_id)
                || named_id(&self.dir, OWNER, self.uid) != Some(self.marker_id)
                || Identity::read(&self.path.symlink_metadata()?) != Some(self.directory_id)
            {
                return Err(io::Error::other("first install staging was replaced"));
            }
            at::renameat_with(
                &self.dir,
                PENDING,
                &self.dir,
                archive.file_name().expect("archive name"),
                RenameFlags::NOREPLACE,
            )?;
            if named_id(&self.dir, OWNER, self.uid) != Some(self.marker_id) {
                return Err(io::Error::other(
                    "first install ownership record was replaced",
                ));
            }
            at::unlinkat(&self.dir, OWNER, AtFlags::empty())?;
            self.dir.sync_all()?;
            same_file::Handle::from_file(self.pending)
        }
    }

    pub(super) fn write_owned_fragment(
        temp: &mut TempDir,
        archive: &Path,
        artifact: &[u8],
    ) -> io::Result<same_file::Handle> {
        // A new stage has no previous transaction whose entries we may replace.
        if fs::read_dir(temp.path())?.next().transpose()?.is_some() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if let Some(writer) = Writer::begin(temp)? {
            return writer.finish(archive, artifact);
        }
        // Without stable identity, never reclaim or replace a name. The stage
        // stays outside the index until move_to publishes the complete directory.
        let dir = open_dir(temp.path())?;
        let mut file = create(
            &dir,
            archive
                .file_name()
                .and_then(OsStr::to_str)
                .ok_or(io::ErrorKind::InvalidInput)?,
        )?;
        file.write_all(artifact)?;
        file.sync_all()?;
        dir.sync_all()?;
        same_file::Handle::from_file(file)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const ARCHIVE: &[u8] = b"exact verified bytes from the same release";

        #[test]
        fn first_install_creates_an_owner_only_staging_directory() -> io::Result<()> {
            let system = tempfile::tempdir()?;
            let stage = Stage::prepare(system.path(), "app", "publisher", "digest", ARCHIVE)?;
            let metadata = fs::metadata(stage.path())?;
            assert_eq!(metadata.mode() & 0o777, 0o700);
            assert_eq!(metadata.uid(), fs::metadata(system.path())?.uid());
            Ok(())
        }

        fn partial(system: &Path, key: &str) -> io::Result<PathBuf> {
            let prefix = prepare(system, key, ARCHIVE)?;
            let mut dir = staging_dir(system, &prefix)?;
            let mut writer = Writer::begin(&mut dir)?.ok_or_else(|| {
                io::Error::other("expected a private stage with stable file identities")
            })?;
            writer.pending.write_all(&ARCHIVE[..15])?;
            writer.pending.sync_all()?;
            Ok(dir.path().to_path_buf())
        }

        #[test]
        fn first_write_refuses_unproven_entries() -> io::Result<()> {
            let system = tempfile::tempdir()?;
            for name in [PENDING, OWNER, "release.bin", "neighbor"] {
                let mut stage =
                    Stage::prepare(system.path(), "app", "publisher", "digest", ARCHIVE)?;
                let archive = stage.path().join("release.bin");
                let existing = stage.path().join(name);
                fs::write(&existing, ARCHIVE)?;
                let original = same_file::Handle::from_path(&existing)?;
                let error = stage.write_archive(&archive, ARCHIVE).unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
                assert_eq!(fs::read(&existing)?, ARCHIVE);
                assert_eq!(same_file::Handle::from_path(&existing)?, original);
                assert_eq!(fs::read_dir(stage.path())?.count(), 1);
            }
            Ok(())
        }

        #[test]
        fn first_write_keeps_unmarked_partial_on_retry() -> io::Result<()> {
            let system = tempfile::tempdir()?;
            let start = || Stage::prepare(system.path(), "app", "publisher", "digest", ARCHIVE);
            let abandoned = start()?;
            let pending = abandoned.path().join(PENDING);
            fs::write(&pending, &ARCHIVE[..15])?;
            let original = same_file::Handle::from_path(&pending)?;
            drop(abandoned);

            let mut next = start()?;
            let archive = next.path().join("release.bin");
            next.write_archive(&archive, ARCHIVE)?;
            assert_eq!(fs::read(archive)?, ARCHIVE);
            assert_eq!(fs::read(&pending)?, &ARCHIVE[..15]);
            assert_eq!(same_file::Handle::from_path(&pending)?, original);
            Ok(())
        }

        #[test]
        fn retry_reclaims_only_the_same_owned_partial() -> io::Result<()> {
            let system = tempfile::tempdir()?;
            let root = system.path();
            let key = digest(b"original app, publisher and package");
            let foreign_key = digest(b"same app, different publisher and package");
            let first = partial(root, &key)?;
            let other = partial(root, &foreign_key)?;
            let unknown = root.join(".install-historical");
            fs::create_dir(&unknown)?;
            fs::write(unknown.join(PENDING), &ARCHIVE[..15])?;

            let second = partial(root, &key)?;
            assert!(!first.try_exists()?);
            assert!(second.join(PENDING).is_file());
            prepare(root, &key, ARCHIVE)?;
            assert!(!second.try_exists()?);
            assert_eq!(fs::read(unknown.join(PENDING))?, &ARCHIVE[..15]);
            assert_eq!(fs::read(other.join(PENDING))?, &ARCHIVE[..15]);
            Ok(())
        }

        #[test]
        fn disposal_keeps_same_content_replacement_after_inspection() -> io::Result<()> {
            let system = tempfile::tempdir()?;
            let root = system.path();
            let key = digest(b"original app, publisher and package");
            let path = partial(root, &key)?;
            let system_fd = open_dir(root)?;
            let fragment = Fragment::inspect(&system_fd, &path, &key, ARCHIVE).unwrap();
            let current = path.join(PENDING);
            let original = root.join("verified-first-writer");
            fs::rename(&current, &original)?;
            fs::copy(&original, &current)?;
            let replacement = same_file::Handle::from_path(&current)?;
            assert_ne!(replacement, same_file::Handle::from_path(&original)?);

            fragment.retire(&system_fd, &path, &key, ARCHIVE)?;
            assert_eq!(fs::read(&current)?, &ARCHIVE[..15]);
            assert_eq!(same_file::Handle::from_path(&current)?, replacement);
            assert!(path.join(OWNER).is_file());
            Ok(())
        }

        #[test]
        fn preparation_failure_preserves_an_unknown_file() -> io::Result<()> {
            let system = tempfile::tempdir()?;
            let root = system.path();
            let key = digest(b"original app, publisher and package");
            let prefix = prepare(root, &key, ARCHIVE)?;
            let mut dir = staging_dir(root, &prefix)?;
            let unknown = dir.path().join(PENDING);
            fs::write(&unknown, b"unknown file")?;
            let error = match Writer::begin(&mut dir) {
                Err(error) => error,
                Ok(_) => panic!("unexpectedly accepted an existing file"),
            };
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            drop(dir);
            assert_eq!(fs::read(unknown)?, b"unknown file");
            Ok(())
        }

        #[test]
        fn complete_ready_file_and_existing_destination_are_kept() -> io::Result<()> {
            let system = tempfile::tempdir()?;
            let root = system.path();
            let key = digest(b"original app, publisher and package");
            let prefix = prepare(root, &key, ARCHIVE)?;
            let mut dir = staging_dir(root, &prefix)?;
            let mut writer = Writer::begin(&mut dir)?.unwrap();
            writer.pending.write_all(ARCHIVE)?;
            writer.pending.sync_all()?;
            let pending = dir.path().join(PENDING);
            let ready = root.join("existing");
            fs::write(&ready, ARCHIVE)?;
            assert_eq!(
                rename_new(&pending, &ready).unwrap_err().kind(),
                io::ErrorKind::AlreadyExists
            );

            prepare(root, &key, ARCHIVE)?;
            assert_eq!(fs::read(pending)?, ARCHIVE);
            assert_eq!(fs::read(ready)?, ARCHIVE);
            Ok(())
        }
    }
}
