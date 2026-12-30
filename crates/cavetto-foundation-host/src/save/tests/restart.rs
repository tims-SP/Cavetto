//! Exercise real Core and Files journals at publication boundaries. Only the
//! child exits abruptly. No production failpoints or timing races are needed.
use super::*;
use crate::{
    permissions::{dashboard_sources, gesture},
    Runtime, StorageSpaces, Workspace, BOARD, FILES,
};
use cavetto_core::tasks::{Snapshot, TaskCursor};
use serde_json::{json, Value};
use std::{process, sync::mpsc};

const CHILD: &str = "CAVETTO_TEST_FILES_RESTART";
const STAGE: &str = "CAVETTO_TEST_FILES_STAGE";
const EXIT: i32 = 71;
const VERIFIED: &str = "recovery-verified";
const WAIT: Duration = Duration::from_secs(10);

struct Interrupt {
    writer: LibraryWriter,
    stage: String,
    observed: mpsc::Receiver<()>,
}

impl SaveJournal for Interrupt {
    fn is_authorized(&self) -> bool {
        self.writer.is_authorized()
    }

    fn begin(&mut self, cancelled: &dyn Fn() -> bool) -> Result<bool, SaveError> {
        self.observed.recv_timeout(WAIT).unwrap();
        assert!(self.writer.begin(cancelled)?);
        if self.stage == "intent" {
            process::exit(EXIT);
        }
        Ok(true)
    }

    fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
        assert!(matches!(status, Status::Succeeded(_)));
        match self.stage.as_str() {
            "published" => (),
            // Inject an indeterminate storage outcome at the journal boundary.
            "uncertain" => self
                .writer
                .finish(&Status::Failed(SaveError::UnknownOutcome))?,
            "receipt" | "bound" => self.writer.finish(status)?,
            _ => panic!("unexpected checkpoint"),
        }
        process::exit(EXIT);
    }
}

fn open_activity(app: &mut Workspace, runtime: &mut Runtime) -> Result<Value, String> {
    let input = gesture(
        app,
        "shell",
        json!({"action":"workspace","section":"activity"}),
    );
    app.dispatch(runtime, &[input])?;
    let state = app.workspace_state(runtime);
    assert_eq!(state["section"], "activity");
    assert_eq!(state["tasks"].as_array().unwrap().len(), 1);
    Ok(state["tasks"][0].clone())
}

fn confirm_documents(app: &mut Workspace, runtime: &mut Runtime) -> Result<(), String> {
    let article = &app.articles[0].id;
    let save = gesture(
        app,
        "staging-board",
        json!({"action":"save_as","id":article}),
    );
    app.dispatch(runtime, &[save])?;
    let confirm = gesture(app, "file-manager", json!({"action":"documents"}));
    app.dispatch(runtime, &[confirm])?;
    let deadline = Instant::now() + WAIT;
    while app.saving() {
        assert!(Instant::now() < deadline);
        app.poll(runtime)?;
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[test]
fn activity_rechecks_current_content_without_changing_save_history() -> Result<(), String> {
    for case in ["rewrite", "delete", "rename", "conflict"] {
        let profile = tempfile::tempdir().unwrap();
        let mut runtime = Runtime::new(profile.path().join("vm"), WAIT)?;
        let mut app = Workspace::start_with_spaces(
            &mut runtime,
            dashboard_sources(),
            StorageSpaces::unified(profile.path()),
        )?;
        let reader = gesture(&app, "shell", json!({"action":"reader"}));
        app.dispatch(&mut runtime, &[reader])?;
        let collect = gesture(
            &app,
            "feed-reader",
            json!({"action":"collect","id":app.articles[0].id}),
        );
        app.dispatch(&mut runtime, &[collect])?;
        confirm_documents(&mut app, &mut runtime)?;
        let activity = json!({"action":"workspace","section":"activity"});
        let row = open_activity(&mut app, &mut runtime)?;
        assert_eq!(row["phase"], "saved");
        assert_eq!(
            app.workspace_state(&runtime)["latestSave"]["status"],
            "saved"
        );
        app.follow_activity_task(
            row["id"].as_str().unwrap(),
            row["revision"].as_u64().unwrap(),
        )?;
        let files = app.provider_payload(FILES)?.unwrap();
        let target = app.root.join(files["receipt"]["file"].as_str().unwrap());
        let mut expected_content = fs::read(&target).unwrap();
        let board = gesture(&app, "shell", json!({"action":"board"}));
        app.dispatch(&mut runtime, &[board])?;
        let moved = app.root.join("Moved");
        match case {
            "rewrite" => {
                expected_content[0] ^= 1;
                fs::write(&target, &expected_content).unwrap();
            }
            "delete" => fs::remove_file(&target).unwrap(),
            "rename" => fs::rename(target.parent().unwrap(), &moved).unwrap(),
            "conflict" => confirm_documents(&mut app, &mut runtime)?,
            _ => unreachable!(),
        }
        let journal = app
            .core
            .data_dir(&app.apps[&FILES].subject)?
            .join(LAST_SAVE);
        let before = fs::read(&journal).unwrap();
        let reopen = gesture(&app, "shell", activity);
        app.dispatch(&mut runtime, &[reopen])?;
        let state = app.workspace_state(&runtime);
        let history = state["tasks"].as_array().unwrap();
        assert_eq!(history.last(), Some(&row));
        assert_eq!(state["activityWatch"]["selected"], row["id"]);
        assert_eq!(state["activityWatch"]["updated"], false);
        let expected = if case == "conflict" {
            "conflict"
        } else {
            "unknown"
        };
        assert_eq!(state["latestSave"], json!({"status":expected}), "{case}");
        assert_eq!(history.len(), if case == "conflict" { 2 } else { 1 });
        if case == "conflict" {
            assert_eq!(history[0]["phase"], "conflict");
        } else {
            assert_eq!(app.status, "Save result unknown. Check Files.");
        }
        assert_eq!(
            app.provider_payload(FILES)?.unwrap()["receipt"]["status"],
            expected
        );
        assert_eq!(fs::read(journal).unwrap(), before);
        match case {
            "delete" => assert!(!target.try_exists().unwrap()),
            "rename" => {
                assert!(!target.parent().unwrap().try_exists().unwrap());
                assert_eq!(
                    fs::read(moved.join(target.file_name().unwrap())).unwrap(),
                    expected_content
                );
            }
            _ => assert_eq!(fs::read(target).unwrap(), expected_content),
        }
        app.close(&mut runtime);
    }
    Ok(())
}

#[test]
fn selecting_an_interrupted_save_rechecks_content_without_confirming_authorship(
) -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    child(profile.path(), "uncertain", EXIT);
    let observed: Snapshot =
        serde_json::from_slice(&fs::read(profile.path().join("observer.json")).unwrap()).unwrap();
    let button = format!("activity-follow-{}", &observed.id.as_str()[..8]);
    let mut sources = dashboard_sources();
    sources.bundles[crate::SHELL] = crate::permissions::provider_with_buttons(
        "shell",
        &[
            "nav-apps",
            "nav-home",
            "nav-settings",
            "aux-surface",
            &button,
        ],
    );
    let mut runtime = Runtime::new(profile.path().join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(
        &mut runtime,
        sources,
        StorageSpaces::unified(profile.path()),
    )?;
    let row = open_activity(&mut app, &mut runtime)?;
    assert_eq!(row["phase"], "unknown");
    let state = app.workspace_state(&runtime);
    assert_eq!(state["latestSave"]["status"], "recovered");
    assert_eq!(state["activityWatch"]["updated"], true);
    let files = app.provider_payload(FILES)?.unwrap();
    let target = app.root.join(files["receipt"]["file"].as_str().unwrap());
    fs::remove_file(&target).unwrap();
    let request =
        json!({"action":"follow_activity_task","id":row["id"],"revision":row["revision"]});
    let wrong_target = gesture(&app, "shell", request.clone());
    assert!(app.dispatch(&mut runtime, &[wrong_target]).is_err());
    let select = gesture(&app, &button, request);
    app.dispatch(&mut runtime, &[select])?;
    let state = app.workspace_state(&runtime);
    assert_eq!(state["activityWatch"]["updated"], false);
    assert_eq!(state["activityWatch"]["error"], false);
    assert_eq!(state["tasks"], json!([row]));
    assert_eq!(state["latestSave"], json!({"status":"unknown"}));
    assert!(!target.try_exists().unwrap());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn activity_update_does_not_consume_a_replaced_selection() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(profile.path().join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(
        &mut runtime,
        dashboard_sources(),
        StorageSpaces::unified(profile.path()),
    )?;
    let files = app.apps[&FILES].subject.clone();
    let board = app.apps[&BOARD].subject.clone();
    let home = app.core.home_root().to_owned();
    let index = app.core.data_dir(&files)?.join("activity-save.json");
    let lock = fs::File::create(home.join(".save.lock")).unwrap();
    lock.lock().unwrap();
    app.open_section(crate::workspace::Section::Activity)?;
    let follow = |app: &mut Workspace, data: Vec<u8>| -> Result<TaskId, String> {
        let lease = app.core.hold_app_storage(&board, ())?;
        let (id, _) = queue_save(
            &mut app.core,
            &board,
            &files,
            lease,
            &home,
            Folder::Documents,
            data,
        )?;
        let row = app.core.tasks().snapshot(&files, &id)?;
        assert!(!row.is_terminal());
        app.follow_activity_task(&id.as_str()[..8], row.revision)?;
        Ok(id)
    };
    let prior = follow(&mut app, ARTICLE.to_vec())?;
    let checkpoint = fs::read(&index).unwrap();
    let current = follow(&mut app, changed_article())?;
    // Restore a valid, unread cursor before either worker publishes.
    fs::write(&index, &checkpoint).unwrap();
    drop(lock);
    for id in [&prior, &current] {
        app.core.tasks().watch(&files, id)?.wait(WAIT)?;
    }

    let state = app.workspace_state(&runtime);
    assert_eq!(
        state["activityWatch"],
        json!({"selected":null,"updated":false,"error":true})
    );
    assert_eq!(fs::read(&index).unwrap(), checkpoint);
    // A new visit may adopt the saved choice, exactly once.
    app.open_section(crate::workspace::Section::Activity)?;
    let state = app.workspace_state(&runtime);
    assert_eq!(state["activityWatch"]["selected"], &prior.as_str()[..8]);
    assert_eq!(state["activityWatch"]["updated"], true);
    assert_eq!(app.take_activity_completion()?, None);
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn closing_board_keeps_only_the_admitted_task_and_never_reuses_its_lease() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(profile.path());
    let mut runtime = Runtime::new(profile.path().join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces.clone())?;
    let provider = app.apps[&FILES].subject.clone();
    let caller = app.apps[&BOARD].subject.clone();
    let home = app.core.home_root().to_owned();
    let lock = fs::File::create(home.join(".save.lock")).unwrap();
    lock.lock().unwrap();
    let lease = app.core.hold_app_storage(&caller, ())?;
    let stale = app.core.hold_app_storage(&caller, ())?;
    let (id, _) = queue_save(
        &mut app.core,
        &caller,
        &provider,
        lease,
        &home,
        Folder::Documents,
        ARTICLE.to_vec(),
    )?;
    let row = open_activity(&mut app, &mut runtime)?;
    assert_eq!(row["phase"], "waiting");
    app.follow_activity_task(
        row["id"].as_str().unwrap(),
        row["revision"].as_u64().unwrap(),
    )?;
    assert!(app.core.close(caller.app()));
    assert!(app.core.tasks().history(&caller).is_err());
    assert!(queue_save(
        &mut app.core,
        &caller,
        &provider,
        stale,
        &home,
        Folder::Archive,
        ARTICLE.to_vec()
    )
    .is_err());
    let snapshot = app.core.tasks().snapshot(&provider, &id)?;
    assert_eq!(snapshot.status, Status::Cancelled);
    assert_eq!(app.core.tasks().history(&provider)?, vec![snapshot]);
    drop(lock);
    app.close(&mut runtime);
    let mut reopened = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces)?;
    let result = open_activity(&mut reopened, &mut runtime)?;
    assert_eq!(result["id"], row["id"]);
    assert_eq!(result["phase"], "cancelled");
    assert_eq!(
        reopened.workspace_state(&runtime)["activityWatch"]["updated"],
        true
    );
    assert_eq!(reopened.take_activity_completion()?, None);
    assert!(storage::files(&home).unwrap().is_empty());
    reopened.close(&mut runtime);
    Ok(())
}

fn publish(root: &Path, stage: String) -> Result<(), String> {
    let use_release = stage == "release-bound";
    let check_recovery = stage == "bound-check";
    let stage = if use_release || check_recovery {
        "bound".to_owned()
    } else {
        stage
    };
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(
        &mut runtime,
        if use_release {
            release_sources()?
        } else {
            dashboard_sources()
        },
        StorageSpaces::unified(root),
    )?;
    let provider = app.apps[&FILES].subject.clone();
    let caller = app.apps[&BOARD].subject.clone();
    let recovery_access = app.save_recovery_access();
    let core = &mut app.core;
    let storage = core.hold_app_storage(&caller, ())?;
    let files_state = core.data_dir(&provider)?;
    if check_recovery {
        fs::write(
            root.join("files-state.json"),
            serde_json::to_vec(&files_state).unwrap(),
        )
        .unwrap();
    }
    let mut writer = writer(core.home_root(), &files_state);
    let owner = caller.clone();
    writer.authorized = Box::new(move || storage.permits(&owner));
    let name = writer
        .record
        .file
        .strip_prefix("Archive/")
        .unwrap()
        .to_owned();
    let directory = Folder::Archive.directory(core.home_root()).unwrap();
    let approved = core.authorize_save(&caller, &provider, &directory, &name)?;
    let (admit, admission) = mpsc::channel();
    let binding_scope = scope(&writer.home, &writer.record, &caller, &provider);
    if stage == "bound" {
        writer.admission = Some(admission);
    }
    let (release, observed) = mpsc::channel();
    let id = core.tasks().save_with_journal(
        &caller,
        &provider,
        &approved,
        &name,
        ARTICLE.to_vec(),
        Some(Box::new(Interrupt {
            writer,
            stage,
            observed,
        })),
    )?;
    let _ = admit.send(Binding::new(
        id.clone(),
        &binding_scope,
        recovery_access,
    ));
    let mut watch = core.tasks().watch(&provider, &id)?;
    let initial = watch.recv_timeout(WAIT)?;
    assert!(!initial.is_terminal());
    assert!(app.take_activity_completion().is_err());
    let row = if use_release {
        release_click(&mut app, &mut runtime, "nav-activity")?;
        app.workspace_state(&runtime)["tasks"][0].clone()
    } else {
        open_activity(&mut app, &mut runtime)?
    };
    let label = row["id"].as_str().unwrap();
    assert_eq!(label, &id.as_str()[..8]);
    assert_eq!(row["phase"], "waiting");
    assert!(app
        .follow_activity_task(id.as_str(), initial.revision)
        .is_err());
    assert!(app
        .follow_activity_task(label, initial.revision + 1)
        .is_err());
    assert_eq!(app.take_activity_completion()?, None);
    app.follow_activity_task(label, row["revision"].as_u64().unwrap())?;
    assert_eq!(app.take_activity_completion()?, None);
    fs::write(
        root.join("observer.json"),
        serde_json::to_vec(&initial).unwrap(),
    )
    .unwrap();
    // Disconnect the UI before the abrupt provider exit. The Core worker
    // retains its own save authorization and runs without any VM targets.
    crate::close_targets(&mut runtime, app.apps.values().map(|app| app.target))?;
    drop(runtime);
    release.send(()).unwrap();
    Err(format!("worker missed checkpoint: {:?}", watch.wait(WAIT)))
}

fn recover(root: &Path, scenario: &str) -> Result<Value, String> {
    let expected = match scenario {
        "changed" => "unknown",
        "preexisting" => "recovered",
        status => status,
    };
    let observed: Snapshot =
        serde_json::from_slice(&fs::read(root.join("observer.json")).unwrap()).unwrap();
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(
        &mut runtime,
        dashboard_sources(),
        StorageSpaces::unified(root),
    )?;
    app.open_app(FILES)?;
    let files = app.provider_payload(FILES)?.unwrap();
    assert_eq!(files["receipt"]["status"], expected);
    assert!(files["task"].is_null() && !app.saving());
    assert!(app.take_activity_completion().is_err());
    let row = open_activity(&mut app, &mut runtime)?;
    assert_eq!(row["phase"], "unknown");
    let label = row["id"].as_str().unwrap();
    assert_eq!(label, &observed.id.as_str()[..8]);
    assert!(!row.to_string().contains(observed.id.as_str()));
    let first_open = !root.join("first.json").exists();
    // Files can verify content independently. That does not establish which
    // task published it or authorize disclosing its receipt to the Shell.
    let activity = app.workspace_state(&runtime);
    let latest = &activity["latestSave"];
    assert_eq!(latest["status"], expected);
    let summary = json!([&row, latest, &activity["activityWatch"]]).to_string();
    for private in [
        observed.id.as_str(),
        &sha256_hex(ARTICLE),
        "Archive/",
        "article-",
    ] {
        assert!(!summary.contains(private));
    }
    let watch = &activity["activityWatch"];
    assert_eq!(watch["selected"], label);
    assert_eq!(watch["updated"], first_open);
    assert_eq!(watch["error"], false);
    assert_eq!(app.take_activity_completion()?, None);
    let provider = &app.apps[&FILES].subject;
    let tasks = app.core.tasks();
    assert!(tasks.recovery_issues().is_empty());
    let snapshot = tasks.snapshot(provider, &observed.id)?;
    assert_eq!(snapshot.status, Status::Failed(SaveError::UnknownOutcome));
    assert!(snapshot.revision > observed.revision);
    assert_eq!(
        tasks.history(provider)?.as_slice(),
        std::slice::from_ref(&snapshot)
    );
    let state = app.core.data_dir(provider)?.join(LAST_SAVE);
    let journal = fs::read(state).unwrap();
    let record: LastSave = serde_json::from_slice(&journal).unwrap();
    let destination = app.core.home_root().join(&record.file);
    let entries = fs::read_dir(destination.parent().unwrap()).unwrap().count();
    let modified = destination.metadata().and_then(|meta| meta.modified()).ok();
    if scenario == "changed" {
        assert_eq!(entries, 1);
        assert_eq!(fs::read(destination).unwrap(), changed_article());
    } else if expected == "unknown" {
        assert_eq!(entries, 0);
        assert!(!destination.try_exists().unwrap());
    } else {
        assert_eq!(entries, 1);
        assert_eq!(fs::read(destination).unwrap(), ARTICLE);
        assert_eq!(files["receipt"]["sha256"], sha256_hex(ARTICLE));
        assert_eq!(files["receipt"]["bytes"], ARTICLE.len());
    }
    app.close(&mut runtime);
    Ok(
        json!({"snapshot":snapshot, "receipt":files["receipt"], "journal":journal, "modified":modified}),
    )
}

fn child(root: &Path, stage: &str, expected_exit: impl Into<Option<i32>>) -> u32 {
    let expected_exit = expected_exit.into();
    let mut child = process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "save::tests::restart::process_exit_reopens_one_terminal_task_without_replaying_the_save"])
        .env(CHILD, root)
        .env(STAGE, stage)
        .spawn().unwrap();
    let deadline = Instant::now() + 3 * WAIT;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let code = expected_exit.expect("recovery exited before the verification marker");
            assert_eq!(status.code(), Some(code), "checkpoint {stage}");
            return child.id();
        }
        if expected_exit.is_none() && root.join(VERIFIED).is_file() {
            child.kill().unwrap();
            assert!(!child.wait().unwrap().success());
            return child.id();
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("Files process timed out at {stage}");
        }
        thread::sleep(Duration::from_millis(15));
    }
}

fn changed_article() -> Vec<u8> {
    let mut bytes = ARTICLE.to_vec();
    bytes[0] ^= 1;
    bytes
}

#[test]
fn matching_content_is_not_proof_of_publication_and_replacement_stays_unknown() -> Result<(), String>
{
    for scenario in ["preexisting", "changed"] {
        let root = tempfile::tempdir().unwrap();
        let home = StorageSpaces::unified(root.path()).home_root;
        let file = home.join(format!(
            "Archive/article-{}.txt",
            &sha256_hex(ARTICLE)[..16]
        ));
        if scenario == "preexisting" {
            // The writer never got past intent. Identical bytes already existed.
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, ARTICLE).unwrap();
            child(root.path(), "intent", EXIT);
        } else {
            child(root.path(), "published", EXIT);
            assert_eq!(fs::read(&file).unwrap(), ARTICLE);
            fs::write(&file, changed_article()).unwrap();
        }
        let before = file.metadata().unwrap().modified().unwrap();
        child(root.path(), &format!("recover-{scenario}"), 0);
        let first: Value =
            serde_json::from_slice(&fs::read(root.path().join("first.json")).unwrap()).unwrap();
        assert_eq!(recover(root.path(), scenario)?, first);
        assert_eq!(file.metadata().unwrap().modified().unwrap(), before);
    }
    Ok(())
}

#[test]
fn process_exit_reopens_one_terminal_task_without_replaying_the_save() -> Result<(), String> {
    if let Some(root) = std::env::var_os(CHILD) {
        let root = Path::new(&root);
        let stage = std::env::var(STAGE).unwrap();
        if let Some(case) = stage.strip_prefix("mismatch-bound-") {
            return inspect_bound_mismatch(root, case);
        }
        if let Some(stage) = stage.strip_prefix("verify-bound-") {
            return verify_bound_recovery(root, stage);
        }
        if let Some(expected) = stage.strip_prefix("recover-") {
            let first = recover(root, expected)?;
            fs::write(root.join("first.json"), serde_json::to_vec(&first).unwrap()).unwrap();
            return Ok(());
        }
        return publish(root, stage);
    }
    for (stage, expected) in [
        ("intent", "unknown"),
        ("published", "recovered"),
        ("uncertain", "recovered"),
        ("receipt", "saved"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let writer = child(root.path(), stage, EXIT);
        let reader = child(root.path(), &format!("recover-{expected}"), 0);
        let first: Value =
            serde_json::from_slice(&fs::read(root.path().join("first.json")).unwrap()).unwrap();
        assert_eq!(recover(root.path(), expected)?, first);
        println!("Files {stage}, writer {writer} exit {EXIT}, recovery {reader}, reopen {}, receipt {expected}, resumed once without duplicate, terminal task revision {}", process::id(), first["snapshot"]["revision"]);
    }
    Ok(())
}

fn verify_bound_recovery(root: &Path, stage: &str) -> Result<(), String> {
    let observed: Snapshot =
        serde_json::from_slice(&fs::read(root.join("observer.json")).unwrap()).unwrap();
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(
        &mut runtime,
        dashboard_sources(),
        StorageSpaces::unified(root),
    )?;
    let files = app.apps[&FILES].subject.clone();
    let board = app.apps[&BOARD].subject.clone();
    let state = app.core.data_dir(&files)?;
    let record = read_record(&state).unwrap().unwrap();
    let task = &record.binding.as_ref().unwrap().task;
    assert_eq!(task, &observed.id);
    let snapshot = app.core.tasks().snapshot(&files, task)?;
    assert_eq!(snapshot.status, Status::Failed(SaveError::UnknownOutcome));
    assert_eq!(app.core.tasks().history(&files)?, vec![snapshot.clone()]);
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));

    if stage == "foreign" {
        let selected: Value =
            serde_json::from_slice(&fs::read(state.join("activity-save.json")).unwrap()).unwrap();
        assert_eq!(selected["task"], serde_json::to_value(task).unwrap());
        let cursor: TaskCursor = serde_json::from_value(selected["cursor"].clone()).unwrap();
        assert_eq!(app.core.tasks().snapshot(&board, task)?, snapshot);
        let error = app
            .core
            .tasks()
            .resume(&board, task, &cursor)
            .err()
            .expect("Board must not consume the original Files checkpoint");
        assert!(error.contains("RESYNC_REQUIRED"));
        let home = app.root.clone();
        assert_eq!(
            record.bound_status(&mut app.core, &home, &files),
            Some(Status::Failed(SaveError::UnknownOutcome))
        );
        assert!(record.bound_status(&mut app.core, &home, &board).is_none());
    } else {
        if stage == "exit" {
            super::super::activity::AFTER_BOUND_VERIFICATION
                .with(|hook| {
                    hook.set(Some(|| {
                        let root = PathBuf::from(std::env::var_os(CHILD).unwrap());
                        fs::write(root.join(VERIFIED), []).unwrap();
                        // The parent stops this process while the result is still unconsumed.
                        loop {
                            thread::park();
                        }
                    }));
                });
        }
        let row = open_activity(&mut app, &mut runtime)?;
        assert_eq!(row["id"], &task.as_str()[..8]);
        assert_eq!(row["phase"], "unknown");
        assert_eq!(row["revision"], snapshot.revision);
        let view = app.workspace_state(&runtime);
        assert_eq!(
            view["latestSave"],
            json!({"status":"recovered","bytes":ARTICLE.len()})
        );
        assert_eq!(view["activityWatch"]["updated"], stage == "once");
        assert_eq!(view["activityWatch"]["error"], false);
        assert_eq!(app.take_activity_completion()?, None);
        assert_eq!(app.core.tasks().history(&files)?, vec![snapshot]);
    }
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn bound_recovery_restarts_during_verification_without_rewriting_publication() {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    child(root, "bound-check", EXIT);

    let files_state: PathBuf =
        serde_json::from_slice(&fs::read(root.join("files-state.json")).unwrap()).unwrap();
    let journal = files_state.join(LAST_SAVE);
    let checkpoint = files_state.join("activity-save.json");
    let original_journal = fs::read(&journal).unwrap();
    let pending = fs::read(&checkpoint).unwrap();
    let record = read_record(&files_state).unwrap().unwrap();
    assert!(matches!(record.result, Some(Receipt::Saved { .. })));
    let home = StorageSpaces::unified(root).home_root;
    let target = home.join(&record.file);
    let before = target.metadata().unwrap();
    let assert_unchanged = || {
        assert_eq!(fs::read(&target).unwrap(), ARTICLE);
        assert_eq!(fs::read(&journal).unwrap(), original_journal);
        assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
        let after = target.metadata().unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        assert_eq!(
            after.permissions().readonly(),
            before.permissions().readonly()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!((after.dev(), after.ino()), (before.dev(), before.ino()));
            assert_eq!(
                (after.ctime(), after.ctime_nsec()),
                (before.ctime(), before.ctime_nsec())
            );
            assert_eq!(after.mode(), before.mode());
        }
    };

    child(root, "verify-bound-exit", None);
    assert_eq!(fs::read(&checkpoint).unwrap(), pending);
    assert_unchanged();

    child(root, "verify-bound-foreign", 0);
    assert_eq!(fs::read(&checkpoint).unwrap(), pending);
    assert_unchanged();

    child(root, "verify-bound-once", 0);
    let consumed = fs::read(&checkpoint).unwrap();
    assert_ne!(consumed, pending);
    assert_unchanged();

    child(root, "verify-bound-again", 0);
    assert_eq!(fs::read(&checkpoint).unwrap(), consumed);
    assert_unchanged();
}

fn change_save_connection(
    app: &mut Workspace,
    runtime: &mut Runtime,
    change: &str,
) -> Result<(), String> {
    let input = gesture(
        app,
        &format!("provider-save-{change}"),
        json!({"action":"provider_access","capability":"save","change":change}),
    );
    app.dispatch(runtime, &[input])?;
    let Some(crate::DesktopRequest::ProviderAccess(request)) = app.take_desktop_request() else {
        return Err("expected the host-managed Save decision".into());
    };
    app.apply_provider_access(runtime, request)
}

fn inspect_bound_mismatch(root: &Path, case: &str) -> Result<(), String> {
    use crate::provider_access::Link::Save;

    let spaces = StorageSpaces::unified(root);
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces.clone())?;
    let board = app.apps[&BOARD].subject.clone();
    let files = app.apps[&FILES].subject.clone();
    let state = app.core.data_dir(&files)?;
    let record = read_record(&state).unwrap().unwrap();
    let binding = record.binding.as_ref().unwrap();
    let checkpoint = state.join("activity-save.json");
    let original_cursor = fs::read(&checkpoint).unwrap();
    let selected: Value = serde_json::from_slice(&original_cursor).unwrap();
    assert_eq!(
        selected["task"],
        serde_json::to_value(&binding.task).unwrap()
    );
    let cursor: TaskCursor = serde_json::from_value(selected["cursor"].clone()).unwrap();

    match case {
        "version" => {
            let (installation, version): (String, u64) =
                serde_json::from_slice(&fs::read(root.join("original-role.json")).unwrap())
                    .unwrap();
            assert_eq!(files.installation(), installation);
            assert_eq!(files.version(), version + 1);
            let home = app.root.clone();
            assert!(record.bound_status(&mut app.core, &home, &files).is_none());
        }
        "picker" => {
            let original = access_stamp(&app.core, &board, &files);
            assert_eq!(app.save_recovery_access(), binding.access);
            let gateway = app.core.gateway(&files)?;
            gateway.revoke(files.generation(), "file.picker")?;
            assert!(access_stamp(&app.core, &board, &files).is_none());
            gateway.restore_file_requests(files.generation())?;
            let restored = access_stamp(&app.core, &board, &files);
            assert!(restored.is_some());
            assert_ne!(restored, original);
        }
        "connection" => {
            app.set_desktop_context(
                &mut runtime,
                crate::DesktopContext {
                    platform: "linux".into(),
                    provider_access_available: true,
                    ..crate::DesktopContext::default()
                },
            )?;
            let nav = gesture(
                &app,
                "nav-apps",
                json!({"action":"workspace","section":"apps"}),
            );
            app.dispatch(&mut runtime, &[nav])?;
            assert!(app.provider_allowed(Save));
            let original_decisions = access_stamp(&app.core, &board, &files);
            assert_eq!(app.save_recovery_access(), binding.access);
            for (change, allowed) in [("revoke", false), ("allow", false), ("confirm", true)] {
                change_save_connection(&mut app, &mut runtime, change)?;
                assert_eq!(app.provider_allowed(Save), allowed);
                assert_eq!(access_stamp(&app.core, &board, &files), original_decisions);
                assert_eq!(app.save_recovery_access().is_some(), allowed);
            }
            assert_ne!(app.save_recovery_access(), binding.access);
        }
        _ => panic!("invalid mismatch case"),
    }

    if case != "version" {
        app.close(&mut runtime);
        app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces)?;
        let restarted_files = &app.apps[&FILES].subject;
        assert_eq!(restarted_files.installation(), files.installation());
        assert_eq!(restarted_files.version(), files.version());
        assert!(app.provider_allowed(Save));
    }
    let files = app.apps[&FILES].subject.clone();
    assert_eq!(app.core.data_dir(&files)?, state);
    assert_eq!(fs::read(&checkpoint).unwrap(), original_cursor);
    let tasks = app.core.tasks();
    let snapshot = tasks.snapshot(&files, &binding.task)?;
    assert_eq!(snapshot.status, Status::Failed(SaveError::UnknownOutcome));
    assert!(tasks.resume(&files, &binding.task, &cursor).is_ok());
    let row = open_activity(&mut app, &mut runtime)?;
    assert_eq!(row["id"], &binding.task.as_str()[..8]);
    assert_eq!(row["revision"], snapshot.revision);
    assert_eq!(row["phase"], "unknown");
    let view = app.workspace_state(&runtime);
    let status = json!({
        "receipt": view["latestSave"]["status"],
        "updated": view["activityWatch"]["updated"],
        "checkpoint_changed": fs::read(&checkpoint).unwrap() != original_cursor,
    });
    assert_eq!(app.core.tasks().history(&files)?, vec![snapshot]);
    fs::write(
        root.join("mismatch-result.json"),
        serde_json::to_vec(&status).unwrap(),
    )
    .unwrap();
    app.close(&mut runtime);
    Ok(())
}

fn assert_bound_mismatch(case: &str) -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    child(root, "bound-check", EXIT);
    let spaces = StorageSpaces::unified(root);
    // Finish only Core's one-time Accepted → Unknown transition before comparing journals.
    {
        let mut core = Core::open_spaces(spaces.clone())?;
        if case == "version" {
            let old = crate::activate_core_app(&mut core, crate::APPS[FILES])?;
            let mut manifest = crate::bundled_manifest(old.app())?;
            assert_eq!(manifest.version, old.version());
            manifest.version += 1;
            let bytes = manifest.pack(b"file-manager:file-manager:foundation")?;
            core.import_package(&bytes, &sha256_hex(&bytes))?;
            fs::write(
                root.join("original-role.json"),
                serde_json::to_vec(&(old.installation(), old.version())).unwrap(),
            )
            .unwrap();
        }
    }
    let state: PathBuf =
        serde_json::from_slice(&fs::read(root.join("files-state.json")).unwrap()).unwrap();
    let record = read_record(&state).unwrap().unwrap();
    let task = record.binding.unwrap().task;
    let target = spaces.home_root.join(record.file);
    let task_dir = spaces.system_root.join("tasks");
    let paths = [
        target.clone(),
        state.join(LAST_SAVE),
        task_dir.join(format!("{}.json", task.as_str())),
    ];
    let stamp = |path: &Path| {
        let metadata = path.metadata().unwrap();
        #[cfg(unix)]
        let unix = {
            use std::os::unix::fs::MetadataExt;
            (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
                metadata.mode(),
            )
        };
        #[cfg(not(unix))]
        let unix = ();
        (
            fs::read(path).unwrap(),
            metadata.modified().unwrap(),
            metadata.permissions().readonly(),
            unix,
        )
    };
    let before: Vec<_> = paths.iter().map(|path| stamp(path)).collect();
    assert_eq!(before[0].0, ARTICLE);
    let task_files = fs::read_dir(&task_dir).unwrap().count();
    child(root, &format!("mismatch-bound-{case}"), 0);
    assert_eq!(fs::read_dir(&task_dir).unwrap().count(), task_files);
    assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
    for (path, before) in paths.iter().zip(before) {
        assert_eq!(stamp(path), before, "original target or journal changed");
    }
    let result: Value =
        serde_json::from_slice(&fs::read(root.join("mismatch-result.json")).unwrap()).unwrap();
    println!("{case}: {result}; target and publication/task journals unchanged");
    assert_eq!(
        result["receipt"], "unknown",
        "old request exposed a verified result"
    );
    Ok(())
}

#[test]
fn bound_recovery_rejects_new_files_role_version() -> Result<(), String> {
    assert_bound_mismatch("version")
}

#[test]
fn bound_recovery_rejects_restored_picker_decision() -> Result<(), String> {
    assert_bound_mismatch("picker")
}

#[test]
fn bound_recovery_rejects_regranted_save_connection() -> Result<(), String> {
    assert_bound_mismatch("connection")
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation"]
fn release_files_shows_verified_content_without_claiming_a_successful_save() -> Result<(), String> {
    use crate::{permissions::gesture, Sources};
    let root = tempfile::tempdir().unwrap();
    child(root.path(), "uncertain", EXIT);
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(
        &repo.join("dist"),
        "release",
        &repo.join("apps/foundation/welcome.xml"),
    )?;
    let mut runtime = Runtime::new(root.path().join("vm"), WAIT)?;
    let mut app =
        Workspace::start_with_spaces(&mut runtime, sources, StorageSpaces::unified(root.path()))?;
    let mut open = gesture(&app, "nav-files", Value::Null);
    open.public_id = Some("nav-files".into());
    open.value = None;
    app.dispatch(&mut runtime, &[open])?;
    let receipt = app
        .scene()
        .find_by_public_id("file-receipt")
        .expect("Files receipt");
    let text = app.scene().text_content(receipt);
    assert!(text.contains("Content verified after interruption"));
    assert!(text.contains("Original save unconfirmed"));
    println!("Files receipt in mounted release scene: {text}");
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn a_missing_selection_cannot_preserve_changed_content_or_start_a_recovery() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    child(root, "bound", EXIT);
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(
        &mut runtime,
        dashboard_sources(),
        StorageSpaces::unified(root),
    )?;
    let files = app.apps[&FILES].subject.clone();
    let state = app.core.data_dir(&files)?;
    let journal = state.join(LAST_SAVE);
    let original = fs::read(&journal).unwrap();
    let record = read_record(&state).unwrap().unwrap();
    let file = app.core.home_root().join(&record.file);
    let index = state.join("activity-save.json");
    let row = open_activity(&mut app, &mut runtime)?;
    assert_eq!(row["phase"], "unknown");
    let selected = fs::read(&index).unwrap();
    let recovered = json!({"status":"recovered","bytes":ARTICLE.len()});
    assert_eq!(app.workspace_state(&runtime)["latestSave"], recovered);

    fs::remove_file(&index).unwrap();
    app.restore_activity_row();
    assert_eq!(app.workspace_state(&runtime)["latestSave"], recovered);
    assert!(!index.exists());
    fs::write(&file, changed_article()).unwrap();
    app.restore_activity_row();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert_eq!(fs::read(&file).unwrap(), changed_article());

    // Restoring just the bytes cannot recover an unfollowed result.
    fs::write(&file, ARTICLE).unwrap();
    app.restore_activity_row();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    fs::write(&index, selected).unwrap();
    app.restore_activity_row();
    let state = app.workspace_state(&runtime);
    assert_eq!(state["latestSave"], recovered);
    assert_eq!(state["activityWatch"]["updated"], false);

    // A stale click cannot replace the observer. Its failure cannot leave
    // an obsolete receipt on display once the underlying file changes.
    let selection = fs::read(&index).unwrap();
    let label = row["id"].as_str().unwrap();
    let stale = row["revision"].as_u64().unwrap() + 1;
    assert!(app.follow_activity_task(label, stale).is_err());
    assert_eq!(app.workspace_state(&runtime)["latestSave"], recovered);
    fs::write(&file, changed_article()).unwrap();
    assert!(app.follow_activity_task(label, stale).is_err());
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    fs::write(&file, ARTICLE).unwrap();
    assert!(app.follow_activity_task(label, stale).is_err());
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert_eq!(fs::read(index).unwrap(), selection);
    assert_eq!(fs::read(&journal).unwrap(), original);
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn a_damaged_selection_cannot_hide_revocation_of_a_recovered_save() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    child(root, "bound", EXIT);
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(
        &mut runtime,
        dashboard_sources(),
        StorageSpaces::unified(root),
    )?;
    let files = app.apps[&FILES].subject.clone();
    let index = app.core.data_dir(&files)?.join("activity-save.json");
    open_activity(&mut app, &mut runtime)?;
    assert!(matches!(app.receipt, Some(Receipt::Recovered { .. })));
    fs::write(&index, b"{").unwrap();
    app.restore_activity_row();
    assert!(app.dashboard.activity.error);
    assert!(matches!(app.receipt, Some(Receipt::Recovered { .. })));

    let board = app.apps[&BOARD].subject.clone();
    app.core
        .exchange()
        .revoke(&board, &files, crate::Operation::Save, 1);
    app.restore_activity_row();
    assert!(app.dashboard.activity.error);
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert_eq!(fs::read(&index).unwrap(), b"{");
    assert_eq!(app.core.tasks().history(&files)?.len(), 1);
    app.close(&mut runtime);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn failed_selection_commit_keeps_a_verified_save_unconfirmed() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    child(root, "bound", EXIT);
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(
        &mut runtime, dashboard_sources(), StorageSpaces::unified(root),
    )?;
    let files = app.apps[&FILES].subject.clone();
    let state = app.core.data_dir(&files)?;
    let index = state.join("activity-save.json");
    let pending = fs::read(&index).unwrap();
    let guard = File::open(&state).unwrap();
    guard.try_lock().unwrap();
    open_activity(&mut app, &mut runtime)?;
    assert!(app.take_activity_completion().is_err());
    assert_eq!(fs::read(&index).unwrap(), pending);
    // A concurrent fork can retain the same open file description until exec.
    guard.unlock().unwrap();
    drop(guard);

    storage::block_next_replace(&index);
    assert!(app.take_activity_completion().is_err());
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert!(app.recovered_task.is_none());
    fs::remove_dir(&index).unwrap();
    fs::rename(index.with_extension("backup"), &index).unwrap();
    assert_eq!(fs::read(&index).unwrap(), pending);
    assert!(app.take_activity_completion()?.is_some());
    assert!(matches!(app.receipt, Some(Receipt::Recovered { .. })));
    assert!(app.take_activity_completion()?.is_none());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn activity_recovers_only_the_followed_publication_with_live_authority() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    child(root, "bound", EXIT);
    let spaces = StorageSpaces::unified(root);
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces)?;
    let files = app.apps[&FILES].subject.clone();
    let state = app.core.data_dir(&files)?;
    let journal = state.join(LAST_SAVE);
    let original = fs::read(&journal).unwrap();
    let record = read_record(&state).unwrap().unwrap();
    let task = record.binding.as_ref().unwrap().task.clone();
    let file = app.core.home_root().join(&record.file);
    let before = file.metadata().unwrap().modified().unwrap();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    let row = open_activity(&mut app, &mut runtime)?;
    assert_eq!(row["phase"], "unknown");
    assert_eq!(row["id"], &task.as_str()[..8]);
    let view = app.workspace_state(&runtime);
    assert_eq!(
        view["latestSave"],
        json!({"status":"recovered","bytes":ARTICLE.len()})
    );
    assert_eq!(view["activityWatch"]["updated"], true);
    let binding = record.binding.as_ref().unwrap();
    for private in [
        task.as_str(),
        &binding.scope,
        binding.access.as_deref().unwrap(),
        &record.file,
        &record.sha256,
    ] {
        assert!(!view.to_string().contains(private));
    }
    assert_eq!(app.take_activity_completion()?, None);
    assert_eq!(fs::read(&journal).unwrap(), original);
    assert_eq!(file.metadata().unwrap().modified().unwrap(), before);
    let board = app.apps[&BOARD].subject.clone();
    app.core
        .exchange()
        .revoke(&board, &files, crate::Operation::Save, 1);
    app.restore_activity_row();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    app.close(&mut runtime);
    let mut app = Workspace::start_with_spaces(
        &mut runtime,
        dashboard_sources(),
        StorageSpaces::unified(root),
    )?;
    let files = app.apps[&FILES].subject.clone();
    assert_eq!(open_activity(&mut app, &mut runtime)?["phase"], "unknown");
    assert!(matches!(app.receipt, Some(Receipt::Recovered { .. })));
    assert_eq!(
        app.workspace_state(&runtime)["activityWatch"]["updated"],
        false
    );
    fs::write(&file, changed_article()).unwrap();
    app.restore_activity_row();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert_eq!(fs::read(&file).unwrap(), changed_article());
    assert_eq!(app.recovered_task.as_ref(), Some(&task));
    fs::write(&file, ARTICLE).unwrap();
    #[cfg(unix)]
    {
        let alias = root.join("alias");
        fs::hard_link(&file, &alias).unwrap();
        app.restore_activity_row();
        assert!(matches!(app.receipt, Some(Receipt::Unknown)));
        fs::remove_file(alias).unwrap();
    }
    let mut altered = record;
    let key = scope(
        &app.core.home_root().canonicalize().unwrap(),
        &altered,
        &app.apps[&BOARD].subject,
        &files,
    );
    altered.binding = Some(Binding::new(task.clone(), &key, None));
    fs::write(&journal, serde_json::to_vec(&altered).unwrap()).unwrap();
    app.restore_activity_row();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    altered = serde_json::from_slice(&original).unwrap();
    altered.result = None;
    fs::write(&journal, serde_json::to_vec(&altered).unwrap()).unwrap();
    app.restore_activity_row();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    altered = serde_json::from_slice(&original).unwrap();
    altered.binding.as_mut().unwrap().scope.clear();
    fs::write(&journal, serde_json::to_vec(&altered).unwrap()).unwrap();
    app.restore_activity_row();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    fs::write(&journal, &original).unwrap();
    app.restore_activity_row();
    assert!(matches!(app.receipt, Some(Receipt::Recovered { .. })));
    app.core
        .gateway(&files)?
        .set_os_denied(files.generation(), "file.picker", true)?;
    app.restore_activity_row();
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    app.core
        .gateway(&files)?
        .set_os_denied(files.generation(), "file.picker", false)?;
    app.restore_activity_row();
    // Clearing the OS block does not reinstate the revoked decision.
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert_eq!(fs::read(&journal).unwrap(), original);
    assert_eq!(fs::read(&file).unwrap(), ARTICLE);
    assert_eq!(app.core.tasks().history(&files)?.len(), 1);
    app.close(&mut runtime);
    Ok(())
}

fn release_sources() -> Result<crate::Sources, String> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    crate::Sources::load(
        &repo.join("dist"),
        "release",
        &repo.join("apps/foundation/welcome.xml"),
    )
}

fn release_click(app: &mut Workspace, runtime: &mut Runtime, id: &str) -> Result<(), String> {
    let mut event = gesture(app, id, Value::Null);
    event.public_id = Some(id.into());
    event.value = None;
    app.dispatch(runtime, &[event])?;
    Ok(())
}

// Real writer exit after Files.finish and before Core.complete. This checks
// mounted release Scenes with injected clicks, not native window input.
#[test]
#[ignore = "requires node tools/build.mjs --foundation"]
fn release_followed_save_after_provider_publication() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    let writer = child(root, "release-bound", EXIT);
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut previous = None;
    let spaces = StorageSpaces::unified(root);
    let path = spaces.home_root.join(format!(
        "Archive/article-{}.txt",
        &sha256_hex(ARTICLE)[..16]
    ));
    let observed: Snapshot =
        serde_json::from_slice(&fs::read(root.join("observer.json")).unwrap()).unwrap();
    let accepted = spaces
        .system_root
        .join("tasks")
        .join(format!("{}.json", observed.id.as_str()));
    let disk: Value = serde_json::from_slice(&fs::read(accepted).unwrap()).unwrap();
    assert_eq!(disk["snapshot"]["status"], "Accepted");
    for case in ["verified", "reopened", "changed", "restored", "revoked"] {
        if case == "changed" {
            fs::write(&path, changed_article()).unwrap();
        } else if case == "restored" {
            fs::write(&path, ARTICLE).unwrap();
        }
        let bytes = fs::read(&path).unwrap();
        assert_eq!(
            bytes,
            if case == "changed" {
                changed_article()
            } else {
                ARTICLE.to_vec()
            }
        );
        let time = path.metadata().unwrap().modified().unwrap();
        let sources = release_sources()?;
        let mut app =
            Workspace::start_with_spaces(&mut runtime, sources, StorageSpaces::unified(root))?;
        let files = app.apps[&FILES].subject.clone();
        let journal = app.core.data_dir(&files)?.join(LAST_SAVE);
        let raw = fs::read(&journal).unwrap();
        let record: LastSave = serde_json::from_slice(&raw).unwrap();
        let task = record.binding.unwrap().task;
        assert_eq!(task, observed.id);
        assert_eq!(path, app.core.home_root().join(record.file));
        if case == "revoked" {
            app.core.exchange().revoke(
                &app.apps[&BOARD].subject,
                &files,
                crate::Operation::Save,
                1,
            );
        }
        let text = |app: &Workspace, id: &str| {
            let scene = app.scene();
            scene.text_content(
                scene
                    .find_by_public_id(id)
                    .unwrap_or_else(|| panic!("missing {id}")),
            )
        };
        release_click(&mut app, &mut runtime, "nav-activity")?;
        let watch = if case == "verified" {
            "activity-watch-update"
        } else {
            "activity-watch-selected"
        };
        let line = text(&app, watch);
        assert!(line.ends_with(&format!("{} · Check Files", &task.as_str()[..8])));
        let activity = text(&app, "activity-result");
        let verified = !matches!(case, "changed" | "revoked");
        assert_eq!(
            activity,
            if verified {
                format!("Recovered after interruption · {} bytes", ARTICLE.len())
            } else {
                "Check Files".into()
            }
        );
        release_click(&mut app, &mut runtime, "activity-open-files")?;
        let receipt = text(&app, "file-receipt");
        assert!(receipt.contains(if verified {
            "Original save unconfirmed"
        } else {
            "Save unconfirmed"
        }));
        let rows = app.core.tasks().history(&files)?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, task);
        assert_eq!(rows[0].status, Status::Failed(SaveError::UnknownOutcome));
        assert_eq!(*previous.get_or_insert(rows[0].clone()), rows[0]);
        app.close(&mut runtime);
        assert_eq!(fs::read(journal).unwrap(), raw);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(path.metadata().unwrap().modified().unwrap(), time);
        println!(
            "writer={writer} reader={} {case}: {line} / {activity} / {receipt}",
            process::id()
        );
    }
    Ok(())
}

// FTR-ECO-002: the selected history row and Files' latest receipt are independent.
#[test]
#[ignore = "requires node tools/build.mjs --foundation"]
fn release_activity_paging_does_not_reassign_the_latest_receipt() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    let spaces = StorageSpaces::unified(root);
    let mut runtime = Runtime::new(root.join("vm"), WAIT)?;
    let mut app = Workspace::start_with_spaces(&mut runtime, release_sources()?, spaces.clone())?;
    let files = app.apps[&FILES].subject.clone();
    let board = app.apps[&BOARD].subject.clone();
    let home = app.core.home_root().to_owned();
    let submit = |core: &mut Core, bytes: Vec<u8>| -> Result<TaskId, String> {
        let lease = core.hold_app_storage(&board, ())?;
        Ok(queue_save(core, &board, &files, lease, &home, Folder::Documents, bytes)?.0)
    };

    // Exercise concurrent provider workers, not two simultaneous picker UIs.
    let lock = fs::File::create(home.join(".save.lock")).unwrap();
    lock.lock().unwrap();
    let a = submit(&mut app.core, ARTICLE.to_vec())?;
    let b = submit(&mut app.core, changed_article())?;
    let tasks = app.core.tasks();
    let mut watch = tasks.watch(&files, &a)?;
    assert!(!watch.recv_timeout(WAIT)?.is_terminal());
    let cursor = watch.cursor()?;
    assert!(tasks
        .resume(&files, &b, &cursor)
        .err()
        .unwrap()
        .contains("RESYNC_REQUIRED"));
    let mut other = tasks.watch(&files, &b)?;
    assert!(!other.recv_timeout(WAIT)?.is_terminal());
    let unread = other.cursor()?;
    drop(other);
    drop(lock);
    let first = tasks.watch(&files, &a)?.wait(WAIT)?;
    let second = tasks.watch(&files, &b)?.wait(WAIT)?;
    assert_eq!(first.id, a);
    assert_eq!(second.id, b);
    for (row, data) in [(&first, ARTICLE.to_vec()), (&second, changed_article())] {
        let Status::Succeeded(receipt) = &row.status else {
            panic!("missing save receipt")
        };
        assert_eq!(receipt.sha256, sha256_hex(&data));
        assert_eq!(
            fs::read(home.join("Documents").join(&receipt.name)).unwrap(),
            data
        );
    }
    let mut resumed = tasks.resume(&files, &a, &cursor)?;
    assert_eq!(resumed.take_initial()?.unwrap(), first);
    let consumed = resumed.cursor()?;
    assert!(tasks
        .resume(&files, &a, &consumed)?
        .take_initial()?
        .is_none());
    for _ in 0..8 {
        let id = submit(&mut app.core, ARTICLE.to_vec())?;
        assert_eq!(
            app.core.tasks().watch(&files, &id)?.wait(WAIT)?.status,
            Status::Failed(SaveError::Conflict)
        );
    }
    app.close(&mut runtime);

    // The next save is followed and interrupted after publication in another process.
    child(root, "release-bound", EXIT);
    let mut app = Workspace::start_with_spaces(&mut runtime, release_sources()?, spaces.clone())?;
    let provider = &app.apps[&FILES].subject;
    let tasks = app.core.tasks();
    assert!(tasks
        .resume(provider, &a, &consumed)?
        .take_initial()?
        .is_none());
    let mut missed = tasks.resume(provider, &b, &unread)?;
    assert_eq!(missed.take_initial()?.unwrap(), second);
    assert!(tasks
        .resume(provider, &b, &missed.cursor()?)?
        .take_initial()?
        .is_none());
    let text = |app: &Workspace, id: &str| {
        let scene = app.scene();
        scene.text_content(
            scene
                .find_by_public_id(id)
                .unwrap_or_else(|| panic!("missing {id}")),
        )
    };
    release_click(&mut app, &mut runtime, "nav-activity")?;
    assert_eq!(text(&app, "activity-count"), "11 tasks");
    assert!(text(&app, "activity-watch-update").ends_with("Check Files"));
    let latest = text(&app, "activity-result");
    assert!(latest.starts_with("Recovered after interruption"));
    let selected = &a.as_str()[..8];
    let button = format!("activity-follow-{selected}");
    release_click(&mut app, &mut runtime, "activity-next")?;
    for id in [&a, &b] {
        assert_eq!(
            text(&app, &format!("activity-follow-{}", &id.as_str()[..8])),
            "Select"
        );
    }
    release_click(&mut app, &mut runtime, "activity-filter")?;
    assert_eq!(text(&app, "activity-count"), "9 tasks");
    assert_eq!(text(&app, "activity-page"), "1 / 2");
    release_click(&mut app, &mut runtime, "activity-next")?;
    assert!(app.scene().find_by_public_id(&button).is_none());
    release_click(&mut app, &mut runtime, "activity-filter")?;
    assert_eq!(text(&app, "activity-page"), "2 / 2");
    release_click(&mut app, &mut runtime, &button)?;
    let line = format!("Selected · {selected} · Saved");
    assert_eq!(text(&app, "activity-watch-selected"), line);
    assert_eq!(text(&app, "activity-result"), latest);
    release_click(&mut app, &mut runtime, "activity-open-files")?;
    assert!(text(&app, "file-receipt").contains("Original save unconfirmed"));
    release_click(&mut app, &mut runtime, "nav-activity")?;
    assert_eq!(text(&app, "activity-result"), latest);
    assert_eq!(text(&app, "activity-watch-selected"), line);
    println!("11 tasks, 9 issues, {line}, latest {latest}");
    app.close(&mut runtime);
    let mut app = Workspace::start_with_spaces(&mut runtime, release_sources()?, spaces)?;
    release_click(&mut app, &mut runtime, "nav-activity")?;
    assert_eq!(text(&app, "activity-watch-selected"), line);
    assert!(app
        .scene()
        .find_by_public_id("activity-watch-update")
        .is_none());
    assert_eq!(app.take_activity_completion()?, None);
    // The cursor for an older row cannot initiate recovery on a fresh boot.
    assert_eq!(text(&app, "activity-result"), "Check Files");
    let rows = app.core.tasks().history(&app.apps[&FILES].subject)?;
    assert_eq!(rows.len(), 11);
    assert_eq!(rows[0].status, Status::Failed(SaveError::UnknownOutcome));
    for saved in [&first, &second] {
        assert_eq!(rows.iter().filter(|r| *r == saved).count(), 1);
    }
    let interrupted = &rows[0].id.as_str()[..8];
    release_click(
        &mut app,
        &mut runtime,
        &format!("activity-follow-{interrupted}"),
    )?;
    assert_eq!(text(&app, "activity-result"), latest);
    assert_eq!(app.take_activity_completion()?, None);
    app.core.exchange().revoke(
        &app.apps[&BOARD].subject,
        &app.apps[&FILES].subject,
        crate::Operation::Save,
        1,
    );
    release_click(&mut app, &mut runtime, "activity-next")?;
    release_click(&mut app, &mut runtime, &button)?;
    assert_eq!(text(&app, "activity-watch-selected"), line);
    assert_eq!(text(&app, "activity-result"), "Check Files");
    app.close(&mut runtime);
    Ok(())
}
