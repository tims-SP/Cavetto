use cavetto_core::presentation::Skin;
use cavetto_core::tasks::{SaveError, Status};
use cavetto_foundation::{Workspace, BOARD, FEED, ROWS};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use tempfile::{tempdir, TempDir};

const FEED_XML: &str = include_str!("../feed.xml");
const WAIT: Duration = Duration::from_secs(5);

struct Desk {
    _temp: TempDir,
    root: PathBuf,
    feed: PathBuf,
    export: PathBuf,
}

impl Desk {
    fn new() -> Self {
        let temp = tempdir().unwrap();
        let root = temp.path().join("state");
        let feed = temp.path().join("feed.xml");
        fs::write(&feed, FEED_XML).unwrap();
        let export = temp.path().join("export");
        fs::create_dir(&export).unwrap();
        Self {
            _temp: temp,
            root,
            feed,
            export,
        }
    }

    fn open(&self) -> Workspace {
        Workspace::open(&self.root, &self.feed, &self.export).unwrap()
    }
}

#[test]
fn export_survives_shell_switch_and_restart_without_overwriting_user_files() {
    let desk = Desk::new();
    let mut apps = desk.open();
    assert!(apps.begin_save().is_err());
    apps.collect(1).unwrap();
    apps.begin_save().unwrap();
    let mut task = apps.save("station.txt").unwrap();
    let reader = apps.subject(FEED).unwrap();
    let rows = apps.subject(ROWS).unwrap();
    apps.presentation()
        .switch_skin(&rows, Skin::rows(), |_| Ok(()))
        .unwrap();
    assert_eq!(apps.subject(FEED).unwrap(), reader);
    let result = task.wait(WAIT).unwrap();
    let Status::Succeeded(receipt) = &result.status else {
        panic!("{result:?}")
    };
    let expected = b"On Sundays the platform becomes a market for local flowers and seeds.";
    let saved = desk.export.join("station.txt");
    assert_eq!(fs::read(&saved).unwrap(), expected);
    assert_eq!(receipt.name, "station.txt");
    assert_eq!(receipt.bytes, expected.len() as u64);
    assert_eq!(receipt.sha256, format!("{:x}", Sha256::digest(expected)));
    assert!(apps.save("second.txt").is_err());
    drop(apps);
    assert!(task.latest().is_err());
    assert!(!reader.is_live());

    let mut apps = desk.open();
    let rows = apps.subject(ROWS).unwrap();
    assert_eq!(apps.presentation().desired_skin(&rows), Some(Skin::rows()));
    assert_eq!(apps.collected().unwrap().id, "station");
    assert_eq!(apps.history().unwrap(), [result]);
    apps.collect(0).unwrap();
    apps.begin_save().unwrap();
    let mut conflict = apps.save("station.txt").unwrap();
    assert_eq!(
        conflict.wait(WAIT).unwrap().status,
        Status::Failed(SaveError::Conflict)
    );
    assert_eq!(fs::read(saved).unwrap(), expected);
}

#[test]
fn stale_cancelled_and_escaping_choices_cannot_export() {
    let desk = Desk::new();
    let mut apps = desk.open();
    apps.collect(0).unwrap();
    apps.begin_save().unwrap();
    apps.collect(1).unwrap();
    assert!(apps.save("stale.txt").is_err());
    apps.begin_save().unwrap();
    assert!(apps.cancel().unwrap());
    assert!(apps.save("dismissed.txt").is_err());
    for name in ["../feed.xml", "../outside", "sub/file", ".hidden", ""] {
        apps.begin_save().unwrap();
        assert!(apps.save(name).is_err());
    }
    assert!(apps.history().unwrap().is_empty());
    assert_eq!(fs::read_dir(&desk.export).unwrap().count(), 0);
    assert!(!desk.export.parent().unwrap().join("outside").exists());
    assert_eq!(fs::read_to_string(&desk.feed).unwrap(), FEED_XML);
    assert!(Workspace::open(&desk.root, &desk.feed, &desk.export).is_err());
    drop(apps);
    assert!(Workspace::open(&desk.root, &desk.feed, &desk.root).is_err());
}

#[test]
fn a_reused_guid_never_transfers_authority_to_new_content() {
    let desk = Desk::new();
    let mut apps = desk.open();
    let old = apps.subject(BOARD).unwrap();
    apps.collect(0).unwrap();
    drop(apps);
    fs::write(&desk.feed, FEED_XML.replace("Three herons", "Two gulls")).unwrap();
    let mut apps = desk.open();
    assert_ne!(apps.subject(BOARD).unwrap(), old);
    assert!(apps.collected().is_none());
    assert!(apps.begin_save().is_err());
    apps.collect(0).unwrap();
    assert!(apps.collected().unwrap().text.contains("Two gulls"));
}

#[test]
fn ambiguous_or_unbounded_input_is_rejected() {
    let desk = Desk::new();
    for invalid in [FEED_XML.replace(">station<",">estuary<"),"x".repeat(2*1024*1024+1),
        "<!DOCTYPE rss [<!ENTITY x 'test'>]><rss version='2.0'><channel><item><description>&x;</description></item></channel></rss>".into()] {
        fs::write(&desk.feed,invalid).unwrap();
        assert!(Workspace::open(&desk.root,&desk.feed,&desk.export).is_err());
    }
}

#[test]
fn unavailable_selected_skin_does_not_prevent_collection_or_recovery() {
    let desk = Desk::new();
    let mut apps = desk.open();
    let rows = apps.subject(ROWS).unwrap();
    apps.presentation()
        .switch_skin(&rows, Skin::rows(), |_| Ok(()))
        .unwrap();
    drop(apps);
    // A newer installation must never get silently downgraded by this binary.
    let mut core = cavetto_core::Core::open(&desk.root).unwrap();
    let next = b"newer rows";
    core.install(
        ROWS,
        "cavetto",
        2,
        1,
        next,
        &format!("{:x}", Sha256::digest(next)),
    )
    .unwrap();
    drop(core);
    let mut recovered = desk.open();
    assert!(recovered.subject(ROWS).is_err());
    assert!(recovered.presentation().preferred().is_none());
    assert_eq!(recovered.presentation().skin(), Skin::columns());
    recovered.collect(1).unwrap();
    assert_eq!(recovered.collected().unwrap().id, "station");
}
