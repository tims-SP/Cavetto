//! Type-only Reader subscription lifecycle exercised before the Reader message
//! and installed Gateway contracts are connected. No state here grants network access.

use super::super::{storage, Feed, Subject, READER};
use crate::APPS;
use cavetto_host_feeds::directory::{Directory, Subscription};
use std::{collections::BTreeMap, io, sync::Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Token(u64);

impl Token {
    fn issue() -> Option<Self> {
        static NEXT: Mutex<u64> = Mutex::new(1);
        let mut next = NEXT.lock().ok()?;
        let id = *next;
        *next = id.checked_add(1)?;
        Some(Self(id))
    }
}

// The Host resolves the opaque key against its current, verified directory.
// The caller of a completion check supplies a fresh binding, never the one
// retained inside the old request. Replaced directory entries get a new revision.
#[derive(Clone, PartialEq, Eq)]
struct SourceBinding {
    reader: Subject,
    source_id: String,
    catalog_revision: u64,
    entry: Subscription,
}

impl SourceBinding {
    fn resolve(
        feed: &Feed,
        reader: &Subject,
        directory: &Directory,
        source_id: &str,
        url: &str,
        catalog_revision: u64,
    ) -> Option<Self> {
        if feed.session_only() || reader.app() != APPS[READER] || !reader.is_live() || source_id.is_empty() {
            return None;
        }
        directory.cache().ok()?;
        let entry = directory.entries.iter().find(|entry| entry.url == url)?;
        Some(Self {
            reader: reader.clone(),
            source_id: source_id.into(),
            catalog_revision,
            entry: entry.clone(),
        })
    }
}

struct Lifecycle {
    reader: Subject,
    review: Option<(Token, SourceBinding)>,
    approved: BTreeMap<String, Approval>,
}

struct Approval {
    binding: SourceBinding,
    pending: Option<Refresh>,
}

struct Refresh {
    request: Token,
    base_revision: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
enum Finished {
    Stale,
    Retained,
    Committed { revision: u64 },
}

impl Lifecycle {
    fn new(reader: &Subject) -> Self {
        Self {
            reader: reader.clone(),
            review: None,
            approved: BTreeMap::new(),
        }
    }

    fn belongs_to_reader(&self, source: &SourceBinding) -> bool {
        self.reader == source.reader && self.reader.is_live()
    }

    fn review(&mut self, source: &SourceBinding) -> Option<Token> {
        if !self.belongs_to_reader(source) {
            return None;
        }
        let id = Token::issue()?;
        self.review = Some((id, source.clone()));
        Some(id)
    }

    fn confirm(&mut self, source: &SourceBinding, review: Token) -> bool {
        if !self.belongs_to_reader(source)
            || !self.review.as_ref().is_some_and(|(id, binding)| *id == review && binding == source)
        {
            return false;
        }
        self.review = None;
        self.approved.insert(source.source_id.clone(), Approval {
            binding: source.clone(),
            pending: None,
        });
        true
    }

    fn permit(&mut self, current: &SourceBinding) -> Option<&mut Approval> {
        if !self.belongs_to_reader(current) {
            return None;
        }
        self.approved.get_mut(&current.source_id)
            .filter(|approval| &approval.binding == current)
    }

    fn revoke(&mut self, current: &SourceBinding) {
        if self.review.as_ref().is_some_and(|(_, source)| source == current) {
            self.review = None;
        }
        if self.permit(current).is_some() {
            self.approved.remove(&current.source_id);
        }
    }

    fn start(&mut self, current: &SourceBinding, base_revision: Option<u64>) -> Option<Token> {
        let approval = self.permit(current)?;
        let request = Token::issue()?;
        approval.pending = Some(Refresh { request, base_revision });
        Some(request)
    }

    fn take(&mut self, current: &SourceBinding, request: Token) -> Option<Refresh> {
        let approval = self.permit(current)?;
        if approval.pending.as_ref()?.request != request {
            return None;
        }
        approval.pending.take()
    }

    fn cancel(&mut self, current: &SourceBinding, request: Token) -> bool {
        self.take(current, request).is_some()
    }

    // Invoked only on the native owner thread after a correlated parser reply.
    // The callback is the version-checked write boundary. Failed/cancelled or
    // stale responses cannot reach it and a consumed request cannot retry it.
    fn finish(
        &mut self,
        current: &SourceBinding,
        request: Token,
        saved_revision: Option<u64>,
        parsed: Option<&[u8]>,
        commit: impl FnOnce(u64, &[u8]) -> io::Result<()>,
    ) -> io::Result<Finished> {
        let Some(pending) = self.take(current, request) else {
            return Ok(Finished::Stale);
        };
        if pending.base_revision != saved_revision {
            return Ok(Finished::Stale);
        }
        let Some(parsed) = parsed else {
            return Ok(Finished::Retained);
        };
        let revision = saved_revision.unwrap_or(0).checked_add(1)
            .ok_or_else(|| io::Error::other("subscription revision exhausted"))?;
        commit(revision, parsed)?;
        Ok(Finished::Committed { revision })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{activate_core_app, install_bundled, Core, StorageSpaces};
    use std::{fs, path::Path};

    const A: &str = "https://feeds.example.org/a";
    const B: &str = "https://feeds.example.org/b";
    const REPLACED: &str = "https://feeds.example.org/replaced";

    fn open_reader(spaces: StorageSpaces) -> Result<(Core, Subject), String> {
        let mut core = Core::open_spaces(spaces)?;
        install_bundled(&mut core, APPS[READER])?;
        let reader = activate_core_app(&mut core, APPS[READER])?;
        Ok((core, reader))
    }

    fn directory(urls: &[&str]) -> Directory {
        Directory {
            version: 1,
            entries: urls.iter().map(|url| Subscription {
                url: (*url).into(),
                title: "Same caption".into(),
                folder: String::new(),
            }).collect(),
        }
    }

    fn bind(reader: &Subject, key: &str, url: &str, revision: u64) -> SourceBinding {
        SourceBinding::resolve(
            &Feed::new(true), reader, &directory(&[A, B, REPLACED]), key, url, revision,
        ).unwrap()
    }

    fn approve(lifecycle: &mut Lifecycle, source: &SourceBinding) {
        let review = lifecycle.review(source).unwrap();
        assert!(lifecycle.confirm(source, review));
        assert!(!lifecycle.confirm(source, review));
    }

    fn no_write(_: u64, _: &[u8]) -> io::Result<()> {
        panic!("unexpected subscription storage write")
    }

    #[test]
    fn approval_is_limited_to_the_reader_and_current_registered_source() -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let (mut core, reader) = open_reader(StorageSpaces::unified(dir.path()))?;
        let a = bind(&reader, "a", A, 1);
        let changed = bind(&reader, "a", REPLACED, 2);
        let mut state = Lifecycle::new(&reader);

        assert!(SourceBinding::resolve(&Feed::new(false), &reader, &directory(&[A]), "a", A, 1).is_none());
        assert!(SourceBinding::resolve(&Feed::new(true), &reader, &directory(&[A]), "b", B, 1).is_none());
        assert!(state.start(&a, None).is_none());
        let review = state.review(&a).unwrap();
        assert!(state.start(&a, None).is_none());
        assert!(!state.confirm(&changed, review));
        state.revoke(&a);
        assert!(!state.confirm(&a, review));

        approve(&mut state, &a);
        let request = state.start(&a, None).unwrap();
        assert_eq!(state.finish(&changed, request, None, Some(b"late"), no_write).unwrap(), Finished::Stale);
        let reloaded = core.reload(&reader, |_| Ok(()))?;
        assert_ne!(reader.generation(), reloaded.generation());
        let current = bind(&reloaded, "a", A, 1);
        assert!(state.review(&current).is_none());
        assert!(state.start(&current, None).is_none());
        assert_eq!(state.finish(&a, request, None, Some(b"late"), no_write).unwrap(), Finished::Stale);
        Ok(())
    }

    #[test]
    fn revoke_reapprove_and_cancel_never_release_superseded_results() -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let (_core, reader) = open_reader(StorageSpaces::unified(dir.path()))?;
        let a = bind(&reader, "a", A, 1);
        let b = bind(&reader, "b", B, 1);
        let mut state = Lifecycle::new(&reader);
        approve(&mut state, &a);
        approve(&mut state, &b);
        let old_a = state.start(&a, Some(8)).unwrap();
        let pending_b = state.start(&b, None).unwrap();

        state.revoke(&a);
        assert!(state.start(&a, Some(8)).is_none());
        approve(&mut state, &a);
        let cancelled = state.start(&a, Some(8)).unwrap();
        assert!(!state.cancel(&a, old_a));
        assert!(state.cancel(&a, cancelled));
        let superseded = state.start(&a, Some(8)).unwrap();
        let current = state.start(&a, Some(8)).unwrap();
        for old in [old_a, cancelled, superseded] {
            assert_eq!(state.finish(&a, old, Some(8), Some(b"late"), no_write).unwrap(), Finished::Stale);
            assert_eq!(state.finish(&a, old, Some(8), None, no_write).unwrap(), Finished::Stale);
        }
        assert_eq!(state.finish(&a, current, Some(8), None, no_write).unwrap(), Finished::Retained);
        assert_eq!(
            state.finish(&b, pending_b, None, Some(b"neighbor"), |revision, bytes| {
                assert_eq!((revision, bytes), (1, &b"neighbor"[..]));
                Ok(())
            }).unwrap(),
            Finished::Committed { revision: 1 }
        );
        Ok(())
    }

    #[test]
    fn only_current_success_can_replace_the_private_snapshot() -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let spaces = StorageSpaces::unified(dir.path());
        let (core, reader) = open_reader(spaces.clone())?;
        let private = core.data_dir(&reader)?;
        let cache = private.join("subscription-cache-fixture");
        let local = private.join("reader-feed.xml");
        let progress = private.join("reader-progress.json");
        let write = |path: &Path, text: &[u8]| storage::write_private(path, text).unwrap();
        let contents = |path: &Path| fs::read(path).unwrap();
        write(&cache, b"old subscription snapshot");
        write(&local, b"local source fixture");
        write(&progress, b"old progress fixture");
        let original = fs::metadata(&cache).unwrap().modified().unwrap();

        let a = bind(&reader, "a", A, 1);
        let mut state = Lifecycle::new(&reader);
        approve(&mut state, &a);
        let failed = state.start(&a, Some(4)).unwrap();
        assert_eq!(state.finish(&a, failed, Some(4), None, no_write).unwrap(), Finished::Retained);
        let conflict = state.start(&a, Some(3)).unwrap();
        assert_eq!(state.finish(&a, conflict, Some(4), Some(b"stale"), no_write).unwrap(), Finished::Stale);
        let storage_failed = state.start(&a, Some(4)).unwrap();
        assert!(state.finish(&a, storage_failed, Some(4), Some(b"unwritten"), |_, _| {
            Err(io::Error::other("injected failure before replacing the snapshot"))
        }).is_err());
        assert_eq!(contents(&cache), b"old subscription snapshot");
        assert_eq!(fs::metadata(&cache).unwrap().modified().unwrap(), original);

        let success = state.start(&a, Some(4)).unwrap();
        assert_eq!(
            state.finish(&a, success, Some(4), Some(b"new subscription snapshot"), |revision, bytes| {
                assert_eq!(revision, 5);
                storage::write_private(&cache, bytes)
            }).unwrap(),
            Finished::Committed { revision: 5 }
        );
        assert_eq!(state.finish(&a, success, Some(5), Some(b"duplicate"), no_write).unwrap(), Finished::Stale);
        drop(core);

        let (reopened, reader) = open_reader(spaces)?;
        assert_eq!(reopened.data_dir(&reader)?, private);
        assert_eq!(contents(&cache), b"new subscription snapshot");
        assert_eq!(contents(&local), b"local source fixture");
        assert_eq!(contents(&progress), b"old progress fixture");
        assert!(Lifecycle::new(&reader).start(&bind(&reader, "a", A, 1), Some(5)).is_none());
        Ok(())
    }
}
