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
        mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError},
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

// A thread that never picks up its command must not block the owner forever.
// This wall-clock cap is separate from the generation's execution policy.
const QUEUE_TIMEOUT: Duration = Duration::from_secs(5);
const QUEUE_EXPIRED: &str = "SpiderMonkey command queue timeout";

fn queue_left(queued: Instant, now: Instant) -> Duration {
    QUEUE_TIMEOUT.saturating_sub(now.saturating_duration_since(queued))
}

struct Command {
    queued: Instant,
    #[cfg(all(feature = "node-compat", target_os = "linux"))]
    budget: Duration,
    scene: Scene,
    payload: Input,
    // Coalesced wake-up only. The actual start belongs to this worker.
    batch: Option<SyncSender<()>>,
}

// The host can be parked on a different VM's deadline. Wake it after
// publishing the reply, including the error and explicit exit paths.
struct WakeOnReply(SyncSender<()>);

impl Drop for WakeOnReply {
    fn drop(&mut self) {
        let _ = self.0.try_send(());
    }
}

pub(crate) struct Worker {
    commands: Option<SyncSender<Command>>,
    starts: Receiver<Instant>,
    running: Cell<Option<Instant>>,
    ready: RefCell<Option<(Instant, Reply)>>,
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
        let (tx, commands) = sync_channel::<Command>(1);
        let (started, starts) = sync_channel(1);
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
                let mut wake = None;
                if let Err(e) = run(
                    engine,
                    &state,
                    name,
                    source,
                    || {
                        // Anchor on the owning thread. Descheduling the receiver
                        // cannot grant extra JS time or admit an expired worker.
                        let deadline = first_deadline(init_deadline, Instant::now(), budget);
                        #[cfg(all(feature = "node-compat", target_os = "linux"))]
                        {
                            *state.interrupt.clock_deadline.lock().unwrap() = Some(deadline);
                        }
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
                        drop(wake.take());
                        let Ok(command) = commands.recv() else {
                            return Ok(None);
                        };
                        // One command is in flight per VM. Publish its actual
                        // start without waiting for a batched host to collect it.
                        let start = Instant::now();
                        #[cfg(all(feature = "node-compat", target_os = "linux"))]
                        {
                            *state.interrupt.clock_deadline.lock().unwrap() =
                                start.checked_add(command.budget);
                        }
                        started.try_send(start).map_err(|_| "runtime closed")?;
                        if let Some(batch) = command.batch {
                            let _ = batch.try_send(());
                            wake = Some(WakeOnReply(batch));
                        }
                        if queue_left(command.queued, start).is_zero()
                            || state.interrupt.requested.load(Ordering::Acquire)
                        {
                            return Ok(None);
                        }
                        Ok(Some((command.scene, command.payload)))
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
            starts,
            running: Cell::new(None),
            ready: RefCell::new(None),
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

    pub(crate) fn send(
        &self,
        scene: Scene,
        payload: Input,
        batch: Option<SyncSender<()>>,
    ) -> Result<Instant, String> {
        #[cfg(feature = "devtools")]
        self.debug.begin_turn(batch.clone());
        let queued = Instant::now();
        self.commands
            .as_ref()
            .unwrap()
            .try_send(Command {
                queued,
                #[cfg(all(feature = "node-compat", target_os = "linux"))]
                budget: self.turn_budget(),
                scene,
                payload,
                batch,
            })
            .map_err(|error| match error {
                TrySendError::Full(_) => "JS worker queue full",
                TrySendError::Disconnected(_) => "JS worker closed",
            })?;
        self.lifecycle.borrow_mut().dispatched();
        Ok(queued)
    }

    // A batch observes every worker without parking on one VM's debugger.
    // Only receive consumes the cached timestamps and classifies the result.
    pub(crate) fn pending_limit(&self, queued: Instant, now: Instant) -> Duration {
        let start = match self.running.get() {
            Some(start) => start,
            None => match self.starts.try_recv() {
                Ok(start) => {
                    self.running.set(Some(start));
                    start
                }
                Err(TryRecvError::Empty) => return queue_left(queued, now),
                Err(TryRecvError::Disconnected) => return Duration::ZERO,
            },
        };
        if queue_left(queued, start).is_zero() || self.ready.borrow().is_some() {
            return Duration::ZERO;
        }
        match self.replies.try_recv() {
            Ok(reply) => {
                *self.ready.borrow_mut() = Some(reply);
                return Duration::ZERO;
            }
            Err(TryRecvError::Disconnected) => return Duration::ZERO,
            Err(TryRecvError::Empty) => {}
        }
        #[cfg(feature = "devtools")]
        return self.debug.pending_limit(start, now, self.turn_budget());
        #[cfg(not(feature = "devtools"))]
        self.turn_budget()
            .saturating_sub(now.saturating_duration_since(start))
    }

    fn expire(&self, reason: &str) -> Reply {
        self.interrupt.request();
        #[cfg(feature = "devtools")]
        self.debug.expire_turn();
        Err(reason.into())
    }

    fn execution_time(&self, start: Instant, end: Instant) -> Duration {
        #[cfg(feature = "devtools")]
        return self.debug.execution_time(start, end);
        #[cfg(not(feature = "devtools"))]
        end.saturating_duration_since(start)
    }

    pub(crate) fn receive(&self, queued: Instant) -> Reply {
        self.receive_with_wait(queued, || Duration::ZERO)
    }

    pub(crate) fn receive_with_wait(
        &self,
        queued: Instant,
        native_wait: impl Fn() -> Duration,
    ) -> Reply {
        let start = self.running.take().map_or_else(
            || self.starts.recv_timeout(queue_left(queued, Instant::now())),
            Ok,
        );
        let start = match start {
            Ok(start) if !queue_left(queued, start).is_zero() => start,
            Err(RecvTimeoutError::Disconnected) => return Err("SpiderMonkey worker exited".into()),
            Ok(_) | Err(RecvTimeoutError::Timeout) => return self.expire(QUEUE_EXPIRED),
        };
        // Only the worker's bounded synchronous child wait is credited.
        // It can start after recv_timeout was armed. Recheck on both paths,
        // while the debugger clock continues to charge running JS.
        let limit = || self.turn_budget().saturating_add(native_wait());
        loop {
            #[cfg(feature = "devtools")]
            let remaining = self.debug.wait_budget(start, limit());
            #[cfg(not(feature = "devtools"))]
            let remaining = limit().saturating_sub(start.elapsed());
            let reply = self.ready.borrow_mut().take();
            match reply.map_or_else(|| self.replies.recv_timeout(remaining), Ok) {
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
                Ok(_) | Err(RecvTimeoutError::Timeout) => return self.expire(TURN_EXPIRED),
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
    clock_wake: std::sync::Condvar,
    #[cfg(all(feature = "node-compat", target_os = "linux"))]
    clock_deadline: Mutex<Option<Instant>>,
    #[cfg(all(feature = "node-compat", target_os = "linux"))]
    pub(super) trace: Mutex<Option<SyncSender<String>>>,
    pub(super) target: Mutex<Option<InterruptTarget>>,
}

impl Interrupt {
    #[cfg(all(feature = "node-compat", target_os = "linux"))]
    pub(super) fn wait_wasi_clock(&self, nanos: u64) -> bool {
        let Ok(mut guard) = self.clock_deadline.lock() else {
            return false;
        };
        let Some(deadline) = *guard else {
            return false;
        };
        let Some(end) = Instant::now().checked_add(Duration::from_nanos(nanos)) else {
            return false;
        };
        if end >= deadline {
            return false;
        }
        loop {
            let now = Instant::now();
            if self.requested.load(Ordering::Acquire) || now >= deadline {
                return false;
            }
            if now >= end {
                return true;
            }
            let Ok((next, _)) = self.clock_wake.wait_timeout(guard, end - now) else {
                return false;
            };
            guard = next;
        }
    }

    fn request(&self) {
        #[cfg(all(feature = "node-compat", target_os = "linux"))]
        let guard = self.clock_deadline.lock().unwrap_or_else(|e| e.into_inner());
        self.requested.store(true, Ordering::Release);
        #[cfg(all(feature = "node-compat", target_os = "linux"))]
        {
            drop(guard);
            self.clock_wake.notify_all();
        }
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

    // Drive the transport with stamped messages, without depending on OS
    // scheduling or making the test sleep through the queue allowance.
    fn in_flight(budget: Duration) -> (Worker, SyncSender<Instant>, SyncSender<(Instant, Reply)>) {
        let (started, starts) = sync_channel(1);
        let (finished, replies) = sync_channel(1);
        let mut lifecycle = crate::lifecycle::Lifecycle::new(budget);
        lifecycle.dispatched();
        let worker = Worker {
            commands: None,
            starts,
            running: Cell::new(None),
            ready: RefCell::new(None),
            replies,
            interrupt: Arc::default(),
            #[cfg(feature = "devtools")]
            debug: Arc::default(),
            lifecycle: RefCell::new(lifecycle),
            app_gc_heap_bytes: None,
            thread: None,
        };
        (worker, started, finished)
    }

    #[test]
    fn late_collection_counts_only_the_worker_turn() {
        let ms = Duration::from_millis;
        let (worker, started, finished) = in_flight(ms(10));
        let queued = Instant::now() - QUEUE_TIMEOUT - ms(20);
        let start = queued + QUEUE_TIMEOUT - ms(1);
        assert_eq!(worker.pending_limit(queued, start), ms(1));
        started.try_send(start).unwrap();
        assert_eq!(worker.pending_limit(queued, start + ms(3)), ms(7));
        assert_eq!(worker.pending_limit(queued, start + ms(8)), ms(2));
        let reply = Completed {
            thread_cpu: None,
            #[cfg(feature = "node-compat")]
            exit_code: None,
            scene: Scene::default(),
            value: Ok(String::new()),
        };
        assert!(finished.try_send((start + ms(9), Ok(reply))).is_ok());
        assert_eq!(worker.pending_limit(queued, start + ms(9)), Duration::ZERO);
        assert!(worker.receive(queued).is_ok());
        assert_eq!(worker.lifecycle().completed_turns, 1);
        assert!(worker.running.get().is_none());
    }

    #[test]
    fn command_and_execution_expire_at_separate_boundaries() {
        let budget = Duration::from_millis(10);
        let queued = Instant::now() - QUEUE_TIMEOUT;
        for acknowledged in [false, true] {
            let (worker, started, _finished) = in_flight(budget);
            if acknowledged {
                started.try_send(queued + QUEUE_TIMEOUT).unwrap();
            }
            let result = worker.receive_with_wait(queued, || Duration::MAX);
            assert_eq!(result.err().as_deref(), Some(QUEUE_EXPIRED));
            assert!(worker.interrupt.requested.load(Ordering::Acquire));
        }
        let (worker, started, finished) = in_flight(budget);
        let start = queued + budget;
        started.try_send(start).unwrap();
        assert!(finished
            .try_send((start + budget, Err("late".into())))
            .is_ok());
        assert_eq!(worker.receive(queued).err().as_deref(), Some(TURN_EXPIRED));
        assert!(worker.interrupt.requested.load(Ordering::Acquire));
    }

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
