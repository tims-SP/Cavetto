//! Spec: docs/product/features/FTR-ECO-003-article-save.md.
//! One private external intent per Files sandbox. A receipt identifies
//! a particular publication. It cannot grant access or initiate a retry.
use crate::storage;
use cavetto_core::tasks::{SaveError, Status};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Arc,
};

const INDEX: &str = ".files-remote-intent.json";
const LOCK: &str = ".files-remote-intent.lock";
const LIMIT: u64 = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Outcome {
    Pending,
    Unknown,
    Saved,
    Conflict,
    Cancelled,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    version: u8,
    collection: String,
    sha256: String,
    bytes: usize,
    outcome: Outcome,
}

#[derive(Clone, Debug)]
pub(super) struct Record {
    pub(super) collection: String,
    pub(super) sha256: String,
    pub(super) bytes: usize,
    pub(super) outcome: Outcome,
    // Keep the inode alive even after replacement so it cannot be reused.
    file: Arc<File>,
}

pub(super) struct Journal {
    root: PathBuf,
    lease: Lease,
    intent: Intent,
    current: Option<Arc<File>>,
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn validate(intent: &Intent) -> io::Result<()> {
    if intent.version != 1
        || !digest(&intent.collection)
        || !digest(&intent.sha256)
        || !(1..=storage::ARTICLE_LIMIT).contains(&intent.bytes)
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn same_file(left: &File, right: &File) -> io::Result<bool> {
    let a = left.metadata()?;
    let b = right.metadata()?;
    Ok(a.dev() == b.dev() && a.ino() == b.ino() && a.nlink() == 1 && b.nlink() == 1)
}

pub(super) struct Lease {
    directory: File,
    lock: File,
}

impl Drop for Lease {
    fn drop(&mut self) {
        // A concurrent fork can keep the open file description alive until exec.
        // Release its lock here even if this is not the last descriptor.
        while let Err(error) = self.lock.unlock() {
            if error.kind() != io::ErrorKind::Interrupted {
                // File::drop still closes our descriptor if explicit unlock fails.
                break;
            }
        }
    }
}

fn check_lease(root: &Path, lease: &Lease) -> io::Result<()> {
    let original = lease.directory.metadata()?;
    let actual = fs::symlink_metadata(root)?;
    if !actual.is_dir() || original.dev() != actual.dev() || original.ino() != actual.ino() {
        return Err(io::Error::other("remote journal directory changed"));
    }
    let current = storage::open_regular(&root.join(LOCK), 0, true)?;
    if !same_file(&lease.lock, &current)? {
        return Err(io::Error::other("remote journal lease changed"));
    }
    Ok(())
}

pub(super) fn acquire(root: &Path) -> io::Result<Lease> {
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let directory = File::open(root)?;
    let path = root.join(LOCK);
    let lock = match File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            storage::open_regular(&path, 0, true)?
        }
        Err(error) => return Err(error),
    };
    lock.try_lock().map_err(io::Error::from)?;
    let lease = Lease { directory, lock };
    check_lease(root, &lease)?;
    Ok(lease)
}

fn read_intent(path: &Path) -> io::Result<Option<(Intent, File)>> {
    let file = match storage::open_regular(path, LIMIT, true) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut data = Vec::new();
    (&file).take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let intent: Intent = serde_json::from_slice(&data)?;
    validate(&intent)?;
    // The original inode can survive a rename with one link. Check the
    // name again after reading, even for an identical replacement.
    if !same_file(&file, &storage::open_regular(path, LIMIT, true)?)? {
        return Err(io::Error::other("remote journal changed during read"));
    }
    Ok(Some((intent, file)))
}

fn commit(
    root: &Path,
    lease: &Lease,
    intent: &Intent,
    previous: Option<(&Intent, &File)>,
) -> io::Result<File> {
    validate(intent)?;
    let path = root.join(INDEX);
    let data = serde_json::to_vec(intent)?;
    let published = storage::write_private_checked_file(&path, &data, || {
        check_lease(root, lease)?;
        storage::check_index(&path, LIMIT)?;
        match (previous, read_intent(&path)?) {
            (None, None) => Ok(()),
            (Some((expected, file)), Some((actual, current)))
                if expected == &actual && same_file(file, &current)? =>
            {
                Ok(())
            }
            _ => Err(io::Error::other("remote journal changed")),
        }
    })?;
    check_lease(root, lease)?;
    match read_intent(&path)? {
        Some((actual, file)) if actual == *intent && same_file(&published, &file)? => Ok(published),
        _ => Err(io::Error::other("remote journal commit unavailable")),
    }
}

impl Journal {
    pub(super) fn begin(
        root: &Path,
        collection: String,
        sha256: String,
        bytes: usize,
    ) -> Result<Self, SaveError> {
        let intent = Intent {
            version: 1,
            collection,
            sha256,
            bytes,
            outcome: Outcome::Pending,
        };
        validate(&intent).map_err(|_| SaveError::Io)?;
        let lease = acquire(root).map_err(|_| SaveError::Io)?;
        let previous = read_intent(&root.join(INDEX)).map_err(|_| SaveError::Io)?;
        let pending = commit(
            root,
            &lease,
            &intent,
            previous.as_ref().map(|(row, file)| (row, file)),
        )
        .map_err(|_| SaveError::Io)?;
        Ok(Self {
            root: root.to_owned(),
            lease,
            intent,
            current: Some(Arc::new(pending)),
        })
    }

    fn matches_current(&self) -> io::Result<bool> {
        check_lease(&self.root, &self.lease)?;
        let Some((actual, file)) = read_intent(&self.root.join(INDEX))? else {
            return Ok(false);
        };
        let Some(current) = &self.current else {
            return Ok(false);
        };
        Ok(actual == self.intent && same_file(&file, current)?)
    }

    // Called immediately before each request with the original lease held.
    pub(super) fn is_current(&self) -> bool {
        self.intent.outcome == Outcome::Pending && self.matches_current().unwrap_or(false)
    }

    pub(super) fn record(&self) -> Option<Record> {
        if self.intent.outcome == Outcome::Pending || !self.matches_current().ok()? {
            return None;
        }
        Some(Record::new(self.intent.clone(), self.current.clone()?))
    }

    pub(super) fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
        if self.intent.outcome != Outcome::Pending {
            return Err(SaveError::UnknownOutcome);
        }
        let mut terminal = self.intent.clone();
        terminal.outcome = match status {
            Status::ExternalSucceeded(receipt)
                if receipt.bytes == self.intent.bytes as u64
                    && receipt.sha256 == self.intent.sha256 =>
            {
                Outcome::Saved
            }
            Status::Failed(SaveError::Conflict) => Outcome::Conflict,
            Status::Cancelled => Outcome::Cancelled,
            _ => Outcome::Unknown,
        };
        // Consume the attempt even on failure. A later matching file
        // cannot retroactively prove that this terminal commit succeeded.
        let pending = self.current.take().ok_or(SaveError::UnknownOutcome)?;
        let file = commit(
            &self.root,
            &self.lease,
            &terminal,
            Some((&self.intent, pending.as_ref())),
        )
        .map_err(|_| SaveError::UnknownOutcome)?;
        self.intent = terminal;
        self.current = Some(Arc::new(file));
        if matches!(status, Status::ExternalSucceeded(_)) && self.intent.outcome != Outcome::Saved {
            return Err(SaveError::UnknownOutcome);
        }
        Ok(())
    }
}

impl Record {
    fn new(intent: Intent, file: Arc<File>) -> Self {
        Self {
            collection: intent.collection,
            sha256: intent.sha256,
            bytes: intent.bytes,
            outcome: intent.outcome,
            file,
        }
    }
}

pub(super) fn latest(root: &Path, collection: &str) -> Option<Record> {
    if !digest(collection) {
        return None;
    }
    let lease = acquire(root).ok()?;
    latest_locked(root, collection, &lease)
}

fn latest_locked(root: &Path, collection: &str, lease: &Lease) -> Option<Record> {
    let (intent, file) = read_intent(&root.join(INDEX)).ok()??;
    if intent.collection != collection
        || matches!(intent.outcome, Outcome::Conflict | Outcome::Cancelled)
    {
        return None;
    }
    check_lease(root, lease).ok()?;
    Some(Record::new(intent, Arc::new(file)))
}

pub(super) fn is_current(root: &Path, record: &Record) -> io::Result<bool> {
    let lease = acquire(root)?;
    Ok(matches_locked(root, record, &lease))
}

pub(super) fn matches_locked(root: &Path, record: &Record, lease: &Lease) -> bool {
    let Some(current) = latest_locked(root, &record.collection, lease) else {
        return false;
    };
    current.sha256 == record.sha256
        && current.bytes == record.bytes
        && current.outcome == record.outcome
        && same_file(&current.file, &record.file).unwrap_or(false)
}

#[cfg(test)]
mod tests;
