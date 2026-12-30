"""Prove transient queue pressure on a private, local datagram pair. No external input."""
from desktop_pending import MOUNT,exercise
from delivery import replace,Halt
from graph import I
import sys

TEST='the_last_registered_pair_reaches_a_resumed_manager_without_another_gesture'
PREFIX='desktop::managed::mounted::'
CASE=r'''
#[cfg(target_os = "linux")]
#[test]
fn the_last_registered_pair_reaches_a_resumed_manager_without_another_gesture() -> io::Result<()> {
    let (rx, tx) = UnixDatagram::pair()?;
    tx.set_nonblocking(true)?;
    rx.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
    let mut sent = 0;
    loop {
        match send_pair(&tx, &pair("board-1", "files-1")) {
            Ok(()) => sent += 1,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) => return Err(e),
        }
        assert!(sent < 16384, "expected a bounded datagram queue");
    }
    assert!(sent > 0);
    let mut last = None;
    publish_registration(&tx, &mut last, pair("board-2", "files-1"));
    publish_registration(&tx, &mut last, pair("board-2", "files-2"));
    let mut bytes = [0; super::MAX_RECEIPT_BYTES];
    for _ in 0..sent {
        let len = rx.recv(&mut bytes)?;
        let [a, b]: [LaunchIdentity; 2] = serde_json::from_slice(&bytes[..len])?;
        assert_eq!(a.generation, "board-1");
        assert_eq!(b.generation, "files-1");
    }
    let len = rx.recv(&mut bytes).expect("lost final registration after transient queue pressure");
    let [a, b]: [LaunchIdentity; 2] = serde_json::from_slice(&bytes[..len])?;
    assert_eq!(a.generation, "board-2");
    assert_eq!(b.generation, "files-2");
    Ok(())
}
'''
def red(source):
    helper=source[source.index('    let identity = |id: &str, generation: &str|'):source.index('    let (rx, tx) = UnixDatagram::pair()?;')]
    test=replace(CASE,'    let (rx, tx) = UnixDatagram::pair()?;',helper+'    let (rx, tx) = UnixDatagram::pair()?;')
    return replace(source,'#[cfg(test)]\nmod burst {',test+'\n#[cfg(test)]\nmod burst {')

SETUP=r'''export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3
node tools/build.mjs --all --profile=release
node tools/build.mjs --all --profile=debug
export CAVETTO_TEST_EDITOR_BOARD_DIST="$work/dist"
args=(--offline --locked -p cavetto-dev-host --features bundled-desktop --lib)
'''
BASELINE=SETUP+'''cargo test "${args[@]}" -- desktop::managed::mounted:: --test-threads=1 --skip '''+TEST+'''
rc=0
cargo test "${args[@]}" -- '''+TEST+''' --test-threads=1 || rc=$?
echo PRESSURE_EXIT "$rc"
test "$rc" = 101
'''
def baseline(text):
    if (PREFIX+TEST+' ... FAILED' not in text or 'lost final registration after transient queue pressure' not in text or
        'PRESSURE_EXIT 101' not in text or '0 passed; 1 failed;' not in text or
        '2 passed; 0 failed; 1 ignored;' not in text):raise Halt('not a controlled failure')
    return 'existing sender controls passed, final datagram lost when the manager paused'
if __name__=='__main__':
    print(baseline(exercise(MOUNT,red,BASELINE,sys.argv[1]).read_text()))
