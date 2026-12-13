use super::{run, Completed, Host, Input, State};
use crate::Bundle;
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
    time::{Duration, Instant},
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
        let (worker, reply) = Self::launch(
            engine,
            bundle.artifact_id,
            bundle.source,
            Some(host),
            budget,
        )?;
        Ok((worker, reply.scene))
    }

    pub(crate) fn isolated(
        engine: JSEngineHandle,
        source: String,
        budget: Duration,
    ) -> Result<String, String> {
        if source.is_empty() || source.len() > 2 << 20 {
            return Err("invalid isolated source length".into());
        }
        let (_worker, reply) = Self::launch(engine, "isolated.js".into(), source, None, budget)?;
        reply.value
    }

    fn launch(
        engine: JSEngineHandle,
        name: String,
        source: String,
        host: Option<Host>,
        budget: Duration,
    ) -> Result<(Self, Completed), String> {
        let (tx, commands) = sync_channel(1);
        let (replies, rx) = sync_channel(1);
        let interrupt = Arc::<Interrupt>::default();
        let stop = interrupt.clone();
        let thread = thread::Builder::new()
            .name("cavetto-js".into())
            .stack_size(4 << 20)
            .spawn(move || {
                let state = State {
                    host,
                    active: Cell::new(false),
                    interrupt: stop,
                    scene: RefCell::default(),
                    error: RefCell::default(),
                    unhandled: Cell::new(0),
                };
                if let Err(e) = run(engine, &state, name, source, |scene| {
                    replies.send(Ok(scene)).map_err(|_| "runtime closed")?;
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
        let scene = worker.receive(Instant::now())?;
        Ok((worker, scene))
    }

    pub(crate) fn send(&self, scene: Scene, payload: Input) -> Result<Instant, String> {
        let start = Instant::now();
        self.commands
            .as_ref()
            .unwrap()
            .send((scene, payload))
            .map_err(|_| "JS worker closed")?;
        Ok(start)
    }

    pub(crate) fn receive(&self, start: Instant) -> Reply {
        match self
            .replies
            .recv_timeout(self.budget.saturating_sub(start.elapsed()))
        {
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
