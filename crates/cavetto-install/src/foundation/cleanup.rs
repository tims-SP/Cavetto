//! Reclaim host-owned files only. Neither an uninstall nor its retry may
//! descend into Cavetto Home or follow a redirected profile directory.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const PRIVATE_DIRS: [&str; 5] = ["system", "sandboxes", "app_storage", "cache", "artifacts"];
const DATABASE_FILES: [&str; 4] = [
    "evidence.sqlite",
    "evidence.sqlite-wal",
    "evidence.sqlite-shm",
    "evidence.sqlite-journal",
];

fn directory(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected a private directory, not a link or file",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn grant_file(name: &str, epoch: u64) -> bool {
    let grant = name.strip_suffix(".revoking").unwrap_or(name);
    if grant == "grants.json" {
        return true;
    }
    let Some(number) = grant
        .strip_prefix("grants-")
        .and_then(|value| value.strip_suffix(".json"))
    else {
        return false;
    };
    number
        .parse::<u64>()
        .is_ok_and(|value| value > 0 && value <= epoch && number == value.to_string())
}

#[derive(Default)]
pub(super) struct Deletion {
    files: Vec<PathBuf>,
    directories: Vec<PathBuf>,
}

impl Deletion {
    /// Validate the profile before retiring the selected release. A later I/O
    /// error leaves the deletion intent committed and retryable on disk.
    pub(super) fn inspect(root: &Path, id: &str, epoch: u64) -> io::Result<Self> {
        let mut plan = Self::default();
        let data = root.join("data");
        let profile = data.join(id);
        if !directory(&data)? || !directory(&profile)? {
            return Ok(plan);
        }
        for name in PRIVATE_DIRS {
            let path = profile.join(name);
            if directory(&path)? {
                plan.directories.push(path);
            }
        }
        for entry in fs::read_dir(&profile)? {
            let entry = entry?;
            let name = entry.file_name();
            if name
                .to_str()
                .is_some_and(|s| DATABASE_FILES.contains(&s) || grant_file(s, epoch))
            {
                plan.add_file(entry.path())?;
            }
        }

        // Before the three-space migration, only these two private files
        // lived alongside Documents/Archive. Never recursively delete any
        // Home entry, even if a directory happens to be called "cache".
        let apps = profile.join("apps");
        let home = apps.join("foundation");
        if directory(&apps)? && directory(&home)? {
            for name in ["board.json", "last-save.json"] {
                plan.add_file(home.join(name))?;
            }
        }
        Ok(plan)
    }

    fn add_file(&mut self, path: PathBuf) -> io::Result<()> {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => self.files.push(path),
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "expected a private regular file",
                ))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }

    pub(super) fn reclaim(self) -> io::Result<(u64, u64)> {
        let mut bytes = 0u64;
        let mut count = 0u64;
        for path in &self.files {
            let meta = fs::symlink_metadata(path)?;
            fs::remove_file(path)?;
            bytes = bytes.saturating_add(meta.len());
            count = count.saturating_add(1);
        }
        for path in &self.directories {
            let mut pending = vec![path.clone()];
            while let Some(dir) = pending.pop() {
                for entry in fs::read_dir(dir)? {
                    let entry = entry?;
                    let meta = entry.metadata()?;
                    if meta.is_dir() {
                        pending.push(entry.path());
                    } else if meta.is_file() {
                        bytes = bytes.saturating_add(meta.len());
                        count = count.saturating_add(1);
                    }
                }
            }
            fs::remove_dir_all(path)?;
        }
        // Persist the directory changes before clearing deletion_pending.
        #[cfg(unix)]
        for parent in self
            .files
            .iter()
            .chain(&self.directories)
            .filter_map(|path| path.parent())
            .collect::<std::collections::BTreeSet<_>>()
        {
            fs::File::open(parent)?.sync_all()?;
        }
        Ok((bytes, count))
    }
}
