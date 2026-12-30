// Local journal and collection contracts. No network operations.
use super::super::Collection;
use super::*;
use tempfile::tempdir;

fn begin(root: &Path, stamp: &str) -> Journal {
    Journal::begin(root, stamp.to_owned(), "b".repeat(64), 7).unwrap()
}

#[test]
fn identical_pending_replacement_consumes_attempt() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let stamp = "a".repeat(64);
    let path = root.join(INDEX);
    let mut journal = begin(root, &stamp);
    assert!(journal.is_current());
    assert!(journal.record().is_none());
    assert!(latest(root, &stamp).is_none());
    let data = fs::read(&path).unwrap();
    let original = root.join("original");
    fs::rename(&path, &original).unwrap();
    storage::write_private(&path, &data).unwrap();
    assert_eq!(fs::read(&path).unwrap(), data);
    assert!(!journal.is_current());
    assert!(matches!(
        journal.finish(&Status::Cancelled),
        Err(SaveError::UnknownOutcome)
    ));
    fs::rename(&original, &path).unwrap();
    assert!(!journal.is_current());
    assert!(journal.record().is_none());
    assert!(matches!(
        journal.finish(&Status::Cancelled),
        Err(SaveError::UnknownOutcome)
    ));
    assert_eq!(fs::read(&path).unwrap(), data);
    drop(journal);
    assert_eq!(latest(root, &stamp).unwrap().outcome, Outcome::Pending);
}

#[test]
fn identical_terminal_replacement_invalidates_old_record() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let stamp = Collection::parse("https://example.org/files/")
        .unwrap()
        .stamp();
    let other = Collection::parse("https://example.org/archive/")
        .unwrap()
        .stamp();
    let mut journal = begin(root, &stamp);
    journal.finish(&Status::Failed(SaveError::Io)).unwrap();
    let record = journal.record().unwrap();
    assert_eq!(record.outcome, Outcome::Unknown);
    assert!(!journal.is_current());
    assert_eq!(
        is_current(root, &record).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    drop(journal);
    let verifying = acquire(root).unwrap();
    assert!(matches_locked(root, &record, &verifying));
    assert_eq!(
        is_current(root, &record).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    drop(verifying);
    assert!(is_current(root, &record).unwrap());
    assert!(latest(root, &other).is_none());
    let path = root.join(INDEX);
    let data = fs::read(&path).unwrap();
    fs::rename(&path, root.join("previous")).unwrap();
    storage::write_private(&path, &data).unwrap();
    assert!(!is_current(root, &record).unwrap());
    let fresh = latest(root, &stamp).unwrap();
    assert_eq!(fresh.outcome, record.outcome);
    assert_eq!(fresh.sha256, record.sha256);
    assert_eq!(fresh.bytes, record.bytes);
    assert!(is_current(root, &fresh).unwrap());
}

#[test]
fn terminal_commit_failure_cannot_be_replayed() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let stamp = "a".repeat(64);
    let mut journal = begin(root, &stamp);
    let path = root.join(INDEX);
    let data = fs::read(&path).unwrap();
    storage::block_next_replace(&path);
    assert!(matches!(
        journal.finish(&Status::Cancelled),
        Err(SaveError::UnknownOutcome)
    ));
    fs::remove_dir(&path).unwrap();
    fs::rename(path.with_extension("backup"), &path).unwrap();
    assert!(!journal.is_current());
    assert!(journal.record().is_none());
    assert!(matches!(
        journal.finish(&Status::Failed(SaveError::Conflict)),
        Err(SaveError::UnknownOutcome)
    ));
    drop(journal);
    let pending = latest(root, &stamp).unwrap();
    assert_eq!(pending.outcome, Outcome::Pending);
    assert!(is_current(root, &pending).unwrap());
    assert_eq!(fs::read(path).unwrap(), data);
}

#[test]
fn excluded_terminal_outcomes_cannot_be_reopened() {
    for (status, outcome) in [
        (Status::Cancelled, Outcome::Cancelled),
        (Status::Failed(SaveError::Conflict), Outcome::Conflict),
    ] {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let stamp = "a".repeat(64);
        let mut journal = begin(root, &stamp);
        journal.finish(&status).unwrap();
        assert!(!journal.is_current());
        let record = journal.record().unwrap();
        assert_eq!(record.outcome, outcome);
        assert!(matches!(
            journal.finish(&Status::Failed(SaveError::Io)),
            Err(SaveError::UnknownOutcome)
        ));
        assert_eq!(journal.record().unwrap().outcome, outcome);
        drop(journal);
        assert!(latest(root, &stamp).is_none());
        assert!(!is_current(root, &record).unwrap());
    }
}

#[test]
fn saved_requires_the_original_length_and_digest() {
    use cavetto_core::tasks::ExternalReceipt;

    for (bytes, hash, outcome) in [
        (7, "b", Outcome::Saved),
        (8, "b", Outcome::Unknown),
        (7, "c", Outcome::Unknown),
    ] {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let stamp = "a".repeat(64);
        let mut journal = begin(root, &stamp);
        let status = Status::ExternalSucceeded(ExternalReceipt {
            bytes,
            sha256: hash.repeat(64),
        });
        assert_eq!(journal.finish(&status).is_ok(), outcome == Outcome::Saved);
        let record = journal.record().unwrap();
        assert_eq!(record.outcome, outcome);
        assert!(!journal.is_current());
        drop(journal);
        assert!(is_current(root, &record).unwrap());
        assert_eq!(latest(root, &stamp).unwrap().outcome, outcome);
    }
}

#[test]
fn invalid_lengths_create_no_pending_intent() {
    let dir = tempdir().unwrap();
    for bytes in [0, storage::ARTICLE_LIMIT + 1] {
        assert!(Journal::begin(dir.path(), "a".repeat(64), "b".repeat(64), bytes).is_err());
        assert!(!dir.path().join(INDEX).exists());
    }
}
