//! Node-only host job queue using mozjs's supported RustJobQueue glue.
//! Pending reactions carry GC-traced metadata at registration. For optimized
//! already-settled reactions/thenables SpiderMonkey omits the metadata; the
//! embedding records enqueue scopes at every scope and job transition, using
//! the native regular microtask count. Only one realm and no debugger queue
//! are supported by this Core. A queue mismatch fails the generation.
use super::{exception, State};
use mozjs::jsapi::Heap;
use mozjs::{
    context::{JSContext, RawJSContext},
    gc::Traceable,
    glue,
    jsapi::{self as js, JSFunction, JSObject, JSTracer},
    realm::AutoRealm,
    rooted,
    rust::wrappers2 as api,
};
#[cfg(not(target_os = "wasi"))]
use std::sync::Arc;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::c_void,
    ptr::{self, NonNull},
    sync::Mutex,
    time::{Duration, Instant},
};
type Root = std::rc::Rc<Box<Heap<*mut JSObject>>>;
fn root(v: *mut JSObject) -> Root {
    std::rc::Rc::new(Heap::boxed(v))
}
struct Dispatch {
    due: Instant,
    ptr: usize,
}
struct DispatchQueue {
    closed: bool,
    items: Vec<Dispatch>,
}
struct Dispatcher {
    queue: Mutex<DispatchQueue>,
    #[cfg(not(target_os = "wasi"))]
    wake: Arc<super::super::node_io::Wake>,
    #[cfg(not(target_os = "wasi"))]
    runtime: tokio::runtime::Handle,
    #[cfg(not(target_os = "wasi"))]
    closed: tokio::sync::watch::Sender<bool>,
}
pub(super) struct AsyncContext {
    current: RefCell<Root>,
    empty: RefCell<Root>,
    queued: RefCell<VecDeque<(usize, Root)>>,
    #[cfg(not(target_os = "wasi"))]
    rejections: RefCell<VecDeque<(Root, bool)>>,
    #[cfg(not(target_os = "wasi"))]
    notifying: RefCell<VecDeque<(Root, bool)>>,
    count: Cell<usize>,
    cleanup: RefCell<VecDeque<(Box<Heap<*mut JSFunction>>, Root)>>,
    tracer_installed: Cell<bool>,
    draining: Cell<bool>,
    queue: Cell<*mut glue::RustJobQueue>,
    dispatcher: Box<Dispatcher>,
}
impl AsyncContext {
    #[cfg(not(target_os = "wasi"))]
    pub fn new(wake: Arc<super::super::node_io::Wake>, runtime: tokio::runtime::Handle) -> Self {
        Self::new_with_dispatcher(Dispatcher {
            queue: Mutex::new(DispatchQueue {
                closed: false,
                items: vec![],
            }),
            wake,
            runtime,
            closed: tokio::sync::watch::channel(false).0,
        })
    }
    #[cfg(target_os = "wasi")]
    pub fn new_web() -> Self {
        Self::new_with_dispatcher(Dispatcher {
            queue: Mutex::new(DispatchQueue {
                closed: false,
                items: vec![],
            }),
        })
    }
    fn new_with_dispatcher(dispatcher: Dispatcher) -> Self {
        Self {
            current: RefCell::new(root(ptr::null_mut())),
            empty: RefCell::new(root(ptr::null_mut())),
            queued: RefCell::default(),
            #[cfg(not(target_os = "wasi"))]
            rejections: RefCell::default(),
            #[cfg(not(target_os = "wasi"))]
            notifying: RefCell::default(),
            count: Cell::new(0),
            cleanup: RefCell::default(),
            tracer_installed: Cell::new(false),
            draining: Cell::new(false),
            queue: Cell::new(ptr::null_mut()),
            dispatcher: Box::new(dispatcher),
        }
    }
    /// Installs this queue and its host callbacks on `cx`.
    ///
    /// # Safety
    ///
    /// `cx` must be the single-threaded SpiderMonkey context that owns
    /// `self`, `state` must remain at a stable address for the full lifetime
    /// of that context and every callback registered here, and this method
    /// must be called at most once per context before any job is queued.
    pub unsafe fn install(&self, cx: &mut JSContext, state: &State) -> bool {
        let q = glue::CreateJobQueue(&glue::JobQueueTraps {
            getHostDefinedData: Some(host_data),
            getHostDefinedGlobal: Some(host_global),
            runJobs: Some(run_jobs),
            traceNonGCThingMicroTask: None,
        });
        if q.is_null() {
            return false;
        }
        self.queue.set(q);
        api::SetJobQueue(cx, q.cast());
        // Use the existing C++ glue for ownership of Dispatchable, but own
        // the callback closure instead of its intentionally leaked helper.
        js::InitAsyncTaskCallbacks(
            cx.raw_cx(),
            Some(dispatch),
            Some(dispatch_delayed),
            None,
            None,
            ptr::from_ref(&*self.dispatcher).cast_mut().cast(),
        );
        let installed =
            api::JS_AddExtraGCRootsTracer(cx, Some(trace), ptr::from_ref(state).cast_mut().cast());
        self.tracer_installed.set(installed);
        if installed {
            api::SetHostCleanupFinalizationRegistryCallback(
                cx,
                Some(schedule_cleanup),
                ptr::from_ref(state).cast_mut().cast(),
            )
        }
        installed
    }
    /// Removes this queue and its host callbacks from `cx` and releases queued
    /// dispatchables.
    ///
    /// # Safety
    ///
    /// `cx` and `state` must be the same live context/state pair passed to
    /// [`Self::install`], and the caller must have exclusive access to `cx` so
    /// no job callback can run while the queue is being torn down.
    pub unsafe fn close(&self, cx: &mut JSContext, state: &State) {
        if self.queue.get().is_null() {
            return;
        }
        let mut queue = self.dispatcher.queue.lock().unwrap();
        queue.closed = true;
        #[cfg(not(target_os = "wasi"))]
        self.dispatcher.closed.send_replace(true);
        let pending = std::mem::take(&mut queue.items);
        drop(queue);
        for d in pending {
            glue::DispatchableRun(
                cx.raw_cx(),
                d.ptr as *mut _,
                js::Dispatchable_MaybeShuttingDown::ShuttingDown,
            );
        }
        api::ShutdownAsyncTasks(cx);
        if self.tracer_installed.replace(false) {
            api::SetHostCleanupFinalizationRegistryCallback(cx, None, ptr::null_mut());
            api::JS_RemoveExtraGCRootsTracer(
                cx,
                Some(trace),
                ptr::from_ref(state).cast_mut().cast(),
            );
        }
        #[cfg(not(target_os = "wasi"))]
        {
            self.rejections.borrow_mut().clear();
            self.notifying.borrow_mut().clear();
        }
        self.cleanup.borrow_mut().clear();
        self.queued.borrow_mut().clear();
        self.current.replace(root(ptr::null_mut()));
        self.empty.replace(root(ptr::null_mut()));
        api::SetJobQueue(cx, ptr::null_mut());
        glue::DeleteJobQueue(self.queue.replace(ptr::null_mut()));
    }
    // Never call application code from the engine rejection tracker. A handler
    // attached during the same checkpoint cancels the pending notification.
    #[cfg(not(target_os = "wasi"))]
    pub(super) fn track_rejection(&self, promise: *mut JSObject, handled: bool) {
        if handled {
            for queue in [&self.rejections, &self.notifying] {
                let mut pending = queue.borrow_mut();
                if let Some(index) = pending.iter().position(|(item, _)| item.get() == promise) {
                    pending.remove(index);
                    return;
                }
            }
        }
        self.rejections
            .borrow_mut()
            .push_back((root(promise), handled));
    }

    // Keep the current batch rooted across callbacks. New rejections wait until
    // the next tick and promise queues have both drained again.
    #[cfg(not(target_os = "wasi"))]
    pub(super) fn notify_rejections(
        &self,
        cx: &mut JSContext,
        global: mozjs::rust::HandleObject,
    ) -> Result<bool, String> {
        use mozjs::{
            gc::ValueArray,
            jsapi::HandleValueArray,
            jsval::{ObjectValue, UndefinedValue},
        };
        if self.rejections.borrow().is_empty() {
            return Ok(false);
        }
        self.notifying.swap(&self.rejections);
        loop {
            let next = self.notifying.borrow_mut().pop_front();
            let Some((target, handled)) = next else { break };
            rooted!(&in(cx) let promise = target.get());
            rooted!(&in(cx) let mut reason = UndefinedValue());
            rooted!(&in(cx) let mut result = UndefinedValue());
            // SAFETY: The queue traces rejected promises until they are moved onto
            // this thread's root stack. All handles are local to the single app realm.
            unsafe {
                api::JS_GetPromiseResult(promise.handle(), reason.handle_mut());
                rooted!(&in(cx) let args = ValueArray::new([reason.get(), ObjectValue(promise.get())]));
                let name = if handled {
                    c"__cavettoNodeRejectionHandled"
                } else {
                    c"__cavettoNodeUnhandledRejection"
                };
                if !api::JS_CallFunctionName(
                    cx,
                    global,
                    name.as_ptr(),
                    &HandleValueArray::from(&args),
                    result.handle_mut(),
                ) {
                    return Err(exception(cx));
                }
            }
            if !handled && !(result.get().is_boolean() && result.get().to_boolean()) {
                return Err("unhandled Promise rejection".into());
            }
        }
        Ok(true)
    }

    fn record(&self, cx: *mut RawJSContext) -> Result<(), String> {
        // SAFETY: `cx` is the live context passed in by the job-queue callback
        // owner, and this JSAPI call only reads its microtask bookkeeping.
        let n = unsafe { js::GetRegularMicroTaskCount(cx) };
        // SAFETY: Same live context as above; the query does not retain `cx`.
        let has_debugger_jobs = unsafe { js::HasDebuggerMicroTasks(cx) };
        if n < self.count.get() || has_debugger_jobs {
            return Err("unsupported async job queue mutation".into());
        }
        let delta = n - self.count.replace(n);
        if delta > 0 {
            let current = self.current.borrow();
            let mut q = self.queued.borrow_mut();
            if let Some((k, last)) = q.back_mut() {
                if std::rc::Rc::ptr_eq(&current, last) {
                    *k += delta;
                    return Ok(());
                }
            }
            q.push_back((delta, current.clone()));
        }
        Ok(())
    }
    fn next(&self) -> Result<Root, String> {
        let mut q = self.queued.borrow_mut();
        let (n, r) = q.front_mut().ok_or("async job queue underflow")?;
        let r = r.clone();
        *n -= 1;
        if *n == 0 {
            q.pop_front();
        }
        self.count.set(self.count.get() - 1);
        Ok(r)
    }
    fn ready(&self) -> Vec<Dispatch> {
        let mut q = self.dispatcher.queue.lock().unwrap();
        let now = Instant::now();
        let mut ready = Vec::new();
        let mut i = 0;
        while i < q.items.len() {
            if q.items[i].due <= now {
                ready.push(q.items.remove(i));
            } else {
                i += 1
            }
        }
        ready
    }
}
// SAFETY: The context private slot is initialized with the owning `State` before
// any callback is registered and stays valid for the context lifetime; only the
// context's owner thread invokes this helper.
unsafe fn state(cx: *mut RawJSContext) -> &'static State {
    &*js::JS_GetContextPrivate(cx).cast::<State>()
}
// SAFETY: `cx` must carry the `State` initialized by `Context`; `async_context`
// is installed before any job callback can call this and is cleared only after
// callbacks are unregistered during context teardown.
unsafe fn ctx(cx: *mut RawJSContext) -> &'static AsyncContext {
    state(cx).async_context.as_ref().unwrap()
}
// SAFETY: Registered as the extra GC roots tracer with `data` pointing at the
// live `State`; SpiderMonkey calls it on the context thread during GC while all
// rooted heap pointers remain valid and all borrowed RefCells are drained
// without re-entering JS.
unsafe extern "C" fn trace(trc: *mut JSTracer, data: *mut c_void) {
    let a = (&*data.cast::<State>()).async_context.as_ref().unwrap();
    a.current.borrow().trace(trc);
    a.empty.borrow().trace(trc);
    #[cfg(not(target_os = "wasi"))]
    for (promise, _) in a
        .rejections
        .borrow()
        .iter()
        .chain(a.notifying.borrow().iter())
    {
        promise.trace(trc);
    }
    for (_, r) in a.queued.borrow().iter() {
        r.trace(trc);
    }
    for (fun, global) in a.cleanup.borrow().iter() {
        fun.trace(trc);
        global.trace(trc)
    }
}
// SAFETY: Registered with `data` pointing at the live `State`; the callback only
// roots the finalized function/global in the cleanup queue and never re-enters
// JSAPI or application code.
unsafe extern "C" fn schedule_cleanup(
    fun: *mut JSFunction,
    global: *mut JSObject,
    data: *mut c_void,
) {
    // GC callback: root only; never re-enter JSAPI or execute application code.
    let a = (&*data.cast::<State>()).async_context.as_ref().unwrap();
    a.cleanup
        .borrow_mut()
        .push_back((Heap::boxed(fun), root(global)));
}
// SAFETY: SpiderMonkey invokes this job-queue trap on the context owner thread
// with a live `cx` whose private slot holds `State`; `global` is a valid out
// handle for the current global and `data` receives the rooted current scope.
unsafe extern "C" fn host_data(
    cx: *mut RawJSContext,
    global: js::MutableHandleObject,
    data: js::MutableHandleObject,
) -> bool {
    let a = ctx(cx);
    global.set(js::CurrentGlobalOrNull(cx));
    data.set(a.current.borrow().get());
    true
}
// SAFETY: Invoked by SpiderMonkey on the context owner thread with a live `cx`
// and a writable `global` out-handle; only reads the current global.
unsafe extern "C" fn host_global(cx: *mut RawJSContext, global: js::MutableHandleObject) -> bool {
    global.set(js::CurrentGlobalOrNull(cx));
    true
}
// The generated mozjs binding models the C++ rvalue reference as an opaque
// pointer. Forward it unchanged to its own compiled C++ ownership adapter.
// SAFETY: SpiderMonkey calls this callback with the `data` pointer registered in
// `install` (a live `Dispatcher`) and passes ownership of the C++ dispatchable
// opaque pointer `p`, which is forwarded unchanged to the compiled adapter.
unsafe extern "C" fn dispatch(data: *mut c_void, p: *mut u8) -> bool {
    dispatch_delayed(data, p, 0)
}
// SAFETY: Same registration and ownership contract as `dispatch`; `delay` is
// interpreted as milliseconds, and every accepted dispatchable is stored in the
// queue until it is run or shut down by `close`.
unsafe extern "C" fn dispatch_delayed(data: *mut c_void, p: *mut u8, delay: u32) -> bool {
    let d = &*data.cast::<Dispatcher>();
    let mut q = d.queue.lock().unwrap();
    if q.closed {
        return false;
    }
    let mut slot: usize = 0;
    // SAFETY: `accept` is called synchronously by `DispatchToEventLoop` with
    // `closure` pointing at the live local `slot`; writing the opaque pointer
    // into that `usize` is the glue's expected ownership transfer.
    unsafe extern "C" fn accept(data: *mut c_void, p: *mut glue::DispatchablePointer) -> bool {
        *data.cast::<usize>() = p as usize;
        true
    }
    let mut callback = glue::EventLoopCallbackData {
        dispatchCallback: Some(accept),
        closure: ptr::from_mut(&mut slot).cast(),
    };
    if !glue::DispatchToEventLoop(ptr::from_mut(&mut callback).cast(), p.cast()) {
        return false;
    }
    q.items.push(Dispatch {
        due: Instant::now() + Duration::from_millis(delay as u64),
        ptr: slot,
    });
    #[cfg(not(target_os = "wasi"))]
    if delay == 0 {
        drop(q);
        d.wake.notify();
    } else {
        let mut closed = d.closed.subscribe();
        let wake = d.wake.clone();
        let due = tokio::time::Instant::from_std(q.items.last().unwrap().due);
        d.runtime.spawn(async move {
            if *closed.borrow() {
                return;
            }
            tokio::select! {_=closed.changed()=>{},_=tokio::time::sleep_until(due)=>wake.notify()}
        });
        drop(q);
    }
    true
}
// SAFETY: Registered as the `swap` JS function on a context carrying `State`;
// SpiderMonkey supplies a live `cx`/`vp` pair, and this callback only mutates
// the rooted async snapshot on the context owner thread.
pub(super) unsafe extern "C" fn swap(cx: *mut RawJSContext, argc: u32, vp: *mut js::Value) -> bool {
    super::callback(cx, argc, vp, |state, cx, args| {
        let a = state
            .async_context
            .as_ref()
            .ok_or("async context disabled")?;
        let prev = a.current.borrow().get();
        if argc > 0 {
            let v = args.get(0).get();
            if !v.is_object() {
                return Err("async snapshot must be an object".into());
            }
            a.record(cx.raw_cx())?;
            let r = root(v.to_object());
            if a.empty.borrow().get().is_null() {
                a.empty.replace(r.clone());
            }
            a.current.replace(r);
        }
        args.rval().set(if prev.is_null() {
            mozjs::jsval::NullValue()
        } else {
            mozjs::jsval::ObjectValue(prev)
        });
        Ok(())
    })
}
// SAFETY: Installed through `SetJobQueue` with a live `State` in the context
// private slot; SpiderMonkey invokes it only on the owning thread, and all
// dispatchables/rooted values stay alive in `AsyncContext` for the whole call.
unsafe extern "C" fn run_jobs(raw: *mut RawJSContext) {
    let state = state(raw);
    let a = ctx(raw);
    if a.draining.replace(true) {
        return;
    }
    let mut cx = JSContext::from_ptr(NonNull::new_unchecked(raw));
    let result = (|| -> Result<(), String> {
        // Capture unrecorded optimized jobs in the current scope before
        // changing to the neutral dispatcher scope.
        a.record(raw)?;
        rooted!(&in(&mut cx) let saved=a.current.borrow().get());
        a.current.replace(a.empty.borrow().clone());
        for d in a.ready() {
            glue::DispatchableRun(
                raw,
                d.ptr as *mut _,
                js::Dispatchable_MaybeShuttingDown::NotShuttingDown,
            );
        }
        a.record(raw)?;
        while js::HasRegularMicroTasks(raw) {
            #[cfg(not(target_os = "wasi"))]
            if state
                .interrupt
                .requested
                .load(std::sync::atomic::Ordering::Acquire)
            {
                return Err("async jobs interrupted".into());
            }
            let fallback = a.next()?;
            rooted!(&in(&mut cx) let fallback_value=fallback.get());
            // Use upstream glue's out-handle ABI, not a C++ JS::Value
            // return-by-value. MSVC returns nontrivial aggregates differently.
            rooted!(&in(&mut cx) let mut task=mozjs::jsval::UndefinedValue());
            api::JS_DequeueNextMicroTask(&cx, task.handle_mut());
            let job = js::ToMaybeWrappedJSMicroTask(&task.get());
            if job.is_null() {
                return Err("unexpected host microtask".into());
            }
            rooted!(&in(&mut cx) let job=job);
            rooted!(&in(&mut cx) let global=js::GetExecutionGlobalFromJSMicroTask(job.get()));
            if global.get().is_null() {
                return Err("microtask realm unavailable".into());
            }
            let mut realm = AutoRealm::new_from_handle(&mut cx, global.handle());
            let (_, cx) = realm.global_and_reborrow();
            rooted!(&in(cx) let mut incumbent=ptr::null_mut::<JSObject>());
            rooted!(&in(cx) let mut metadata=ptr::null_mut::<JSObject>());
            if !api::MaybeGetHostDefinedDataFromJSMicroTask(
                job.get(),
                incumbent.handle_mut(),
                metadata.handle_mut(),
            ) {
                return Err("microtask metadata unavailable".into());
            }
            a.current.replace(if metadata.get().is_null() {
                root(fallback_value.get())
            } else {
                root(metadata.get())
            });
            // Do not enable CanSkipAwait: optimized synchronous resumes can
            // otherwise bypass the host's scope transition.
            if !api::RunJSMicroTask(cx, job.handle()) {
                return Err(exception(cx));
            }
            a.record(raw)?;
            a.current.replace(a.empty.borrow().clone());
        }
        // FinalizationRegistry callbacks are separate cleanup jobs. The
        // engine does not run them automatically in an embedding.
        let count = a.cleanup.borrow().len();
        for _ in 0..count {
            let (f, g) = a
                .cleanup
                .borrow_mut()
                .pop_front()
                .ok_or("cleanup queue underflow")?;
            rooted!(&in(&mut cx) let function=f.get());
            rooted!(&in(&mut cx) let global=g.get());
            if global.get().is_null() {
                return Err("cleanup realm unavailable".into());
            }
            let mut realm = AutoRealm::new_from_handle(&mut cx, global.handle());
            let (global, cx) = realm.global_and_reborrow();
            rooted!(&in(cx) let mut result=mozjs::jsval::UndefinedValue());
            let args = js::HandleValueArray {
                length_: 0,
                elements_: ptr::null(),
            };
            if !api::JS_CallFunction(cx, global, function.handle(), &args, result.handle_mut()) {
                return Err(exception(cx));
            }
            a.record(raw)?;
            a.current.replace(a.empty.borrow().clone());
        }
        a.current.replace(root(saved.get()));
        Ok(())
    })();
    a.draining.set(false);
    if let Err(e) = result {
        *state.error.borrow_mut() = Some(e);
    }
}
