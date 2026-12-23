use super::{compile_stencil_isolated, run, Completed, Host, Input, State};
#[cfg(feature = "devtools")]
use crate::debug::{DebugControl, DebugSession};
use crate::{
    stencil::{StencilCache, StencilCacheStats},
    Bundle,
};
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

// Sample on the VM owner itself. Never substitute process or elapsed time.
pub(super) fn thread_cpu() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    {
        use rustix::time::{clock_gettime_dynamic, ClockId, DynamicClockId};
        clock_gettime_dynamic(DynamicClockId::Known(ClockId::ThreadCPUTime))
            .ok()?
            .try_into()
            .ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

// A single wall-clock cap covers engine creation, host bootstrap, inert
// Stencil work AND the first JS turn. The turn also has its own shorter cap.
const INITIALIZATION_TIMEOUT: Duration = Duration::from_secs(30);
const INIT_EXPIRED: &str = "SpiderMonkey initialization budget exceeded";
const TURN_EXPIRED: &str = "SpiderMonkey execution budget exceeded";

fn first_deadline(init_deadline: Instant, started: Instant, budget: Duration) -> Instant {
    started
        .checked_add(budget)
        .map_or(init_deadline, |end| end.min(init_deadline))
}

pub(crate) struct Worker {
    commands: Option<SyncSender<(Scene, Input)>>,
    replies: Receiver<(Instant, Reply)>,
    interrupt: Arc<Interrupt>,
    #[cfg(feature = "devtools")]
    debug: Arc<DebugSession>,
    lifecycle: RefCell<crate::lifecycle::Lifecycle>,
    pub(crate) app_gc_heap_bytes: Option<u32>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub(crate) fn turn_budget(&self) -> Duration {
        self.lifecycle.borrow().snapshot().turn_budget
    }

    pub(crate) fn lifecycle(&self) -> crate::LifecycleSnapshot {
        self.lifecycle.borrow().snapshot()
    }

    pub(crate) fn update_lifecycle(
        &mut self,
        update: crate::LifecycleUpdate,
    ) -> Result<crate::LifecycleSnapshot, String> {
        self.lifecycle
            .get_mut()
            .update(update, Instant::now())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn start(
        engine: JSEngineHandle,
        bundle: Bundle,
        host: Host,
        budget: Duration,
        cache: Option<Arc<StencilCache>>,
        cache_stats: Option<Arc<Mutex<StencilCacheStats>>>,
    ) -> Result<(Self, Completed), String> {
        let (worker, reply) = Self::launch(
            engine,
            bundle.artifact_id,
            bundle.source,
            Some(host),
            #[cfg(feature = "node-compat")]
            None,
            budget,
            cache,
            cache_stats,
        )?;
        Ok((worker, reply))
    }

    #[cfg(feature = "node-compat")]
    pub(crate) fn node_child(
        init: super::worker_data::Init,
        engine: JSEngineHandle,
        source: String,
        budget: Duration,
    ) -> Result<Self, String> {
        let (worker, startup) = Self::launch(
            engine,
            "node-worker.js".into(),
            source,
            None,
            Some(init),
            budget,
            None,
            None,
        )?;
        startup.value?;
        Ok(worker)
    }

    pub(crate) fn isolated(
        engine: JSEngineHandle,
        source: String,
        budget: Duration,
    ) -> Result<String, String> {
        if source.is_empty() || source.len() > 2 << 20 {
            return Err("invalid isolated source length".into());
        }
        let (_worker, reply) = Self::launch(
            engine,
            "isolated.js".into(),
            source,
            None,
            #[cfg(feature = "node-compat")]
            None,
            budget,
            None,
            None,
        )?;
        reply.value
    }

    pub(crate) fn compile_stencil_only(
        engine: JSEngineHandle,
        name: String,
        source: String,
    ) -> Result<Vec<u8>, String> {
        let (tx, rx) = sync_channel(1);
        let thread = thread::Builder::new()
            .name("cavetto-js-stencil".into())
            .stack_size(4 << 20)
            .spawn(move || {
                let _ = tx.send(compile_stencil_isolated(engine, &name, &source));
            })
            .map_err(|e| e.to_string())?;
        let res = rx
            .recv()
            .map_err(|_| "stencil compiler thread exited".to_string())?;
        let _ = thread.join();
        res
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn debug_control(&self) -> DebugControl {
        DebugControl::new(self.debug.clone())
    }

    fn launch(
        engine: JSEngineHandle,
        name: String,
        source: String,
        host: Option<Host>,
        #[cfg(feature = "node-compat")] init: Option<super::worker_data::Init>,
        budget: Duration,
        cache: Option<Arc<StencilCache>>,
        cache_stats: Option<Arc<Mutex<StencilCacheStats>>>,
    ) -> Result<(Self, Completed), String> {
        let app_gc_heap_bytes = host.as_ref().map(|app| app.gc_heap_bytes);
        let init_deadline = Instant::now() + INITIALIZATION_TIMEOUT;
        let (tx, commands) = sync_channel(1);
        let (replies, rx) = sync_channel(1);
        let (ready_tx, ready_rx) = sync_channel(1);
        let interrupt = Arc::<Interrupt>::default();
        let stop = interrupt.clone();
        #[cfg(all(feature = "node-compat", target_os = "linux"))]
        if let Some(node) = host.as_ref().and_then(|host| host.node.as_ref()) {
            let target = Arc::downgrade(&interrupt);
            node.borrow_mut().start_sigint(move || {
                let target = target.upgrade()?;
                let (tx, rx) = sync_channel(1);
                *target.trace.lock().ok()? = Some(tx);
                target.poke();
                // An idle realm has no active JS frames to print.
                rx.recv_timeout(Duration::from_millis(250)).ok()
            })?;
        }
        #[cfg(feature = "devtools")]
        let debug = Arc::<DebugSession>::default();
        #[cfg(feature = "devtools")]
        {
            let int_hook = Arc::downgrade(&stop);
            debug.set_interrupt_hook(move || {
                if let Some(int) = int_hook.upgrade() {
                    int.poke();
                }
            });
        }
        #[cfg(feature = "devtools")]
        let debug_for_thread = debug.clone();
        #[cfg(feature = "node-compat")]
        let stack_size = init.as_ref().and_then(|i| i.stack_size).unwrap_or(4 << 20);
        #[cfg(not(feature = "node-compat"))]
        let stack_size = 4 << 20;
        let thread = thread::Builder::new()
            .name("cavetto-js".into())
            .stack_size(stack_size)
            .spawn(move || {
                #[cfg(feature = "node-compat")]
                let child = match init.map(super::worker_data::Child::new).transpose() {
                    Ok(child) => child,
                    Err(err) => {
                        drop(replies.send((Instant::now(), Err(err))));
                        return;
                    }
                };
                let state = State {
                    #[cfg(feature = "node-compat")]
                    child,
                    #[cfg(feature = "node-compat")]
                    exit_code: Cell::new(None),
                    #[cfg(feature = "node-compat")]
                    async_context: host.as_ref().and_then(|h| h.node.as_ref()).map(|n| {
                        let n = n.borrow();
                        super::async_context::AsyncContext::new(
                            n.io.wake.clone(),
                            n.io.runtime.clone(),
                        )
                    }),
                    host,
                    active: Cell::new(false),
                    picker: Default::default(),
                    interrupt: stop,
                    cache,
                    cache_stats,
                    #[cfg(feature = "devtools")]
                    debug: Some(debug_for_thread),
                    #[cfg(feature = "devtools")]
                    allow_debugger_eval: Cell::new(false),
                    #[cfg(feature = "devtools")]
                    inspector_global: Cell::new(ptr_null_mut()),
                    scene: RefCell::default(),
                    error: RefCell::default(),
                    unhandled: Cell::new(0),
                };
                if let Err(e) = run(
                    engine,
                    &state,
                    name,
                    source,
                    || {
                        // Anchor on the owning thread. Descheduling the receiver
                        // cannot grant extra JS time or admit an expired worker.
                        let deadline = first_deadline(init_deadline, Instant::now(), budget);
                        if Instant::now() >= init_deadline {
                            return Err(INIT_EXPIRED.into());
                        }
                        ready_tx.send(deadline).map_err(|_| "runtime closed")?;
                        if state.interrupt.requested.load(Ordering::Acquire)
                            || Instant::now() >= deadline
                        {
                            return Err(TURN_EXPIRED.into());
                        }
                        Ok(())
                    },
                    |scene| {
                        replies
                            .send((Instant::now(), Ok(scene)))
                            .map_err(|_| "runtime closed")?;
                        Ok(commands.recv().ok())
                    },
                ) {
                    #[cfg(feature = "node-compat")]
                    if let Some(code) = state.exit_code.get() {
                        let _ = replies.send((Instant::now(), Ok(Completed {
                            thread_cpu: thread_cpu(),
                            scene: state.scene.take(),
                            value: Ok(String::new()),
                            exit_code: Some(code),
                        })));
                        return;
                    }
                    let _ = replies.send((Instant::now(), Err(e)));
                }
            })
            .map_err(|e| e.to_string())?;
        let worker = Self {
            commands: Some(tx),
            replies: rx,
            interrupt,
            #[cfg(feature = "devtools")]
            debug,
            lifecycle: RefCell::new(crate::lifecycle::Lifecycle::new(budget)),
            app_gc_heap_bytes,
            thread: Some(thread),
        };
        let deadline =
            match ready_rx.recv_timeout(init_deadline.saturating_duration_since(Instant::now())) {
                Ok(deadline) => deadline,
                Err(RecvTimeoutError::Disconnected) => {
                    // Before JS, the worker sends the actual bootstrap/compiler
                    // error before closing its readiness channel.
                    return match worker.replies.try_recv() {
                        Ok((_, Err(error))) => Err(error),
                        _ => Err("SpiderMonkey initialization failed".into()),
                    };
                }
                Err(RecvTimeoutError::Timeout) => {
                    worker.interrupt.request();
                    drop(ready_rx);
                    return Err(INIT_EXPIRED.into());
                }
            };
        // No debugger handle exists until publication. Neither pauses nor a
        // late wake of the receiving thread may extend the first turn. Use
        // the worker's completion time to classify an already queued reply.
        match worker
            .replies
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok((finished, result)) if finished < deadline => Ok((worker, result?)),
            Err(RecvTimeoutError::Disconnected) => Err("SpiderMonkey worker exited".into()),
            _ => {
                worker.interrupt.request();
                Err(if deadline == init_deadline {
                    INIT_EXPIRED
                } else {
                    TURN_EXPIRED
                }
                .into())
            }
        }
    }

    pub(crate) fn send(&self, scene: Scene, payload: Input) -> Result<Instant, String> {
        #[cfg(feature = "devtools")]
        self.debug.begin_turn();
        let start = Instant::now();
        self.commands
            .as_ref()
            .unwrap()
            .send((scene, payload))
            .map_err(|_| "JS worker closed")?;
        self.lifecycle.borrow_mut().dispatched();
        Ok(start)
    }

    fn execution_time(&self, start: Instant, end: Instant) -> Duration {
        #[cfg(feature = "devtools")]
        return self.debug.execution_time(start, end);
        #[cfg(not(feature = "devtools"))]
        end.saturating_duration_since(start)
    }

    pub(crate) fn receive(&self, start: Instant) -> Reply {
        self.receive_with_wait(start, || Duration::ZERO)
    }

    pub(crate) fn receive_with_wait(
        &self,
        start: Instant,
        native_wait: impl Fn() -> Duration,
    ) -> Reply {
        // Only the worker's bounded synchronous child wait is credited.
        // It can start after recv_timeout was armed. Recheck on both paths,
        // while the debugger clock continues to charge running JS.
        let limit = || self.turn_budget().saturating_add(native_wait());
        loop {
            #[cfg(feature = "devtools")]
            let remaining = self.debug.wait_budget(start, limit());
            #[cfg(not(feature = "devtools"))]
            let remaining = limit().saturating_sub(start.elapsed());
            match self.replies.recv_timeout(remaining) {
                Ok((finished, result)) if self.execution_time(start, finished) < limit() => {
                    if result.is_ok() {
                        self.lifecycle.borrow_mut().completed(finished);
                    }
                    return result;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("SpiderMonkey worker exited".into());
                }
                Err(RecvTimeoutError::Timeout)
                    if self.execution_time(start, Instant::now()) < limit() =>
                {
                    continue;
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {
                    self.interrupt.request();
                    #[cfg(feature = "devtools")]
                    self.debug.expire_turn();
                    return Err(TURN_EXPIRED.into());
                }
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        #[cfg(feature = "devtools")]
        {
            self.debug.clear_interrupt_hook();
            self.debug.detach();
        }
        self.commands.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(feature = "devtools")]
fn ptr_null_mut<T>() -> *mut T {
    std::ptr::null_mut()
}

// SAFETY: This pointer is only used by JS_RequestInterruptCallback, which
// SpiderMonkey permits on any thread. Context destruction holds the same lock.
pub(super) struct InterruptTarget(pub(super) NonNull<RawJSContext>);
unsafe impl Send for InterruptTarget {}

#[derive(Default)]
pub(super) struct Interrupt {
    pub(super) requested: AtomicBool,
    #[cfg(all(feature = "node-compat", target_os = "linux"))]
    pub(super) trace: Mutex<Option<SyncSender<String>>>,
    pub(super) target: Mutex<Option<InterruptTarget>>,
}

impl Interrupt {
    fn request(&self) {
        self.requested.store(true, Ordering::Release);
        self.poke();
    }

    pub(super) fn poke(&self) {
        if let Some(target) = self.target.lock().unwrap().as_ref() {
            // SAFETY: `InterruptTarget` is installed only while its owning
            // `Context` is alive and removed under the same mutex before context
            // destruction; SpiderMonkey allows requesting an interrupt from any
            // thread while that context exists.
            unsafe { js::JS_RequestInterruptCallback(target.0.as_ptr()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_never_stacks_its_allowance_with_the_first_turn() {
        let began = Instant::now();
        let limit = began + INITIALIZATION_TIMEOUT;
        let turn = Duration::from_secs(3);
        assert_eq!(first_deadline(limit, began, turn), began + turn);
        assert_eq!(
            first_deadline(limit, limit - Duration::from_millis(20), turn),
            limit
        );
        assert_eq!(first_deadline(limit, limit, turn), limit);
        assert_eq!(first_deadline(limit, began, Duration::MAX), limit);
    }
}
