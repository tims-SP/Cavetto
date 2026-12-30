//! FTR-ECO-005: a profile transaction can outlive a trial process.
use super::super::tests::{signed, APP};
use super::{Change, Entry};
use anyhow::Result;
use cavetto_core::{storage::UninstallLevel, Core};
use std::{fs, path::Path, process::Command};

#[test]
fn exited_trial_and_busy_profile_require_fresh_review() -> Result<()> {
    const CHILD: &str = "CAVETTO_MANAGER_TRIAL_TEST_PROFILE";
    if let Some(root) = std::env::var_os(CHILD) {
        let mut core = Core::open_apps(Path::new(&root))?;
        let trial = core.begin_trusted_app(APP)?;
        assert_eq!(trial.info.version, 2);
        assert!(trial.needs_confirmation);
        // Simulate loss of the trial before frame confirmation, without Drop.
        std::process::exit(73);
    }

    let work = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&work)?;
    let root = work.join("profile");
    let public = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &public)
        .map_err(anyhow::Error::msg)?;
    let key = fs::read(public)?;
    let entry = || -> Result<Entry> { Ok(Entry::list(&root)?.0.remove(0)) };
    let remove = Change::Remove(UninstallLevel::RetainAppData);
    let (live, note) = {
        let mut core = Core::open_apps(&root)?;
        core.import_app(&signed(&work, 1)?.1, &key)?;
        let app = core.begin_trusted_app(APP)?;
        core.confirm_app(&app)?;
        let note = app.sandbox_dir.join("note");
        fs::write(&note, "keep")?;
        (app, note)
    };
    let stable = entry()?;
    for change in [Change::Availability, remove] {
        let review = stable.request(&root, change)?;
        let busy = stable.apply(&root, review).unwrap_err();
        assert!(busy.to_string().contains("application busy"));
        assert_eq!(entry()?, stable);
    }
    drop(live);
    Core::open_apps(&root)?.import_app(&signed(&work, 2)?.1, &key)?;
    let candidate = entry()?;
    let pending = candidate.request(&root, Change::Availability)?;
    let stale = candidate.request(&root, remove)?;
    let status = Command::new(std::env::current_exe()?)
        .arg("exited_trial_and_busy_profile_require_fresh_review")
        .env(CHILD, &root)
        .status()?;
    assert_eq!(status.code(), Some(73));

    // A separate transaction has already recovered v1. No VM owns this app.
    let transaction = Core::open_apps(&root)?;
    let recovered = transaction.install_status(APP)?.unwrap();
    assert_eq!(recovered.version, Some(1));
    assert!(recovered.enabled && !recovered.needs_confirmation);
    let error = candidate.apply(&root, pending).unwrap_err();
    println!("post-exit feedback: {error}");
    assert!(!error.to_string().contains("close its host"));
    assert!(error.to_string().contains("profile") && error.to_string().contains("retry"));
    assert!(error
        .downcast_ref::<cavetto_core::app::AppError>()
        .is_some());
    let notice = error.to_string();
    assert_eq!(entry().unwrap_err().to_string(), notice);
    assert_eq!(
        candidate.request(&root, remove).err().unwrap().to_string(),
        notice
    );
    drop(transaction);
    assert!(candidate.apply(&root, stale).is_err());
    let current = entry()?;
    assert_eq!(current.status, recovered);
    assert_eq!(fs::read_to_string(&note)?, "keep");
    current.apply(&root, current.request(&root, Change::Availability)?)?;
    let disabled = entry()?;
    assert!(!disabled.status.enabled);
    disabled.apply(&root, disabled.request(&root, remove)?)?;
    assert!(entry()?.status.sandbox_retained);
    assert_eq!(fs::read_to_string(note)?, "keep");
    fs::remove_dir_all(work)?;
    Ok(())
}
