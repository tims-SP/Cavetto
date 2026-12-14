use super::{run, Bundle, Completed, Host, Input, State};
use cavetto_scene_mutation::Scene;
use mozjs::{context::RawJSContext, jsapi as js, rust::JSEngineHandle};
use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

type Reply = Result<Completed, String>;

pub(crate) struct Worker {
    commands: Option<SyncSender<(Scene, Input)>>,
    replies: Receiver<Reply>,
    interrupt: Arc<Interrupt>,
    budget: Duration,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub(crate) fn start(
        engine: JSEngineHandle,
        bundle: Bundle,
        host: Host,
        budget: Duration,
    ) -> Result<(Self, Scene), String> {
        let (tx, commands) = sync_channel(1);
        let (replies, rx) = sync_channel(1);
        let interrupt = Arc::<Interrupt>::default();
        let stop = interrupt.clone();
        let thread = thread::Builder::new()
            .name("cavetto-js".into())
            .stack_size(4 << 20)
            .spawn(move || {
                let state = State {
                    #[cfg(feature = "node-compat")]
                    async_context: host.node.as_ref().map(|n| {
                        let n = n.borrow();
                        super::async_context::AsyncContext::new(
                            n.io.wake.clone(),
                            n.io.runtime.clone(),
                        )
                    }),
                    host,
                    interrupt: stop,
                    scene: RefCell::default(),
                    error: RefCell::default(),
                    unhandled: Cell::new(0),
                };
                if let Err(e) = run(engine, &state, bundle, |scene| {
                    replies.send(Ok(scene)).map_err(|_| "Core closed")?;
                    Ok(commands.recv().ok())
                }) {
                    let _ = replies.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        let worker = Self {
            commands: Some(tx),
            replies: rx,
            interrupt,
            budget,
            thread: Some(thread),
        };
        let scene = worker.receive()?;
        Ok((worker, scene.scene))
    }

    pub(crate) fn dispatch(&self, scene: Scene, payload: Input) -> Reply {
        self.commands
            .as_ref()
            .unwrap()
            .send((scene, payload))
            .map_err(|_| "JS worker closed")?;
        self.receive()
    }

    fn receive(&self) -> Reply {
        match self.replies.recv_timeout(self.budget) {
            Ok(result) => result,
            Err(RecvTimeoutError::Disconnected) => Err("SpiderMonkey worker exited".into()),
            Err(RecvTimeoutError::Timeout) => {
                self.interrupt.request();
                Err("SpiderMonkey execution budget exceeded".into())
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.commands.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// SAFETY: This pointer is only used by JS_RequestInterruptCallback, which
// SpiderMonkey permits on any thread. Context destruction holds the same lock.
pub(super) struct InterruptTarget(pub(super) NonNull<RawJSContext>);
unsafe impl Send for InterruptTarget {}

#[derive(Default)]
pub(super) struct Interrupt {
    pub(super) requested: AtomicBool,
    pub(super) target: Mutex<Option<InterruptTarget>>,
}

impl Interrupt {
    fn request(&self) {
        self.requested.store(true, Ordering::Release);
        if let Some(target) = self.target.lock().unwrap().as_ref() {
            unsafe { js::JS_RequestInterruptCallback(target.0.as_ptr()) };
        }
    }
}
