use cavetto_capability_gateway::{AppGateway, GrantScope};
use cavetto_core::install::{DataPolicy, InstallStore, Release};
use cavetto_core::{Core, Subject};
use serde_json::{json, Value};
use tempfile::tempdir;

// Host-pinned manifests, independent of the bytes presented for installation.
struct Bundle {
    app: &'static str,
    version: u64,
    bytes: &'static [u8],
    hash: &'static str,
}

const READER: Bundle = Bundle {
    app: "reader",
    version: 1,
    bytes: b"reader-v1",
    hash: "d000472fbed702fe231e29611384b4e664510a1b1b66a4474fabeed5f821f539",
};
const UPDATE: Bundle = Bundle {
    app: "reader",
    version: 2,
    bytes: b"reader-v2",
    hash: "c28d0d056476e67ef312b937e8f2446915fe6dcb34e3733d0fac8fd9aaf74939",
};
const BOARD: Bundle = Bundle {
    app: "board",
    version: 1,
    bytes: b"board-v1",
    hash: "33a4d3f26a1fc026ca279c0197d2b4a450b53107fbeb0738b0a2a7d2d73e73ee",
};

impl Bundle {
    fn install(&self, core: &mut Core) {
        core.install(
            self.app,
            "publisher",
            self.version,
            1,
            self.bytes,
            self.hash,
        )
        .unwrap();
    }

    fn bind(&self, release: &Release) -> Result<(), String> {
        assert_eq!(release.app, self.app);
        assert_eq!(release.version, self.version);
        assert_eq!(release.artifact, self.bytes);
        assert_eq!(release.sha256, self.hash);
        Ok(())
    }

    fn activate(&self, core: &mut Core) -> Subject {
        let subject = core.activate(self.app, |r| self.bind(r)).unwrap();
        assert_eq!(subject.version(), self.version);
        assert_eq!(core.subject(self.app).unwrap(), subject);
        assert!(subject.is_live());
        subject
    }
}

fn write(core: &Core, who: &Subject, value: &str) {
    core.gateway(who)
        .unwrap()
        .invoke(
            who.generation(),
            "storage.app",
            "set",
            &json!({"key": "item", "value": value}),
        )
        .unwrap();
}

fn read(core: &Core, who: &Subject, capability: &str) -> Result<Value, String> {
    let result =
        core.gateway(who)?
            .invoke(who.generation(), capability, "get", &json!({"key": "item"}))?;
    Ok(result["value"].clone())
}

fn acquire_file(core: &Core, who: &Subject) -> Result<String, String> {
    core.gateway(who)?.own_handle(
        who.generation(),
        "file.picker",
        "file",
        tempfile::tempfile().unwrap(),
    )
}

fn assert_retired(core: &mut Core, subject: &Subject) {
    assert!(!subject.is_live());
    assert!(core.gateway(subject).is_err());
    assert!(core
        .reload(subject, |_| panic!("retired caller reached binding"))
        .is_err());
}

#[test]
fn failed_bind_or_update_preserves_the_live_generation_but_cutover_retires_it() {
    let dir = tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    READER.install(&mut core);
    assert!(core
        .activate("reader", |_| Err("incompatible bundle".into()))
        .is_err());
    assert!(core.subject("reader").is_err());
    let first = READER.activate(&mut core);
    write(&core, &first, "draft");
    assert!(core
        .activate("reader", |_| panic!("duplicate activation"))
        .is_err());
    assert!(core
        .reload(&first, |_| Err("binding failed".into()))
        .is_err());
    assert!(core
        .install("reader", "publisher", 2, 1, b"tampered", UPDATE.hash)
        .is_err());
    assert!(core
        .install("reader", "publisher", 2, 2, UPDATE.bytes, UPDATE.hash)
        .is_err());
    READER.install(&mut core);
    assert_eq!(core.subject("reader").unwrap(), first);
    assert_eq!(read(&core, &first, "storage.app").unwrap(), "draft");

    let next = core.reload(&first, |r| READER.bind(r)).unwrap();
    assert_eq!(first.instance(), next.instance());
    assert_eq!(first.installation(), next.installation());
    assert_ne!(first.generation(), next.generation());
    assert_retired(&mut core, &first);
    UPDATE.install(&mut core);
    assert_retired(&mut core, &next);
    assert!(core.subject("reader").is_err());
    let updated = UPDATE.activate(&mut core);
    assert_eq!(first.installation(), updated.installation());
    assert_eq!(read(&core, &updated, "storage.app").unwrap(), "draft");
    write(&core, &updated, "edited");
    core.rollback("reader").unwrap();
    assert_retired(&mut core, &updated);
    let restored = READER.activate(&mut core);
    assert_eq!(restored.installation(), first.installation());
    assert_ne!(restored, first);
    assert_retired(&mut core, &first);
    // Reverting the release must not revert provider data.
    assert_eq!(read(&core, &restored, "storage.app").unwrap(), "edited");
}

#[test]
fn restart_restores_a_grant_but_reinstall_only_restores_retained_data() {
    let dir = tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    READER.install(&mut core);
    let first = READER.activate(&mut core);
    write(&core, &first, "saved");
    assert!(acquire_file(&core, &first).is_err());
    core.gateway(&first)
        .unwrap()
        .grant(first.generation(), "file.picker", GrantScope::Persistent)
        .unwrap();
    drop(core);

    let mut core = Core::open(dir.path()).unwrap();
    let restarted = READER.activate(&mut core);
    assert_retired(&mut core, &first);
    assert_eq!(first.installation(), restarted.installation());
    assert_ne!(first.instance(), restarted.instance());
    acquire_file(&core, &restarted).unwrap();
    core.uninstall("reader", DataPolicy::Retain).unwrap();
    assert_retired(&mut core, &restarted);
    assert!(core
        .activate("reader", |_| panic!("removed package bound"))
        .is_err());
    READER.install(&mut core);
    let reinstalled = READER.activate(&mut core);
    assert_ne!(reinstalled.installation(), restarted.installation());
    assert_eq!(read(&core, &reinstalled, "storage.app").unwrap(), "saved");
    assert!(acquire_file(&core, &reinstalled).is_err());
    core.uninstall("reader", DataPolicy::Delete).unwrap();
    READER.install(&mut core);
    let clean = READER.activate(&mut core);
    assert!(read(&core, &clean, "storage.app").unwrap().is_null());
    assert!(acquire_file(&core, &clean).is_err());
}

#[test]
fn concurrent_apps_isolate_calls_and_close_releases_only_the_target_installation() {
    let dir = tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    READER.install(&mut core);
    BOARD.install(&mut core);
    drop(core);
    let data = InstallStore::open(dir.path())
        .unwrap()
        .data_dir("reader")
        .unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    assert!(Core::open(dir.path()).is_err());
    let reader = READER.activate(&mut core);
    let board = BOARD.activate(&mut core);
    assert!(AppGateway::open_scoped(&data, reader.installation(), "other").is_err());
    write(&core, &reader, "article");
    write(&core, &board, "clip");
    assert_eq!(read(&core, &reader, "storage.app").unwrap(), "article");
    assert_eq!(read(&core, &board, "storage.app").unwrap(), "clip");
    let gateway = core.gateway(&reader).unwrap();
    assert!(gateway
        .invoke(
            board.generation(),
            "storage.app",
            "get",
            &json!({"key":"item"})
        )
        .is_err());
    gateway
        .grant(reader.generation(), "file.picker", GrantScope::Session)
        .unwrap();
    assert!(acquire_file(&core, &board).is_err());

    // Check release against the OS lock, independently of Core's bookkeeping.
    let lease = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    let probe = lease.reopen().unwrap();
    let owned = lease.reopen().unwrap();
    let owned = cavetto_capability_gateway::FileLock::acquire(owned).unwrap();
    gateway
        .own_handle(reader.generation(), "file.picker", "file", owned)
        .unwrap();
    assert!(probe.try_lock().is_err());
    assert!(core.close("reader"));
    probe.try_lock().unwrap();
    assert!(!core.close("reader"));
    assert_retired(&mut core, &reader);
    let exclusive = AppGateway::open_scoped(&data, reader.installation(), "other").unwrap();
    assert!(core.activate("reader", |r| READER.bind(r)).is_err());
    assert!(core.subject("reader").is_err());
    drop(exclusive);
    let resumed = READER.activate(&mut core);
    assert_ne!(reader.instance(), resumed.instance());
    assert!(acquire_file(&core, &resumed).is_err());
    assert_eq!(core.subject("board").unwrap(), board);
    assert_eq!(read(&core, &board, "storage.app").unwrap(), "clip");
}
