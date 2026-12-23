//! Spec: docs/rfcs/APPLICATION_TASK_EVENT_DESIGN.md (task admission and replay).
//! Independent processes exercise exit before acceptance and an unauthorized
//! read after a completed save whose caller has not consumed the result.
use cavetto_core::{
    exchange::{Exchange, Operation},
    execution::SourceGeneration,
    tasks::{admission::ReconnectChecks, AdmittedSave, Status, TaskCursor, TaskId, Tasks},
    Subject,
};
use std::{
    env, fs,
    io::BufReader,
    path::Path,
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
    let (caller, provider) = (caller.subject(), provider.subject());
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
                journal: None,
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
