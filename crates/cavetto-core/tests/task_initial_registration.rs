//! Initial delivery on a live provider reservation, before execution or terminal acknowledgement.
use cavetto_core::{
    exchange::{Exchange, Operation},
    execution::SourceGeneration,
    tasks::{ConsumerAuthority, TaskConsumer, Tasks},
    Subject,
};
use std::fs;

#[test]
fn provider_retries_one_initial_delivery_on_the_original_reservation() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let participant = |name: &str| {
        SourceGeneration::prepare(name, name, 1, None, root.path().join(name), &[])
            .unwrap()
            .0
    };
    let caller = participant("caller");
    let provider = participant("provider");
    let (caller, provider) = (caller.subject(), provider.subject());
    let mut exchange = Exchange::default();
    exchange.register(provider, Operation::Save, 1)?;
    exchange.grant(caller, provider, Operation::Save, 1)?;
    let verify = |owner: &Subject, receiver: &Subject| {
        if exchange.has_grant(owner, receiver, Operation::Save, 1) {
            exchange.save_epoch(owner, receiver)
        } else {
            None
        }
    };
    let consumer = TaskConsumer {
        requester: provider,
        caller,
        provider,
        authority: ConsumerAuthority::Live(&verify),
    };
    let journal = root.path().join("tasks");
    let mut tasks = Tasks::open(&journal)?;
    let id = tasks.reserve_admission(caller, provider, &verify)?;
    let cursor = tasks.admission_cursor(provider, &id, caller, provider, &verify)?;
    let initial = tasks.prepare_consumer_initial(&consumer, &id)?;
    let subscription = initial.subscription();
    assert!(initial.snapshot().is_none());

    // Block publication without changing the reservation or the live grant.
    let checkpoints = journal.join("consumer-checkpoints");
    assert!(!checkpoints.exists());
    fs::write(&checkpoints, b"occupied").unwrap();
    let commit = |tasks: &mut Tasks| {
        tasks.commit_consumer_checkpoint(&consumer, &id, subscription, &initial)
    };
    assert!(commit(&mut tasks).is_err());
    assert_eq!(fs::read(&checkpoints).unwrap(), b"occupied");
    fs::remove_file(&checkpoints).unwrap();
    assert!(tasks
        .read_consumer_result(&consumer, &id, subscription)
        .is_err());
    assert_eq!(
        tasks.admission_cursor(provider, &id, caller, provider, &verify)?,
        cursor
    );
    assert!(tasks.history(provider)?.is_empty());

    // Preparing again allocates another subscription. Retry the exact delivery instead.
    commit(&mut tasks)?;
    let directory = checkpoints.join(id.as_str());
    let marker = directory.join(format!("{subscription}.initial"));
    let original_file = same_file::Handle::from_path(&marker).unwrap();
    let first = fs::read(&marker).unwrap();
    drop(tasks);
    let mut reopened = Tasks::open(&journal)?;
    assert!(reopened
        .read_consumer_result(&consumer, &id, subscription)?
        .is_none());
    commit(&mut reopened)?;
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
    assert_eq!(
        original_file,
        same_file::Handle::from_path(&marker).unwrap()
    );
    assert_eq!(fs::read(&marker).unwrap(), first);
    assert_eq!(
        reopened.admission_cursor(provider, &id, caller, provider, &verify)?,
        cursor
    );
    assert!(reopened.history(provider)?.is_empty());
    Ok(())
}
