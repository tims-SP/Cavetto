"""A manager reading only after the UI is released must still observe the last pending pair."""
import registration_change as initial
from registration_change import REV,PATHS,CREATES,M,MOUNT,R,TEST,SETUP,fmt,section,replace,trial,Halt
import re,sys
from registration_checks import FULL

DROP_TEST='a_resumed_manager_can_read_the_last_registration_after_workspace_disposal'
TEST_SOURCE='''
    #[cfg(target_os = "linux")]
    #[test]
    fn a_resumed_manager_can_read_the_last_registration_after_workspace_disposal() -> io::Result<()> {
        let (rx, tx, sent) = saturated_channel()?;
        let mut sender = Registration::new(tx)?;
        sender.publish(pair("board-9", "files-9"));
        // Resume reading only after the workspace has dropped its observer.
        // Waiting for the worker here would exhaust the whole retry budget.
        drop(sender);
        let mut bytes = [0; MAX_RECEIPT_BYTES];
        for _ in 0..sent {
            rx.recv(&mut bytes)?;
        }
        let len = rx.recv(&mut bytes).expect("disposal prevented delivery to the resumed manager");
        let [a, b]: [LaunchIdentity; 2] = serde_json::from_slice(&bytes[..len])?;
        assert_eq!(a.generation, "board-9");
        assert_eq!(b.generation, "files-9");
        Ok(())
    }
'''
def with_test(o):
    data=initial.change(o)
    data[R]=fmt(data[R].rstrip()[:-1]+TEST_SOURCE+'}\n')
    return data
def change(o):
    data=with_test(o)
    body=data[R]
    old=section(body,'impl Drop for Registration {','#[cfg(test)]\nmod tests {')
    if '.join()' not in old:raise Halt('different initial observer')
    body=replace(body,old,'')
    body=replace(body,'    retry: Option<thread::JoinHandle<()>>,','''    // Dropping this handle detaches the bounded sender. It owns just the
    // channel clone and one pending slot, never the UI or its workspace.
    retry: Option<thread::JoinHandle<()>>,''')
    data[R]=fmt(body)
    return data
RED=SETUP+'''rc=0
cargo test "${args[@]}" -- '''+DROP_TEST+''' --test-threads=1 || rc=$?
echo DROP_EXIT "$rc"
test "$rc" = 101
'''
def broken(log):
    text=log.read_text()
    if (DROP_TEST+' ... FAILED' not in text or 'disposal prevented delivery to the resumed manager' not in text
        or 'DROP_EXIT 101' not in text or '0 passed; 1 failed;' not in text):raise Halt('no disposal failure')
    return 'observed lost final notification on UI disposal'
def green(log):
    text=log.read_text()
    for n in [TEST,initial.LIMIT_TEST,DROP_TEST,'registration_tracks_both_generations_and_retries_an_unsent_pair',
              'a_duplicate_does_not_extend_pressure_and_a_reversion_discards_the_waiting_pair']:
        if text.count(n+' ... ok')!=6:raise Halt('missing '+n)
    if ('drain_before_exit_and_never_reuse_an_earlier_receipt ... ' not in text
        or text.count('test desktop::managed::mounted::burst::sender ... ok')!=2
        or '\nok\ntest desktop::managed::mounted::burst::sender ... ignored' not in text
        or 'test result: FAILED' in text or text.count('5 passed; 0 failed; 0 ignored;')!=5
        or '6 passed; 0 failed; 1 ignored;' not in text
        or '4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;' not in text):raise Halt('missing controls')
    for n in ('signed_check_never_opens_a_profile','owned_crash_rechecks_the_original_signed_save',
                 'owned_crash_does_not_attest_a_changed_file','ordinary_exit_does_not_auto_relaunch_or_prove_recovery'):
        if n not in text:raise Halt('incomplete signed desktop test')
    return dict(repeats=6,checks=31,registered_save=4)
if __name__=='__main__':
    from types import SimpleNamespace
    import release_tail
    if sys.argv[1]=='red':
        trial(SimpleNamespace(REV=REV,PATHS=PATHS,CREATES=CREATES,change=with_test),'registration-lab',sys.argv[2],RED,broken)
    else:
        trial(release_tail,'registration-lab',sys.argv[2],FULL,green)
