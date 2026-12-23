//! Spec: docs/rfcs/APPLICATION_TASK_EVENT_DESIGN.md (task admission and replay).
//! The original process reserves a task, then exits before releasing its offer.
//! A separate process reopens the journal without a delivered TaskId.
use cavetto_core::{
    exchange::{Exchange, Operation},
    execution::SourceGeneration,
    tasks::Tasks,
    Subject,
};
use std::{
    env, fs,
    path::Path,
    process::{self, Command, ExitStatus},
};

const TEST: &str = "abandoned_reservation_never_enables_work_in_a_restarted_process";
const CHILD_PROFILE: &str = "CAVETTO_TEST_D02_PROFILE";
const CHILD_PHASE: &str = "CAVETTO_TEST_D02_PHASE";
const EXIT_WITHOUT_REPLY: i32 = 73;

fn participant(profile: &Path, app: &str) -> SourceGeneration {
    SourceGeneration::prepare(app, app, 1, None, profile.join(app), &[])
        .unwrap()
        .0
}

fn child(profile: &Path, phase: &str) -> (u32, ExitStatus) {
    let mut process = Command::new(env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture"])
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

    let (original, dropped) = child(root, "drop");
    assert_eq!(dropped.code(), Some(EXIT_WITHOUT_REPLY));
    assert_eq!(
        fs::read_dir(root.join("tasks").join("admissions"))
            .unwrap()
            .count(),
        1,
        "the original process must reach a durable reservation"
    );
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);

    let (restarted, observed) = child(root, "observe");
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
            let verify = |caller: &Subject, provider: &Subject| {
                if exchange.has_grant(caller, provider, Operation::Save, 1) {
                    exchange.save_epoch(caller, provider)
                } else {
                    None
                }
            };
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
