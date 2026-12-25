"""Map the mounted registration observer onto a bounded, private sender."""
from registration_lab import MOUNT,TEST,CASE,SETUP
from delivery import Halt,replace
from reader_session_lab import REV
from reader_session import fmt,section
from private_trial import trial
from pathlib import Path

M='crates/cavetto-dev-host/src/desktop/managed.rs'
R=M.removesuffix('.rs')+'/registration.rs'
PATHS=(M,MOUNT)
CREATES=(R,)
OWNER=Path(__file__).with_name('registration.rs')
LIMIT_TEST='a_stalled_manager_exhausts_the_retry_budget_without_claiming_delivery'
BOUND=r'''
#[test]
fn a_duplicate_does_not_extend_pressure_and_a_reversion_discards_the_waiting_pair() -> io::Result<()> {
    let (rx, tx) = UnixDatagram::pair()?;
    rx.set_nonblocking(true)?;
    tx.set_nonblocking(true)?;
    let mut state = State {
        sent: Some(pair("board-1", "files-1")),
        pending: Some((pair("board-2", "files-1"), 1)),
    };
    assert!(state.replace_pending(pair("board-2", "files-1")).is_none());
    assert_eq!(state.pending.as_ref().unwrap().1, 1);
    assert!(state.replace_pending(pair("board-1", "files-1")).is_none());
    let (latest, remaining) = state.pending.take().unwrap();
    state.attempt(&tx, latest, remaining);
    assert!(state.pending.is_none());
    assert!(state.sent == Some(pair("board-1", "files-1")));
    assert_eq!(rx.recv(&mut [0; 1]).unwrap_err().kind(), io::ErrorKind::WouldBlock);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_stalled_manager_exhausts_the_retry_budget_without_claiming_delivery() -> io::Result<()> {
    let (_rx, tx) = saturated_channel()?;
    let mut sender = Registration::new(tx)?;
    sender.publish(pair("board-2", "files-2"));
    sender.retry.take().expect("missing pressure retry").join().unwrap();
    {
        let state = sender.state.lock().unwrap();
        assert!(state.sent.is_none() && state.pending.is_none());
    }
    Ok(())
}
'''

def change(o):
    if o[R]:raise Halt('preexisting sender')
    parent=replace(o[M],'mod mounted;','mod mounted;\n#[cfg(all(unix, feature = "bundled-desktop"))]\nmod registration;')
    mount=o[MOUNT]
    mount=replace(mount,'manager_channel, send_pair, LaunchIdentity, ManagedApp, ManagedAppExit, RetiredLaunch,',
                  'manager_channel, registration::Registration, LaunchIdentity, ManagedApp, ManagedAppExit, RetiredLaunch,')
    mount=replace(mount,'io, os::unix::net::UnixDatagram, path::Path','io, path::Path')
    mount=replace(mount,'mod burst {\n    use super::*;', 'mod burst {\n    use super::super::send_pair;\n    use super::*;')
    mount=replace(mount,section(mount,'fn publish_registration(','impl DesktopSaveMounts {'),'')
    mount=replace(mount,'''                let socket = socket.try_clone().map_err(|e| e.to_string())?;
                let mut last = None;''','''                let mut sender = socket
                    .try_clone()
                    .and_then(Registration::new)
                    .map_err(|error| error.to_string())?;''')
    mount=replace(mount,'publish_registration(&socket, &mut last, [board, files]);','sender.publish([board, files]);')
    orig=section(mount,'#[test]\nfn registration_tracks_both_generations','#[cfg(test)]\nmod burst {')
    mount=replace(mount,orig,'')
    helper=section(orig,'    let identity =','    let (rx, tx)')
    definitions='fn pair(a: &str, b: &str) -> Pair {\n'+helper.split('    let pair =')[0]+'''
    [identity("org.example.board", a),identity("org.example.files", b)]
}
'''
    orig=replace(orig,helper,'')
    orig=replace(orig,'''    let mut last = None;
    publish_registration(&UnixDatagram::unbound()?, &mut last, pair("a1", "b1"));
    assert!(last.is_none());''','''    let mut sender = Registration::new(UnixDatagram::unbound()?)?;
    sender.publish(pair("a1","b1"));
    assert!(sender.state.lock().unwrap().sent.is_none());
    tx.set_nonblocking(true)?;
    sender.socket = tx;''')
    orig=orig.replace('publish_registration(&tx, &mut last, pair(caller, receiver));','sender.publish(pair(caller, receiver));')
    orig=orig.replace('super::MAX_RECEIPT_BYTES','MAX_RECEIPT_BYTES')
    full=section(CASE,'    let (rx, tx)','    let mut last =')
    definitions+='''
#[cfg(target_os = "linux")]
fn saturated_channel() -> io::Result<(UnixDatagram, UnixDatagram, usize)> {
'''+full+'    Ok((rx,tx,sent))\n}\n'
    bound=BOUND.replace('(_rx, tx)','(_rx, tx, _)')
    latest=replace(CASE,full,'    let (rx, tx, sent) = saturated_channel()?;\n')
    latest=replace(latest,'    let mut last = None;','    let mut sender = Registration::new(tx)?;')
    latest=latest.replace('publish_registration(&tx, &mut last, pair(', 'sender.publish(pair(').replace('super::MAX_RECEIPT_BYTES','MAX_RECEIPT_BYTES')
    test='\n#[cfg(test)]\nmod tests {\nuse super::*;\nuse super::super::MAX_RECEIPT_BYTES;\n'+definitions+orig+latest+bound+'}\n'
    return {M:parent,MOUNT:mount,R:fmt(OWNER.read_text()+test)}

SCRIPT=SETUP+'''cargo test "${args[@]}" -- desktop::managed::registration:: desktop::managed::mounted:: --test-threads=1
for i in 1 2 3 4 5; do
 cargo test "${args[@]}" -- desktop::managed::registration:: --test-threads=1
done
'''
def green(log):
    text=log.read_text()
    if (text.count(TEST+' ... ok')!=6 or text.count(LIMIT_TEST+' ... ok')!=6
        or text.count('registration_tracks_both_generations_and_retries_an_unsent_pair ... ok')!=6
        or 'drain_before_exit_and_never_reuse_an_earlier_receipt ... ' not in text
        or text.count('test desktop::managed::mounted::burst::sender ... ok')!=2
        or '\nok\ntest desktop::managed::mounted::burst::sender ... ignored' not in text
        or 'test result: FAILED' in text
        or text.count('a_duplicate_does_not_extend_pressure_and_a_reversion_discards_the_waiting_pair ... ok')!=6
        or text.count('4 passed; 0 failed; 0 ignored; 0 measured; 76 filtered out;')!=5 or '5 passed; 0 failed; 1 ignored;' not in text):
        raise Halt('incomplete pressure controls')
    return {'pressure_repeats':6,'checks':25}
if __name__=='__main__':
    import registration_change as module,sys
    trial(module,'registration-lab',sys.argv[1],SCRIPT,green)
