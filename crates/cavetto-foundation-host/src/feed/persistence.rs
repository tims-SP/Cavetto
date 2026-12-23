//! Durable source selection for the Linux Reader. A prepared selection is
//! separate from the source published to Reader and Board.
use super::{sha256_hex, storage, CHANGED, FILE, STORAGE};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::MetadataExt,
    path::Path,
};
use tempfile::NamedTempFile;

const JOURNAL: &str = "reader-feed-selection.json";
const JOURNAL_LIMIT: u64 = storage::LIMIT * 4 + 512;
pub(super) const READ: &str = "Cannot read your saved feed. Check Reader storage access.";
const UNREADABLE: &str =
    "Cannot verify the last feed selection. Check Reader storage before choosing another file.";
pub(super) const PENDING: &str =
    "Could not confirm saving this feed. Reader kept the previous source. Select the file again to retry recovery.";
const RESTORED: &str =
    "Could not confirm saving this feed. The previous source was restored. Select the file again to retry.";
const CONFLICT: &str =
    "The saved feed changed during recovery. Reader preserved the changed file and kept the previous source.";
const CLEANUP: &str =
    "The feed was saved. Its recovery record remains. Reader will check it when reopened.";
const REVIEW: &str =
    "The saved source still has a recovery record. Check the current source before selecting another file.";

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    original: Option<Vec<u8>>,
    original_digest: Option<String>,
    replacement: String,
    replacement_file: (u64, u64),
    committed: bool,
}

impl Selection {
    fn new(original: Option<&[u8]>, replacement: &[u8], replacement_file: (u64, u64)) -> Self {
        Self {
            original: original.map(<[u8]>::to_vec),
            original_digest: original.map(sha256_hex),
            replacement: sha256_hex(replacement),
            replacement_file,
            committed: false,
        }
    }

    fn valid(&self) -> bool {
        self.original
            .as_ref()
            .is_none_or(|bytes| bytes.len() as u64 <= storage::LIMIT)
            && self.original.as_deref().map(sha256_hex) == self.original_digest
            && self.replacement.len() == 64
            && self.replacement.bytes().all(|b| b.is_ascii_hexdigit())
    }
}

enum WriteError {
    Before(&'static str),
    After,
}

pub(super) struct FeedFile<'a> {
    dir: &'a Path,
    sync: &'a dyn Fn(&Path) -> io::Result<()>,
}

impl<'a> FeedFile<'a> {
    pub(super) fn new(dir: &'a Path) -> Self {
        Self {
            dir,
            sync: &sync_directory,
        }
    }

    fn selection(&self) -> Result<Option<Selection>, &'static str> {
        let Some(bytes) =
            storage::read_index(&self.dir.join(JOURNAL), JOURNAL_LIMIT).map_err(|_| UNREADABLE)?
        else {
            return Ok(None);
        };
        let selection: Selection = serde_json::from_slice(&bytes).map_err(|_| UNREADABLE)?;
        if selection.valid() {
            Ok(Some(selection))
        } else {
            Err(UNREADABLE)
        }
    }

    fn primary(&self) -> Result<Option<Vec<u8>>, &'static str> {
        storage::read_index(&self.dir.join(FILE), storage::LIMIT).map_err(|_| READ)
    }

    pub(super) fn load(&self) -> Result<(Option<Vec<u8>>, Option<&'static str>), &'static str> {
        let Some(selection) = self.selection()? else {
            return self.primary().map(|bytes| (bytes, None));
        };
        let current = self.primary();
        if selection.committed
            && current
                .as_ref()
                .is_ok_and(|bytes| self.matches_replacement(&selection, bytes.as_deref()))
        {
            return current.map(|bytes| (bytes, Some(REVIEW)));
        }
        let notice = match current {
            Ok(bytes)
                if bytes != selection.original
                    && !self.matches_replacement(&selection, bytes.as_deref()) =>
            {
                CONFLICT
            }
            _ => PENDING,
        };
        Ok((selection.original, Some(notice)))
    }

    // Called only on an explicit selection. Startup can use the verified
    // previous bytes without rewriting the main file or retrying a candidate.
    pub(super) fn prepare(&self) -> Result<Option<Vec<u8>>, &'static str> {
        if let Some(selection) = self.selection()? {
            let current = self.primary().map_err(|_| PENDING)?;
            if selection.committed && self.matches_replacement(&selection, current.as_deref()) {
                (self.sync)(self.dir).map_err(|_| PENDING)?;
            } else {
                self.rollback(&selection)?;
            }
            self.clear(&selection)?;
        }
        self.primary().map_err(|_| STORAGE)
    }

    pub(super) fn replace(
        &self,
        original: Option<&[u8]>,
        bytes: &[u8],
    ) -> Result<Option<&'static str>, &'static str> {
        let candidate = self.stage(bytes).map_err(|_| STORAGE)?;
        let metadata = candidate.as_file().metadata().map_err(|_| STORAGE)?;
        let prepared = Selection::new(original, bytes, file_identity(&metadata));
        self.record(&prepared, None).map_err(|error| match error {
            WriteError::Before(message) => message,
            WriteError::After => STORAGE,
        })?;
        match self.persist(FILE, candidate, original.is_none(), || {
            self.current_is(original)
        }) {
            Ok(()) => {}
            Err(WriteError::Before(error)) => {
                self.current_is(original)?;
                self.clear(&prepared)?;
                return Err(error);
            }
            Err(WriteError::After) => return Err(self.abort(&prepared)),
        }

        let committed = Selection {
            committed: true,
            ..prepared.clone()
        };
        let candidate_is_current = || {
            self.primary()
                .is_ok_and(|current| self.matches_replacement(&prepared, current.as_deref()))
        };
        if !candidate_is_current()
            || self.record(&committed, Some(&prepared)).is_err()
            || !candidate_is_current()
        {
            return Err(self.abort(&prepared));
        }

        // A committed journal is safe on cold open, including when cleanup
        // fails or a crash brings back the journal after removal.
        Ok(self.clear(&committed).err().map(|_| CLEANUP))
    }

    fn abort(&self, prepared: &Selection) -> &'static str {
        let Ok(Some(record)) = self.selection() else {
            return PENDING;
        };
        let committed = Selection {
            committed: true,
            ..prepared.clone()
        };
        if &record != prepared && record != committed {
            return CONFLICT;
        }

        // The committed marker itself may have been replaced before its
        // directory sync failed. Reinstate Prepared before fixing the XML.
        let marker = if record.committed {
            match self.record(prepared, Some(&record)) {
                Ok(()) | Err(WriteError::After) => prepared,
                Err(WriteError::Before(CONFLICT)) => return CONFLICT,
                Err(WriteError::Before(_)) => &record,
            }
        } else {
            prepared
        };
        match self.rollback(prepared) {
            Ok(()) => match self.clear(marker) {
                Ok(()) => RESTORED,
                Err(error) => error,
            },
            Err(error) => error,
        }
    }

    fn rollback(&self, selection: &Selection) -> Result<(), &'static str> {
        let current = self.primary().map_err(|_| PENDING)?;
        if current == selection.original {
            return (self.sync)(self.dir).map_err(|_| PENDING);
        }
        if !self.matches_replacement(selection, current.as_deref()) {
            return Err(CONFLICT);
        }
        let check = || {
            self.current_is(current.as_deref())?;
            if self.matches_replacement(selection, current.as_deref()) {
                Ok(())
            } else {
                Err(CONFLICT)
            }
        };
        if let Some(original) = &selection.original {
            self.write(FILE, original, false, check)
                .map_err(|error| match error {
                    WriteError::Before(CONFLICT) => CONFLICT,
                    _ => PENDING,
                })
        } else {
            check()?;
            fs::remove_file(self.dir.join(FILE)).map_err(|_| PENDING)?;
            (self.sync)(self.dir).map_err(|_| PENDING)
        }
    }

    fn matches_replacement(&self, selection: &Selection, bytes: Option<&[u8]>) -> bool {
        bytes.is_some_and(|bytes| sha256_hex(bytes) == selection.replacement)
            && fs::symlink_metadata(self.dir.join(FILE)).is_ok_and(|metadata| {
                metadata.is_file() && file_identity(&metadata) == selection.replacement_file
            })
    }

    fn current_is(&self, expected: Option<&[u8]>) -> Result<(), &'static str> {
        if self.primary().map_err(|_| STORAGE)?.as_deref() == expected {
            Ok(())
        } else {
            Err(CONFLICT)
        }
    }

    fn clear(&self, expected: &Selection) -> Result<(), &'static str> {
        if self.selection()?.as_ref() != Some(expected) {
            return Err(CONFLICT);
        }
        fs::remove_file(self.dir.join(JOURNAL)).map_err(|_| PENDING)
    }

    fn record(&self, next: &Selection, expected: Option<&Selection>) -> Result<(), WriteError> {
        let bytes = serde_json::to_vec(next).map_err(|_| WriteError::Before(STORAGE))?;
        self.write(JOURNAL, &bytes, expected.is_none(), || {
            if self.selection()?.as_ref() == expected {
                Ok(())
            } else {
                Err(CONFLICT)
            }
        })
    }

    fn write(
        &self,
        name: &str,
        bytes: &[u8],
        create_only: bool,
        check: impl FnOnce() -> Result<(), &'static str>,
    ) -> Result<(), WriteError> {
        self.persist(name, self.stage(bytes)?, create_only, check)
    }

    fn stage(&self, bytes: &[u8]) -> Result<NamedTempFile, WriteError> {
        let mut tmp = NamedTempFile::new_in(self.dir).map_err(|_| WriteError::Before(STORAGE))?;
        tmp.write_all(bytes)
            .map_err(|_| WriteError::Before(STORAGE))?;
        tmp.as_file()
            .sync_all()
            .map_err(|_| WriteError::Before(STORAGE))?;
        Ok(tmp)
    }

    fn persist(
        &self,
        name: &str,
        tmp: NamedTempFile,
        create_only: bool,
        check: impl FnOnce() -> Result<(), &'static str>,
    ) -> Result<(), WriteError> {
        check().map_err(WriteError::Before)?;
        let path = self.dir.join(name);
        let replaced = if create_only {
            tmp.persist_noclobber(path)
        } else {
            tmp.persist(path)
        };
        replaced.map_err(|error| {
            if create_only && error.error.kind() == io::ErrorKind::AlreadyExists {
                WriteError::Before(CONFLICT)
            } else {
                WriteError::Before(STORAGE)
            }
        })?;
        (self.sync)(self.dir).map_err(|_| WriteError::After)
    }
}

fn file_identity(metadata: &fs::Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}

fn sync_directory(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const ORIGINAL: &[u8] = b"<rss><channel><item><title>Original</title></item></channel></rss>";
    const NEXT: &[u8] = b"<rss><channel><item><title>Next</title></item></channel></rss>";
    const EXTERNAL: &[u8] = b"<feed><entry><title>External</title></entry></feed>";

    #[test]
    fn directory_sync_failure_after_replacement_preserves_source_and_allows_retry() {
        let fixture = tempfile::tempdir().unwrap();
        let dir = fixture.path();
        let main = dir.join(FILE);
        fs::write(&main, ORIGINAL).unwrap();
        let failed = Cell::new(false);
        let sync = |dir: &Path| {
            if fs::read(&main)? == NEXT && !failed.replace(true) {
                return Err(io::Error::other("directory sync failed after replacement"));
            }
            sync_directory(dir)
        };
        let store = FeedFile { dir, sync: &sync };

        assert_eq!(store.replace(Some(ORIGINAL), NEXT), Err(RESTORED));
        assert!(failed.get());
        assert_eq!(fs::read(&main).unwrap(), ORIGINAL);
        assert_eq!(
            FeedFile::new(dir).load().unwrap().0.as_deref(),
            Some(ORIGINAL)
        );

        let original = FeedFile::new(dir).prepare().unwrap();
        assert_eq!(
            FeedFile::new(dir).replace(original.as_deref(), NEXT),
            Ok(None)
        );
        assert_eq!(
            FeedFile::new(dir).load().unwrap(),
            (Some(NEXT.to_vec()), None)
        );
    }

    #[test]
    fn directory_sync_failure_during_preparation_does_not_replace_the_source() {
        let fixture = tempfile::tempdir().unwrap();
        let dir = fixture.path();
        let main = dir.join(FILE);
        fs::write(&main, ORIGINAL).unwrap();
        let fail = |_: &Path| Err(io::Error::other("selection record sync failed"));
        let store = FeedFile { dir, sync: &fail };
        assert_eq!(store.replace(Some(ORIGINAL), NEXT), Err(STORAGE));
        assert_eq!(fs::read(&main).unwrap(), ORIGINAL);
        assert_eq!(
            FeedFile::new(dir).load().unwrap().0.as_deref(),
            Some(ORIGINAL)
        );
    }

    #[test]
    fn interrupted_recovery_never_replaces_an_external_edit() {
        for external in [EXTERNAL, NEXT] {
            let fixture = tempfile::tempdir().unwrap();
            let dir = fixture.path();
            let main = dir.join(FILE);
            fs::write(&main, ORIGINAL).unwrap();
            let sync = |dir: &Path| {
                if fs::read(&main)? == NEXT {
                    let mut other = NamedTempFile::new_in(dir)?;
                    other.write_all(external)?;
                    other.persist(&main)?;
                    return Err(io::Error::other(
                        "directory sync failed during external edit",
                    ));
                }
                sync_directory(dir)
            };
            let store = FeedFile { dir, sync: &sync };
            assert_eq!(store.replace(Some(ORIGINAL), NEXT), Err(CONFLICT));
            let reopened = FeedFile::new(dir);
            assert_eq!(
                reopened.load().unwrap(),
                (Some(ORIGINAL.to_vec()), Some(CONFLICT))
            );
            assert_eq!(reopened.prepare(), Err(CONFLICT));
            assert_eq!(fs::read(&main).unwrap(), external);
            assert!(dir.join(JOURNAL).is_file());
        }
    }

    #[test]
    fn an_unconfirmed_commit_marker_is_rolled_back() {
        let fixture = tempfile::tempdir().unwrap();
        let dir = fixture.path();
        let main = dir.join(FILE);
        fs::write(&main, ORIGINAL).unwrap();
        let failed = Cell::new(false);
        let sync = |dir: &Path| {
            if FeedFile::new(dir)
                .selection()
                .unwrap()
                .is_some_and(|s| s.committed)
                && !failed.replace(true)
            {
                return Err(io::Error::other("commit marker sync failed"));
            }
            sync_directory(dir)
        };
        let store = FeedFile { dir, sync: &sync };
        assert_eq!(store.replace(Some(ORIGINAL), NEXT), Err(RESTORED));
        assert!(failed.get());
        assert_eq!(fs::read(&main).unwrap(), ORIGINAL);
        assert_eq!(
            FeedFile::new(dir).load().unwrap(),
            (Some(ORIGINAL.to_vec()), None)
        );
    }
}
