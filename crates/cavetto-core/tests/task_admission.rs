//! Exercises the Core owner/participant boundary using a real local grant.
use cavetto_core::{
    exchange::{Exchange, Operation},
    execution::SourceGeneration,
    tasks::{SaveError, Status, TaskId, Tasks},
    Subject,
};
use std::{fs, path::Path};

fn participant(root: &Path, name: &str, previous: Option<&Subject>) -> SourceGeneration {
    SourceGeneration::prepare(name, name, 1, previous, root.join(name), &[])
        .unwrap()
        .0
}

fn authority(exchange: &Exchange) -> impl Fn(&Subject, &Subject) -> Option<[u8; 16]> + Copy + '_ {
    |caller, provider| {
        if exchange.has_grant(caller, provider, Operation::Save, 1) {
            exchange.save_epoch(caller, provider)
        } else {
            None
        }
    }
}

#[test]
fn original_id_survives_reopen_and_one_acceptance_never_replays_unknown_work() {
    let root = tempfile::tempdir().unwrap();
    let caller = participant(root.path(), "owner", None);
    let provider = participant(root.path(), "provider", None);
    let (caller, provider) = (caller.subject(), provider.subject());
    let mut exchange = Exchange::default();
    exchange.register(provider, Operation::Save, 1).unwrap();
    exchange
        .grant(caller, provider, Operation::Save, 1)
        .unwrap();
    let verify = authority(&exchange);
    let journal = root.path().join("tasks");
    let mut tasks = Tasks::open(&journal).unwrap();
    let id = tasks.reserve_admission(caller, provider, &verify).unwrap();
    let accepted = journal.join(format!("{}.json", id.as_str()));
    let owner_position = tasks
        .admission_cursor(caller, &id, caller, provider, &verify)
        .unwrap();
    assert!(!accepted.exists());
    assert!(tasks.history(caller).unwrap().is_empty());
    assert!(tasks
        .read_admission_result(caller, &id, &owner_position, caller, provider, &verify)
        .is_err());
    drop(tasks);

    let mut tasks = Tasks::open(&journal).unwrap();
    let provider_position = tasks
        .admission_cursor(provider, &id, caller, provider, &verify)
        .unwrap();
    assert_ne!(provider_position, owner_position);
    tasks
        .accept_admission(&id, caller, provider, 0, &verify)
        .unwrap();
    let first: serde_json::Value = serde_json::from_slice(&fs::read(&accepted).unwrap()).unwrap();
    assert_eq!(first["snapshot"]["id"], id.as_str());
    assert_eq!(first["snapshot"]["status"], "Accepted");
    assert!(tasks
        .accept_admission(&id, caller, provider, 0, &verify)
        .unwrap_err()
        .contains("RESYNC_REQUIRED"));
    assert!(tasks
        .read_admission_result(caller, &id, &owner_position, caller, provider, &verify)
        .unwrap()
        .is_none());
    assert!(tasks
        .read_admission_result(provider, &id, &owner_position, caller, provider, &verify)
        .is_err());
    assert!(tasks.watch(provider, &id).is_err());
    assert!(tasks.snapshot(caller, &id).is_err());
    assert!(tasks.history(caller).unwrap().is_empty());
    drop(tasks);

    let mut tasks = Tasks::open(&journal).unwrap();
    let receipt = fs::read(&accepted).unwrap();
    let modified = fs::metadata(&accepted).unwrap().modified().unwrap();
    let (result, committed) = tasks
        .read_admission_result(caller, &id, &owner_position, caller, provider, &verify)
        .unwrap()
        .unwrap();
    assert_eq!(result.id, id);
    assert_eq!(result.status, Status::Failed(SaveError::UnknownOutcome));
    assert_eq!(
        tasks
            .read_admission_result(provider, &id, &provider_position, caller, provider, &verify,)
            .unwrap()
            .unwrap()
            .0,
        result
    );
    assert_eq!(
        tasks
            .read_admission_result(caller, &id, &owner_position, caller, provider, &verify)
            .unwrap(),
        Some((result, committed.clone()))
    );
    assert!(tasks
        .accept_admission(&id, caller, provider, 0, &verify)
        .is_err());
    let new_id = tasks.reserve_admission(caller, provider, &verify).unwrap();
    assert_ne!(new_id, id);
    tasks
        .accept_admission(&new_id, caller, provider, 0, &verify)
        .unwrap();
    assert!(tasks
        .accept_admission(&new_id, caller, provider, 0, &verify)
        .is_err());
    drop(tasks);

    let tasks = Tasks::open(&journal).unwrap();
    assert!(tasks
        .read_admission_result(caller, &id, &committed, caller, provider, &verify)
        .unwrap()
        .is_none());
    assert_eq!(fs::read(&accepted).unwrap(), receipt);
    assert_eq!(
        fs::metadata(&accepted).unwrap().modified().unwrap(),
        modified
    );
    assert_eq!(fs::read_dir(journal.join("admissions")).unwrap().count(), 0);
}

#[test]
fn revoked_regranted_and_other_live_pairs_cannot_use_an_old_reservation_or_result() {
    let root = tempfile::tempdir().unwrap();
    let mut original = participant(root.path(), "owner", None);
    let successor = participant(root.path(), "owner", Some(original.subject()));
    let provider = participant(root.path(), "provider", None);
    let other = participant(root.path(), "other-provider", None);
    let (caller, provider, other) = (original.subject(), provider.subject(), other.subject());
    let mut exchange = Exchange::default();
    for provider in [provider, other] {
        exchange.register(provider, Operation::Save, 1).unwrap();
        exchange
            .grant(caller, provider, Operation::Save, 1)
            .unwrap();
    }
    let journal = root.path().join("tasks");
    let mut tasks = Tasks::open(&journal).unwrap();
    let id = tasks
        .reserve_admission(caller, provider, &authority(&exchange))
        .unwrap();
    let offer = tasks
        .reserve_admission(caller, provider, &authority(&exchange))
        .unwrap();
    let position = tasks
        .admission_cursor(caller, &id, caller, provider, &authority(&exchange))
        .unwrap();
    let verify = authority(&exchange);
    assert!(tasks
        .admission_cursor(other, &id, caller, provider, &verify)
        .is_err());
    assert!(tasks
        .accept_admission(&offer, caller, other, 0, &verify)
        .is_err());
    assert!(tasks
        .accept_admission(&TaskId::new("../bad"), caller, provider, 0, &verify)
        .is_err());
    tasks
        .accept_admission(&id, caller, provider, 0, &verify)
        .unwrap();
    drop(tasks);
    let mut tasks = Tasks::open(&journal).unwrap();
    assert!(tasks
        .read_admission_result(caller, &id, &position, caller, other, &verify)
        .is_err());
    exchange.revoke(caller, provider, Operation::Save, 1);
    let verify = authority(&exchange);
    assert!(tasks.reserve_admission(caller, provider, &verify).is_err());
    assert!(tasks
        .accept_admission(&offer, caller, provider, 0, &verify)
        .is_err());
    assert!(tasks
        .read_admission_result(caller, &id, &position, caller, provider, &verify)
        .is_err());
    exchange
        .grant(caller, provider, Operation::Save, 1)
        .unwrap();
    let verify = authority(&exchange);
    assert!(tasks
        .accept_admission(&offer, caller, provider, 0, &verify)
        .is_err());
    assert!(tasks
        .read_admission_result(caller, &id, &position, caller, provider, &verify)
        .is_err());
    assert!(tasks.discard_admission(&offer, other).is_err());
    tasks.discard_admission(&offer, caller).unwrap();
    assert!(tasks.discard_admission(&id, caller).is_err());
    let current = tasks.reserve_admission(caller, provider, &verify).unwrap();
    assert_ne!(current, offer);
    exchange
        .grant(successor.subject(), provider, Operation::Save, 1)
        .unwrap();
    original.retire();
    let caller = successor.subject();
    let verify = authority(&exchange);
    assert!(tasks
        .accept_admission(&current, caller, provider, 0, &verify)
        .is_err());
    assert!(tasks
        .read_admission_result(caller, &id, &position, caller, provider, &verify)
        .is_err());
    tasks.discard_admission(&current, caller).unwrap();
    let current = tasks.reserve_admission(caller, provider, &verify).unwrap();
    tasks
        .accept_admission(&current, caller, provider, 0, &verify)
        .unwrap();
}
