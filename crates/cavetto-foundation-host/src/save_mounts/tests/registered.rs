//! A live-confirmed signed mount keeps the same admitted ID through publication.
//! The ordinary mounted test beside this one still exercises task history.
use super::*;
use crate::{
    permissions::gesture, DesktopContext, DesktopRequest, Receipt, StorageSpaces, Workspace,
};
use cavetto_core::tasks::{AdmittedSave, TaskCursor, TaskId};
use serde_json::Value;
use std::time::Instant;

fn access(
    app: &mut Workspace,
    runtime: &mut Runtime,
    capability: &str,
    verb: &str,
) -> Result<crate::ProviderAccessRequest, String> {
    press(app, runtime, &format!("provider-{capability}-{verb}"))?;
    match app.take_desktop_request() {
        Some(DesktopRequest::ProviderAccess(request)) => Ok(request),
        _ => Err("missing native access request".into()),
    }
}

fn press(app: &mut Workspace, runtime: &mut Runtime, button: &str) -> Result<(), String> {
    assert!(
        app.scene().find_by_public_id(button).is_some(),
        "expected {button} in mounted scene"
    );
    let mut event = gesture(app, button, Value::Null);
    event.public_id = Some(button.into());
    event.value = None;
    app.dispatch(runtime, &[event])
}

#[test]
#[ignore = "requires same-version Board and Files release JavaScript"]
fn signed_save_uses_one_registered_id_and_two_private_cursors() -> Result<(), String> {
    let dist =
        PathBuf::from(std::env::var("CAVETTO_TEST_SAVE_MOUNTS_DIST").map_err(|e| e.to_string())?);
    let (board, first, selected) = declarations()?;
    let selected_id = selected.app.clone();
    let read = |name: &str| fs::read(dist.join(name)).map_err(|e| e.to_string());
    let board = SignedPackage::pack(&board, &read("staging-board.js")?)?;
    let files = read("file-manager.js")?;
    let first = SignedPackage::pack(&first, &files)?;
    let selected = SignedPackage::pack(&selected, &files)?;
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    {
        let mut core = Core::open_spaces(spaces.clone())?;
        for package in [&board, &first, &selected] {
            package.install(&mut core)?;
        }
    }
    let mut runtime = Runtime::new(dir.path().join("vm"), Duration::from_secs(10))?;
    let start = |runtime: &mut Runtime| {
        let inputs =
            SaveMountInputs::verify(board.release(), vec![first.release(), selected.release()])?;
        let mut app = Workspace::start_with_save_mount_inputs(
            runtime,
            crate::Sources::load(
                &dist,
                "release",
                &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../apps/foundation/welcome.xml"),
            )?,
            spaces.clone(),
            inputs,
        )?;
        app.set_desktop_context(
            runtime,
            DesktopContext {
                platform: "linux".into(),
                provider_access_available: true,
                ..DesktopContext::default()
            },
        )?;
        Ok::<_, String>(app)
    };
    let mut app = start(&mut runtime)?;
    let (notifier, registrations) = std::sync::mpsc::channel();
    app.observe_save_registration(move |a, b| {
        assert!(a.is_live() && b.is_live());
        notifier
            .send([a.generation().to_owned(), b.generation().to_owned()])
            .unwrap();
    });
    let caller = app.apps[&BOARD].subject.clone();
    let other = app.apps[&FILES].subject.clone();
    let provider = app.core.subject(&selected_id)?;
    assert!(app
        .register_pending_save(&runtime, &caller, &provider)
        .is_err());
    press(&mut app, &mut runtime, "nav-apps")?;
    let view = app.workspace_state(&runtime);
    let choice = view["access"]["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["capability"] == "save")
        .position(|row| row["provider"] == selected_id)
        .unwrap();
    press(
        &mut app,
        &mut runtime,
        &format!("provider-save-choice-{choice}"),
    )?;
    let request = access(&mut app, &mut runtime, "save", "allow")?;
    assert_eq!(request.provider(), selected_id);
    app.apply_desktop_provider_access(&mut runtime, request)?;
    let request = access(&mut app, &mut runtime, "save", "confirm")?;
    assert_eq!(request.caller(), caller.app());
    assert_eq!(request.provider(), provider.app());
    // Retain the ordinary connection, but never silently downgrade an
    // explicitly live-verified gesture when its proof cannot be recorded.
    let origin = spaces
        .system_root
        .join("presentation/provider-approval-origin-v1.bin");
    fs::create_dir(&origin).unwrap();
    app.apply_desktop_provider_access(&mut runtime, request)?;
    assert_eq!(app.save_provider()?, provider);
    assert!(app
        .read_confirmed_save_approval(&caller, &provider)
        .is_none());
    assert!(app
        .status
        .contains("save confirmation could not be recorded"));
    assert!(app
        .register_pending_save(&runtime, &caller, &provider)
        .is_err());
    assert!(registrations.try_recv().is_err() && app.core.tasks().history(&provider)?.is_empty());
    assert!(!spaces.system_root.join("tasks/admissions").exists());
    fs::remove_dir(&origin).unwrap();
    let revoke = access(&mut app, &mut runtime, "save", "revoke")?;
    app.apply_desktop_provider_access(&mut runtime, revoke)?;
    assert!(app
        .register_pending_save(&runtime, &caller, &provider)
        .is_err());
    press(
        &mut app,
        &mut runtime,
        &format!("provider-save-choice-{choice}"),
    )?;
    let select = access(&mut app, &mut runtime, "save", "allow")?;
    app.apply_desktop_provider_access(&mut runtime, select)?;
    let request = access(&mut app, &mut runtime, "save", "confirm")?;
    assert_eq!(request.provider(), provider.app());
    app.apply_desktop_provider_access(&mut runtime, request.clone())?;
    assert!(app
        .apply_desktop_provider_access(&mut runtime, request)
        .is_err());
    assert!(registrations.try_recv().is_err());
    assert!(caller.is_live() && provider.is_live());
    assert_eq!(app.save_provider()?, provider);
    assert!(app
        .read_confirmed_save_approval(&caller, &provider)
        .is_some());
    for verb in ["allow", "confirm"] {
        let request = access(&mut app, &mut runtime, "collect", verb)?;
        app.apply_desktop_provider_access(&mut runtime, request)?;
    }
    press(&mut app, &mut runtime, "nav-home")?;
    press(&mut app, &mut runtime, "nav-reader")?;
    let article = app.articles[0].id.clone();
    press(&mut app, &mut runtime, "collect")?;
    assert!(app.board.as_slice().contains(&article));
    let index = spaces.system_root.join("presentation/registered-save.json");
    let admissions = spaces.system_root.join("tasks/admissions");
    assert_eq!(
        app.apply(&mut runtime, FILES, crate::Action::Documents)
            .unwrap_err(),
        "no save request"
    );
    assert!(!admissions.exists() && !index.exists() && app.receipt.is_none());
    press(&mut app, &mut runtime, "save-as")?;
    assert!(!index.try_exists().unwrap());
    let journal = app.core.data_dir(&provider)?.join("last-save.json");
    let epoch = app.core.exchange().save_epoch(&caller, &provider);
    let live = |a: &Subject, b: &Subject| {
        if a == &caller && b == &provider {
            epoch
        } else {
            None
        }
    };
    let count = app.core.storage_usage()?.cavetto_home.file_count;
    // A failed private checkpoint must never send a normal unregistered save.
    fs::create_dir(&index).unwrap();
    press(&mut app, &mut runtime, "save-documents")?;
    assert!(matches!(app.receipt, Some(Receipt::Failed { .. })));
    assert!(!app.saving() && !journal.exists());
    assert!(
        registrations.try_recv().is_err(),
        "a failed checkpoint is not a started save"
    );
    assert_eq!(fs::read_dir(&admissions).unwrap().count(), 0);
    assert_eq!(app.core.storage_usage()?.cavetto_home.file_count, count);
    fs::remove_dir(&index).unwrap();
    press(&mut app, &mut runtime, "nav-board")?;
    press(&mut app, &mut runtime, "save-as")?;
    // Simulate the destination disappearing between acceptance and execution.
    let pending = app
        .register_pending_save(&runtime, &caller, &provider)?
        .ok_or("missing live reservation")?;
    let removed = dir.path().join("closed");
    let result = pending.start(
        &mut app.core,
        &caller,
        &provider,
        AdmittedSave {
            directory: &removed,
            name: "article.txt",
            content: b"unpublished".to_vec(),
            journal: None,
        },
    );
    assert_eq!(result.unwrap_err(), "Could not start registered save");
    let cancelled: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    let old: TaskId = serde_json::from_value(cancelled["task"].clone()).unwrap();
    let before = serde_json::from_value(cancelled["caller"].clone()).unwrap();
    let (snapshot, _) = app
        .core
        .tasks()
        .read_admission_result(&caller, &old, &before, &caller, &provider, &live)?
        .ok_or("unstarted task has no terminal outcome")?;
    assert_eq!(snapshot.status, Status::Cancelled);
    // A first observation from a different receiver cannot stand in for
    // the accepted ID. Drop only runtime tracking, leaving its record intact.
    app.active_task = Some((old.clone(), "unpublished".to_owned()));
    app.active_admission = Some(pending.into_positions());
    assert!(app.save_snapshot(&other, &old)?.is_none());
    assert!(!app.saving() && app.active_admission.is_none() && app.snapshot.is_none());
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    let (unchanged, _) = app
        .core
        .tasks()
        .read_admission_result(&caller, &old, &before, &caller, &provider, &live)?
        .ok_or("cancelled outcome disappeared after a failed observation")?;
    assert_eq!(unchanged, snapshot);
    assert!(!journal.exists() && !removed.exists());
    assert_eq!(fs::read_dir(&admissions).unwrap().count(), 0);
    assert_eq!(app.core.storage_usage()?.cavetto_home.file_count, count);
    press(&mut app, &mut runtime, "save-documents")?;
    assert_eq!(
        registrations.try_recv().unwrap(),
        [caller.generation(), provider.generation()]
    );
    assert!(registrations.try_recv().is_err());
    let until = Instant::now() + Duration::from_secs(10);
    while app.saving() {
        assert!(
            Instant::now() < until,
            "admission did not reach a terminal result"
        );
        app.poll(&mut runtime)?;
        std::thread::sleep(Duration::from_millis(5));
    }
    let Some(Receipt::Saved {
        file,
        sha256,
        bytes,
    }) = app.receipt.clone()
    else {
        return Err(format!("missing registered receipt: {}", app.status));
    };
    let saved = app.root.join(&file);
    let content = fs::read(&saved).unwrap();
    assert_eq!(sha256_hex(&content), article);
    assert_eq!((sha256, bytes), (article, content.len()));
    assert!(!app.core.data_dir(&other)?.join("last-save.json").exists());
    let row: Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    assert!(
        index.is_file(),
        "missing registered checkpoint after confirmed save"
    );
    let positions: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    let id: TaskId = serde_json::from_value(positions["task"].clone()).unwrap();
    assert_ne!(id, old);
    assert_eq!(row["binding"]["task"], json!(id));
    assert_ne!(positions["caller"], positions["provider"]);
    let tasks = app.core.tasks();
    for (role, participant) in [("caller", &caller), ("provider", &provider)] {
        let before: TaskCursor = serde_json::from_value(positions[role].clone()).unwrap();
        let (result, after) = tasks
            .read_admission_result(participant, &id, &before, &caller, &provider, &live)?
            .ok_or("missing unconsumed result")?;
        assert!(
            matches!(result.status, Status::Succeeded(ref receipt) if receipt.bytes == bytes as u64)
        );
        assert!(tasks
            .read_admission_result(participant, &id, &after, &caller, &provider, &live)?
            .is_none());
        assert!(tasks.history(participant)?.is_empty());
        assert!(tasks.snapshot(participant, &id).is_err());
    }
    assert!(tasks.history(&other)?.is_empty());
    assert_eq!(
        app.apply(&mut runtime, FILES, crate::Action::Documents)
            .unwrap_err(),
        "no save request"
    );
    assert!(matches!(app.receipt, Some(Receipt::Saved { .. })));
    assert_eq!(fs::read_dir(&admissions).unwrap().count(), 0);
    press(&mut app, &mut runtime, "nav-activity")?;
    assert!(matches!(app.receipt, Some(Receipt::Saved { .. })));
    let activity = app.workspace_state(&runtime);
    assert_eq!(activity["latestSave"]["status"], "saved");
    assert!(activity["tasks"].as_array().unwrap().is_empty());
    let old = [
        caller.generation().to_owned(),
        provider.generation().to_owned(),
    ];
    let file_before = fs::metadata(&saved).unwrap().modified().unwrap();
    let record_before = fs::read(&journal).unwrap();
    let index_before = fs::read(&index).unwrap();
    app.close(&mut runtime);
    assert!(!caller.is_live() && !provider.is_live());
    let mut app = start(&mut runtime)?;
    assert!(
        matches!(app.receipt, Some(Receipt::Unknown)),
        "a restart alone is no retirement proof"
    );
    let dashboard = app.workspace_state(&runtime);
    assert_eq!(dashboard["saveHistoryLimited"], true);
    assert!(dashboard["latestSave"].is_null());
    assert!(dashboard["tasks"].as_array().unwrap().is_empty());
    // The Files slot follows the persisted receiver choice, which was
    // deliberately the second provider. Check the actual signed identity.
    let current = [
        app.apps[&BOARD].subject.clone(),
        app.core.subject(&selected_id)?,
    ];
    assert_eq!(app.apps[&FILES].subject, current[1]);
    assert_eq!(app.save_provider()?, current[1]);
    assert_ne!(current[1].app(), other.app());
    assert_ne!(current[0].generation(), old[0]);
    assert_ne!(current[1].generation(), old[1]);
    let previous = |a: &Subject, b: &Subject| {
        (a == &current[0] && b == &current[1] && !caller.is_live() && !provider.is_live())
            .then(|| old.clone())
    };
    assert!(app
        .recover_registered_save(&mut runtime, |_, _| None)
        .is_err());
    assert!(app
        .recover_registered_save(&mut runtime, |_, _| {
            Some([old[1].clone(), old[0].clone()])
        })
        .is_err());
    let commitment = spaces
        .system_root
        .join(format!("tasks/{}.committed", id.as_str()));
    let hidden = commitment.with_extension("paused");
    fs::rename(&commitment, &hidden).unwrap();
    assert!(app.recover_registered_save(&mut runtime, previous).is_err());
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    fs::rename(&hidden, &commitment).unwrap();
    app.recover_registered_save(&mut runtime, previous)?;
    assert!(matches!(&app.receipt, Some(Receipt::Saved { file: current, .. }) if current == &file));
    press(&mut app, &mut runtime, "nav-home")?;
    press(&mut app, &mut runtime, "nav-activity")?;
    assert!(matches!(app.receipt, Some(Receipt::Saved { .. })));
    assert_eq!(fs::read(&saved).unwrap(), content);
    assert_eq!(
        fs::metadata(&saved).unwrap().modified().unwrap(),
        file_before
    );
    assert_eq!(fs::read(&journal).unwrap(), record_before);
    assert_eq!(fs::read(&index).unwrap(), index_before);
    assert_eq!(app.core.storage_usage()?.cavetto_home.file_count, count + 1);
    press(&mut app, &mut runtime, "nav-home")?;
    let mut changed = content.clone();
    changed[0] ^= 1;
    fs::write(&saved, &changed).unwrap();
    press(&mut app, &mut runtime, "nav-activity")?;
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert!(app.recover_registered_save(&mut runtime, previous).is_err());
    assert_eq!(fs::read(&saved).unwrap(), changed);
    assert_eq!(fs::read(&journal).unwrap(), record_before);
    fs::write(&saved, content).unwrap();
    assert_eq!(app.recovered_task.as_ref(), Some(&id));
    assert!(app.reconnected_save.is_some());
    app.recheck_registered_save();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert!(app.recover_registered_save(&mut runtime, |_, _| {
        Some([old[1].clone(), old[0].clone()])
    }).is_err());
    app.recover_registered_save(&mut runtime, previous)?;
    press(&mut app, &mut runtime, "nav-apps")?;
    let request = access(&mut app, &mut runtime, "save", "revoke")?;
    app.apply_provider_access(&mut runtime, request)?;
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert!(app.recover_registered_save(&mut runtime, previous).is_err());
    app.close(&mut runtime);
    Ok(())
}
