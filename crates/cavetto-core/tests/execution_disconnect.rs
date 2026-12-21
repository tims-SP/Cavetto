use cavetto_core::{Core, Subject};
use sha2::{Digest, Sha256};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);

fn activate(core: &mut Core, app: &str) -> Subject {
    let bytes = app.as_bytes();
    let digest = format!("{:x}", Sha256::digest(bytes));
    core.install(app, "publisher", 1, 1, bytes, &digest)
        .unwrap();
    core.activate(app, |_| Ok(())).unwrap()
}

struct AbandonedReply(mpsc::Sender<thread::ThreadId>);

impl Drop for AbandonedReply {
    fn drop(&mut self) {
        self.0.send(thread::current().id()).unwrap();
        std::panic::resume_unwind(Box::new("reply cleanup failed"));
    }
}

#[test]
fn abandoned_reply_cleanup_cannot_strand_the_next_job() {
    let root = tempfile::tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let reader = activate(&mut core, "reader");
    let board = activate(&mut core, "board");
    let (entered, started) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (cleanup, disposed) = mpsc::channel();
    let pending = core
        .dispatch(&reader, move |_| {
            entered.send(thread::current().id()).unwrap();
            gate.recv_timeout(WAIT).unwrap();
            Ok(AbandonedReply(cleanup))
        })
        .unwrap();
    let worker = started.recv_timeout(WAIT).unwrap();
    drop(pending);
    let next = core
        .dispatch(&reader, |_| Ok(thread::current().id()))
        .unwrap();
    let peer = core
        .dispatch(&board, |_| Ok(thread::current().id()))
        .unwrap();
    assert_ne!(peer.wait(WAIT).unwrap(), worker);

    // The disconnected send now destroys the reply on the reader worker.
    release.send(()).unwrap();
    assert_eq!(disposed.recv_timeout(WAIT).unwrap(), worker);
    assert_eq!(next.wait(WAIT).unwrap(), worker);

    let fresh = core.reload(&reader, |_| Ok(())).unwrap();
    assert!(core.dispatch(&reader, |_| Ok(())).is_err());
    let active = core
        .dispatch(&fresh, |ctx| Ok(ctx.subject().clone()))
        .unwrap();
    assert_eq!(active.wait(WAIT).unwrap(), fresh);
}
