//! Spec: docs/rfcs/APPLICATION_TASK_EVENT_DESIGN.md (task admission and replay).
//! Independent processes exercise exit before acceptance and an unauthorized
//! read after a completed save whose caller has not consumed the result.
use cavetto_core::{
    app::{self, InstalledApp},
    exchange::{Exchange, Operation},
    execution::SourceGeneration,
    tasks::{
        admission::ReconnectChecks, AdmittedSave, SaveError, SaveJournal, Status, TaskCursor,
        TaskId, Tasks,
    },
    Core, Subject,
};
use cavetto_install::{sha256, SigningKey};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{BufReader, Write},
    path::{Path, PathBuf},
    process::{self, Command, ExitStatus},
    time::{Duration, Instant},
};

const PRE_ADMISSION_TEST: &str = "abandoned_reservation_never_enables_work_in_a_restarted_process";
const UNTRUSTED_RESUME_TEST: &str = "untrusted_restarted_process_cannot_read_a_completed_admission";
const CHECKPOINT: &str = "caller-checkpoint.json";
const OUTPUT: &str = "original.txt";
const CONTENT: &[u8] = b"D02 isolated completed save";
const CHILD_PROFILE: &str = "CAVETTO_TEST_D02_PROFILE";
const CHILD_PHASE: &str = "CAVETTO_TEST_D02_PHASE";
const EXIT_WITHOUT_REPLY: i32 = 73;

fn participant(profile: &Path, app: &str) -> SourceGeneration {
    SourceGeneration::prepare(app, app, 1, None, profile.join(app), &[])
        .unwrap()
        .0
}

fn child(profile: &Path, test: &str, phase: &str) -> (u32, ExitStatus) {
    let mut process = Command::new(env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD_PROFILE, profile)
        .env(CHILD_PHASE, phase)
        .spawn()
        .unwrap();
    (process.id(), process.wait().unwrap())
}

#[test]
fn abandoned_reservation_never_enables_work_in_a_restarted_process() {
    if let Some(profile) = env::var_os(CHILD_PROFILE) {
        run_child(Path::new(&profile));
        return;
    }

    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    let destination = root.join("destination");
    fs::create_dir(&destination).unwrap();

    let (original, dropped) = child(root, PRE_ADMISSION_TEST, "drop");
    assert_eq!(dropped.code(), Some(EXIT_WITHOUT_REPLY));
    assert_eq!(
        fs::read_dir(root.join("tasks").join("admissions"))
            .unwrap()
            .count(),
        1,
        "the original process must reach a durable reservation"
    );
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);

    let (restarted, observed) = child(root, PRE_ADMISSION_TEST, "observe");
    assert_ne!(original, restarted);
    assert!(observed.success(), "restarted read-only process failed");
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    println!("D02 before acceptance: two process IDs, no delivered TaskId, 0 publications");
}

fn run_child(profile: &Path) {
    let phase = env::var(CHILD_PHASE).unwrap();
    let caller = participant(profile, "d02-caller");
    let provider = participant(profile, "d02-provider");
    let mut tasks = Tasks::open(&profile.join("tasks")).unwrap();

    match phase.as_str() {
        "drop" => {
            let mut exchange = Exchange::default();
            exchange
                .register(provider.subject(), Operation::Save, 1)
                .unwrap();
            exchange
                .grant(caller.subject(), provider.subject(), Operation::Save, 1)
                .unwrap();
            let verify = save_authority(&exchange);
            let proposal = tasks
                .reserve_admission(caller.subject(), provider.subject(), &verify)
                .unwrap();
            tasks
                .admission_cursor(
                    caller.subject(),
                    &proposal,
                    caller.subject(),
                    provider.subject(),
                    &verify,
                )
                .unwrap();
            // The caller outside this process receives neither the candidate ID
            // nor its cursor. No provider acceptance or save has been requested.
            process::exit(EXIT_WITHOUT_REPLY);
        }
        "observe" => {
            assert!(tasks.recovery_issues().is_empty());
            assert!(tasks.history(caller.subject()).unwrap().is_empty());
            assert!(tasks.history(provider.subject()).unwrap().is_empty());
        }
        _ => panic!("unknown D02 phase"),
    }
}

fn save_authority(exchange: &Exchange) -> impl Fn(&Subject, &Subject) -> Option<[u8; 16]> + '_ {
    |caller, provider| {
        if exchange.has_grant(caller, provider, Operation::Save, 1) {
            exchange.save_epoch(caller, provider)
        } else {
            None
        }
    }
}

#[test]
fn untrusted_restarted_process_cannot_read_a_completed_admission() {
    if let Some(profile) = env::var_os(CHILD_PROFILE) {
        let profile = Path::new(&profile);
        match env::var(CHILD_PHASE).unwrap().as_str() {
            "complete" => complete_without_caller_read(profile),
            "deny-read" => reject_untrusted_read(profile),
            _ => panic!("unknown D02 phase"),
        }
        return;
    }

    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    let destination = root.join("destination");
    fs::create_dir(&destination).unwrap();

    let (original, completed) = child(root, UNTRUSTED_RESUME_TEST, "complete");
    assert_eq!(completed.code(), Some(EXIT_WITHOUT_REPLY));

    let checkpoint = root.join(CHECKPOINT);
    let committed = fs::read(&checkpoint).unwrap();
    let (id, _): (TaskId, TaskCursor) = serde_json::from_slice(&committed).unwrap();
    let cursor_modified = fs::metadata(&checkpoint).unwrap().modified().unwrap();
    let record = root.join("tasks").join(format!("{}.json", id.as_str()));
    let terminal = fs::read(&record).unwrap();
    let output = destination.join(OUTPUT);
    let output_modified = fs::metadata(&output).unwrap().modified().unwrap();
    assert_eq!(fs::read(&output).unwrap(), CONTENT);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);

    let (restarted, denied) = child(root, UNTRUSTED_RESUME_TEST, "deny-read");
    assert_ne!(original, restarted);
    assert!(denied.success(), "restarted reader must be denied");
    assert_eq!(fs::read(&checkpoint).unwrap(), committed);
    assert_eq!(
        fs::metadata(&checkpoint).unwrap().modified().unwrap(),
        cursor_modified
    );
    assert_eq!(fs::read(&record).unwrap(), terminal);
    assert_eq!(fs::read(&output).unwrap(), CONTENT);
    assert_eq!(
        fs::metadata(&output).unwrap().modified().unwrap(),
        output_modified
    );
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
}

fn complete_without_caller_read(profile: &Path) {
    let caller = participant(profile, "d02-caller");
    let provider = participant(profile, "d02-provider");
    complete_admitted_save(profile, caller.subject(), provider.subject(), None);
}

fn complete_admitted_save(
    profile: &Path,
    caller: &Subject,
    provider: &Subject,
    journal: Option<Box<dyn SaveJournal>>,
) -> ! {
    let mut exchange = Exchange::default();
    exchange.register(provider, Operation::Save, 1).unwrap();
    exchange.grant(caller, provider, Operation::Save, 1).unwrap();
    let verify = save_authority(&exchange);
    let mut tasks = Tasks::open(&profile.join("tasks")).unwrap();
    let id = tasks.reserve_admission(caller, provider, &verify).unwrap();
    let cursor = tasks
        .admission_cursor(caller, &id, caller, provider, &verify)
        .unwrap();
    let checkpoint = fs::File::create_new(profile.join(CHECKPOINT)).unwrap();
    serde_json::to_writer(&checkpoint, &(&id, &cursor)).unwrap();
    checkpoint.sync_all().unwrap();

    let provider_cursor = tasks
        .admission_cursor(provider, &id, caller, provider, &verify)
        .unwrap();
    tasks
        .accept_admission(&id, caller, provider, CONTENT.len(), &verify)
        .unwrap();
    let destination = profile.join("destination").canonicalize().unwrap();
    tasks
        .save_admitted_with_journal(
            &id,
            caller,
            provider,
            &verify,
            AdmittedSave {
                directory: &destination,
                name: OUTPUT,
                content: CONTENT.to_vec(),
                journal,
            },
        )
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some((result, _)) = tasks
            .read_admission_result(provider, &id, &provider_cursor, caller, provider, &verify)
            .unwrap()
        {
            assert_eq!(result.id, id);
            assert!(matches!(result.status, Status::Succeeded(_)));
            // Only the provider observed completion. The caller's cursor is still
            // at its original checkpoint when the process loses the reply.
            process::exit(EXIT_WITHOUT_REPLY);
        }
        assert!(Instant::now() < deadline, "admitted save did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn reject_untrusted_read(profile: &Path) {
    let checkpoint = BufReader::new(fs::File::open(profile.join(CHECKPOINT)).unwrap());
    let (id, committed): (TaskId, TaskCursor) = serde_json::from_reader(checkpoint).unwrap();
    let requester = participant(profile, "d02-untrusted");
    let other_provider = participant(profile, "d02-unrelated-provider");
    let requester = requester.subject();
    let exchange = Exchange::default();
    let tasks = Tasks::open(&profile.join("tasks")).unwrap();
    assert!(tasks.recovery_issues().is_empty());
    assert_eq!(
        tasks
            .read_admission_result(
                requester,
                &id,
                &committed,
                requester,
                other_provider.subject(),
                &save_authority(&exchange),
            )
            .unwrap_err(),
        "task admission denied"
    );
    let no_reconnect_proof = ReconnectChecks {
        approval: &save_authority_absent,
        successor: &|_, _| false,
    };
    assert_eq!(
        tasks
            .read_rebound_admission_result(
                requester,
                &id,
                &committed,
                requester,
                other_provider.subject(),
                no_reconnect_proof,
            )
            .unwrap_err(),
        "task continuation denied"
    );
}

fn save_authority_absent(_: &Subject, _: &Subject) -> Option<[u8; 32]> {
    None
}

const SIGNED_BOUNDARY_TEST: &str =
    "signed_reopened_process_cannot_resume_or_execute_without_recovery_proof";
const RETAIN_SIGNED_PROBE_IN: &str = "CAVETTO_TEST_D02_RETAIN_SIGNED_PROBE_IN";
const SIGNED_CALLER: &str = "org.example.d02-caller";
const SIGNED_PROVIDER: &str = "org.example.d02-provider";
const PUBLICATIONS: &str = "publications";
const ORIGINAL_SUBJECTS: &str = "original-subjects.json";
const RESTARTED_SUBJECTS: &str = "restarted-subjects.json";

fn import_signed_fixture(core: &mut Core, id: &str, key: &[u8]) {
    let build = tempfile::tempdir().unwrap();
    let source = b"void 0;\n";
    let digest = sha256(source);
    let key_path = build.path().join("publisher.pk8");
    let archive = build.path().join("test.cavetto");
    fs::write(&key_path, key).unwrap();
    fs::write(build.path().join("app.js"), source).unwrap();
    fs::write(
        build.path().join("app.js.manifest.json"),
        json!({
            "artifact_id": id, "name": "D02 synthetic process fixture", "version": 1,
            "capabilities": [], "artifact_digest": digest,
            "code_revision": format!("rev-{}", &digest[..12]),
            "framework": "solid", "build_profile": "release", "artifact_format": "source_js",
            "sourcemap_file": null, "sourcemap_digest": null,
            "modules": [{"module_id":"src/main.tsx", "digest":digest,
                         "hmr_accepted":false, "state_policy":"preserve"}]
        })
        .to_string(),
    )
    .unwrap();
    app::pack(build.path(), &key_path, &archive).unwrap();
    let publisher = SigningKey::from_pkcs8(key).unwrap();
    core.import_app(&fs::read(archive).unwrap(), publisher.public_key())
        .unwrap();
}

fn open_signed_fixture(core: &mut Core, id: &str) -> (InstalledApp, SourceGeneration) {
    let app = core.begin_trusted_app(id).unwrap();
    let (generation, _) = SourceGeneration::prepare_installed(&app).unwrap();
    if app.needs_confirmation {
        core.confirm_app(&app).unwrap();
    }
    (app, generation)
}

fn signed_subjects(peers: [(&InstalledApp, &SourceGeneration); 2]) -> Value {
    json!({
        "pid": process::id(),
        "peers": peers.map(|(app, generation)| {
            let subject = generation.subject();
            json!({
                "app": subject.app(),
                "installation": subject.installation(),
                "version": subject.version(),
                "archive_digest": app.info.digest,
                "publisher": app.info.publisher,
                "generation": subject.generation(),
            })
        })
    })
}

fn write_probe(path: &Path, value: &Value) {
    let file = fs::File::create_new(path).unwrap();
    serde_json::to_writer(&file, value).unwrap();
    file.sync_all().unwrap();
}

/// Count verified publications in both processes through the existing save
/// journal callback. A denied re-execution must not reach this callback.
struct Publications(PathBuf);

impl SaveJournal for Publications {
    fn begin(&mut self, cancelled: &dyn Fn() -> bool) -> Result<bool, SaveError> {
        Ok(!cancelled())
    }

    fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
        if matches!(status, Status::Succeeded(_)) {
            let mut counter = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.0)
                .map_err(|_| SaveError::Io)?;
            counter
                .write_all(b"published\n")
                .map_err(|_| SaveError::Io)?;
            counter.sync_all().map_err(|_| SaveError::Io)?;
        }
        Ok(())
    }
}

#[test]
fn signed_reopened_process_cannot_resume_or_execute_without_recovery_proof() {
    if let Some(profile) = env::var_os(CHILD_PROFILE) {
        let profile = Path::new(&profile);
        let mut core = Core::open_apps(&profile.join("signed-apps")).unwrap();
        let (caller_app, caller) = open_signed_fixture(&mut core, SIGNED_CALLER);
        let (provider_app, provider) = open_signed_fixture(&mut core, SIGNED_PROVIDER);
        let peers = signed_subjects([(&caller_app, &caller), (&provider_app, &provider)]);
        match env::var(CHILD_PHASE).unwrap().as_str() {
            "signed-complete" => {
                write_probe(&profile.join(ORIGINAL_SUBJECTS), &peers);
                complete_admitted_save(
                    profile,
                    caller.subject(),
                    provider.subject(),
                    Some(Box::new(Publications(profile.join(PUBLICATIONS)))),
                );
            }
            "signed-deny" => {
                reject_signed_reopen(profile, caller.subject(), provider.subject());
                write_probe(&profile.join(RESTARTED_SUBJECTS), &peers);
            }
            _ => panic!("unknown signed D02 phase"),
        }
        return;
    }

    let mut builder = tempfile::Builder::new();
    builder.prefix("d02-signed-");
    let (root, _temporary) = if let Some(parent) = env::var_os(RETAIN_SIGNED_PROBE_IN) {
        let root = builder.tempdir_in(parent).unwrap().keep();
        println!("D02 private fixture directory: {}", root.display());
        (root, None)
    } else {
        let temporary = builder.tempdir().unwrap();
        (temporary.path().to_owned(), Some(temporary))
    };
    fs::create_dir(root.join("destination")).unwrap();
    {
        let mut core = Core::open_apps(&root.join("signed-apps")).unwrap();
        let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        import_signed_fixture(&mut core, SIGNED_CALLER, key.as_ref());
        import_signed_fixture(&mut core, SIGNED_PROVIDER, key.as_ref());
    }
    let (original, exited) = child(&root, SIGNED_BOUNDARY_TEST, "signed-complete");
    assert_eq!(exited.code(), Some(EXIT_WITHOUT_REPLY));

    let checkpoint = root.join(CHECKPOINT);
    let committed = fs::read(&checkpoint).unwrap();
    let (id, _): (TaskId, TaskCursor) = serde_json::from_slice(&committed).unwrap();
    let task = root.join("tasks").join(format!("{}.json", id.as_str()));
    let recovery_proof = task.with_extension("committed");
    let terminal = fs::read(&task).unwrap();
    let snapshot: Value = serde_json::from_slice(&terminal).unwrap();
    assert!(snapshot["recovery_binding"].is_null());
    assert!(
        !recovery_proof.exists(),
        "legacy admission has no successor proof"
    );

    let output = root.join("destination").join(OUTPUT);
    let count = root.join(PUBLICATIONS);
    assert_eq!(fs::read(&output).unwrap(), CONTENT);
    assert_eq!(fs::read(&count).unwrap(), b"published\n");
    let guarded = [&checkpoint, &task, &output, &count].map(|path| {
        (
            fs::read(path).unwrap(),
            fs::metadata(path).unwrap().modified().unwrap(),
        )
    });

    let (restarted, denied) = child(&root, SIGNED_BOUNDARY_TEST, "signed-deny");
    assert_ne!(original, restarted);
    assert!(denied.success());
    let subjects = [ORIGINAL_SUBJECTS, RESTARTED_SUBJECTS].map(|name| {
        serde_json::from_slice::<Value>(&fs::read(root.join(name)).unwrap()).unwrap()
    });
    assert_eq!(subjects[0]["pid"], original);
    assert_eq!(subjects[1]["pid"], restarted);
    for peer in 0..2 {
        let before = &subjects[0]["peers"][peer];
        let after = &subjects[1]["peers"][peer];
        for field in [
            "app",
            "installation",
            "version",
            "archive_digest",
            "publisher",
        ] {
            assert_eq!(before[field], after[field]);
        }
        assert_ne!(before["generation"], after["generation"]);
    }
    for (path, (bytes, modified)) in [&checkpoint, &task, &output, &count]
        .into_iter()
        .zip(guarded)
    {
        assert_eq!(fs::read(path).unwrap(), bytes);
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), modified);
    }
    assert_eq!(fs::read_dir(root.join("destination")).unwrap().count(), 1);
    assert!(!recovery_proof.exists());

    // The parent observed a real process exit. No trusted launch owner
    // supplied a retirement proof to the successor check in this fixture.
    write_probe(
        &root.join("observed-boundary.json"),
        &json!({
            "task_id": id.as_str(),
            "original": {"pid": original, "exit_code": exited.code()},
            "restarted": {"pid": restarted, "exit_code": denied.code()},
            "publication_count": 1,
            "output_sha256": sha256(&fs::read(&output).unwrap()),
            "checkpoint_unchanged": true,
            "rebound_read": "denied",
            "execution": "denied"
        }),
    );
}

fn reject_signed_reopen(profile: &Path, caller: &Subject, provider: &Subject) {
    let checkpoint = fs::File::open(profile.join(CHECKPOINT)).unwrap();
    let (id, cursor): (TaskId, TaskCursor) =
        serde_json::from_reader(BufReader::new(checkpoint)).unwrap();

    // Ordinary live authority for the synthetic pair is real, but is not the
    // durable explicit approval and cannot establish a predecessor's retirement.
    let mut exchange = Exchange::default();
    exchange.register(provider, Operation::Save, 1).unwrap();
    exchange.grant(caller, provider, Operation::Save, 1).unwrap();
    let live = save_authority(&exchange);
    assert!(live(caller, provider).is_some());
    let mut tasks = Tasks::open(&profile.join("tasks")).unwrap();
    let approval_checked = std::cell::Cell::new(false);
    let retirement_checked = std::cell::Cell::new(false);
    let checks = ReconnectChecks {
        approval: &|checked_caller, checked_provider| {
            assert_eq!(checked_caller, caller);
            assert_eq!(checked_provider, provider);
            assert!(!approval_checked.replace(true));
            None
        },
        successor: &|_, _| {
            retirement_checked.set(true);
            false
        },
    };
    assert_eq!(
        tasks
            .read_rebound_admission_result(caller, &id, &cursor, caller, provider, checks)
            .unwrap_err(),
        "task admission denied"
    );
    assert!(approval_checked.get());
    assert!(!retirement_checked.get());
    let destination = profile.join("destination").canonicalize().unwrap();
    assert_eq!(
        tasks
            .save_admitted_with_journal(
                &id,
                caller,
                provider,
                &live,
                AdmittedSave {
                    directory: &destination,
                    name: "unexpected.txt",
                    content: CONTENT.to_vec(),
                    journal: Some(Box::new(Publications(profile.join(PUBLICATIONS)))),
                },
            )
            .unwrap_err(),
        "task admission denied"
    );
}
