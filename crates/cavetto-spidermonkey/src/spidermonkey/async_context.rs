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
type DispatchPtr = NonNull<glue::DispatchablePointer>;
struct Dispatch {
    due: Instant,
    ptr: DispatchPtr,
}

// SAFETY: Promise.h transfers a unique dispatchable from an arbitrary
// worker to the owning JS thread. No thread dereferences this C++ wrapper
// in Rust. Only the owner takes it out of the mutex and consumes it once
// via DispatchableRun, including on shutdown. It is neither Copy nor Sync.
unsafe impl Send for Dispatch {}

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
    rejections: RefCell<VecDeque<(Root, Root)>>,
    #[cfg(not(target_os = "wasi"))]
    notifying: RefCell<VecDeque<(Root, Root)>>,
    #[cfg(not(target_os = "wasi"))]
    handled: RefCell<VecDeque<Root>>,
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
            #[cfg(not(target_os = "wasi"))]
            handled: RefCell::default(),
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
        let traps = glue::JobQueueTraps {
            getHostDefinedData: Some(host_data),
            getHostDefinedGlobal: Some(host_global),
            runJobs: Some(run_jobs),
            traceNonGCThingMicroTask: Some(trace_non_gc_task),
        };
        // SAFETY: The C++ constructor copies the complete table by value.
        // Each trap below uses SpiderMonkey's exact callback ABI.
        let q = unsafe { glue::CreateJobQueue(&traps) };
        if q.is_null() {
            return false;
        }
        self.queue.set(q);
        let owner = ptr::from_ref(state).cast_mut().cast();
        let dispatcher = ptr::from_ref(&*self.dispatcher).cast_mut().cast();
        // SAFETY: The owner pinned State and its boxed Dispatcher before
        // install. They outlive the queue, registered GC callbacks and
        // ShutdownAsyncTasks. No JS jobs have been accepted on this cx yet.
        let installed = unsafe {
            api::SetJobQueue(cx, q.cast());
            js::InitAsyncTaskCallbacks(
                cx.raw_cx(),
                Some(dispatch),
                Some(dispatch_delayed),
                None,
                None,
                dispatcher,
            );
            api::JS_AddExtraGCRootsTracer(cx, Some(trace), owner)
        };
        self.tracer_installed.set(installed);
        if installed {
            // SAFETY: The tracer now covers both slots pushed by the cleanup
            // callback. The same State is alive until close unregisters it.
            unsafe {
                api::SetHostCleanupFinalizationRegistryCallback(cx, Some(schedule_cleanup), owner)
            };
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
            // SAFETY: The closed gate transfers each unrun wrapper to the
            // context owner once, without holding the callback mutex.
            unsafe {
                glue::DispatchableRun(
                    cx.raw_cx(),
                    d.ptr.as_ptr(),
                    js::Dispatchable_MaybeShuttingDown::ShuttingDown,
                );
            }
        }
        // SAFETY: The same cx still owns the queue and callback data.
        // Stop all worker dispatch before unlinking roots or dropping State.
        unsafe { api::ShutdownAsyncTasks(cx) };
        if self.tracer_installed.replace(false) {
            // SAFETY: Remove the exact callback and data pointer previously
            // registered for this cx, before releasing any of its GC roots.
            unsafe {
                api::SetHostCleanupFinalizationRegistryCallback(cx, None, ptr::null_mut());
                api::JS_RemoveExtraGCRootsTracer(
                    cx,
                    Some(trace),
                    ptr::from_ref(state).cast_mut().cast(),
                );
            }
        }
        #[cfg(not(target_os = "wasi"))]
        {
            self.rejections.borrow_mut().clear();
            self.notifying.borrow_mut().clear();
            self.handled.borrow_mut().clear();
        }
        self.cleanup.borrow_mut().clear();
        self.queued.borrow_mut().clear();
        self.current.replace(root(ptr::null_mut()));
        self.empty.replace(root(ptr::null_mut()));
        // SAFETY: The non-null queue from CreateJobQueue is detached after
        // all workers have stopped and deleted exactly once on its owner.
        unsafe {
            api::SetJobQueue(cx, ptr::null_mut());
            glue::DeleteJobQueue(self.queue.replace(ptr::null_mut()));
        }
    }
    // Never call application code from the engine rejection tracker. A handler
    // attached during the same checkpoint cancels the pending notification.
    #[cfg(not(target_os = "wasi"))]
    pub(super) fn track_rejection(&self, promise: *mut JSObject, handled: bool) {
        if !handled {
            self.rejections.borrow_mut().push_back((root(promise), self.current.borrow().clone()));
            return;
        }
        // Roots follow a moving GC. Only compare the current pointer while
        // the queue is borrowed and no application code can run.
        let mut pending = self.rejections.borrow_mut();
        if let Some(index) = pending.iter().position(|(item, _)| item.get() == promise) {
            pending.remove(index);
        } else if !self.notifying.borrow().iter().any(|(item, _)| item.get() == promise) {
            // A later entry in the frozen batch has not been announced yet.
            // Only an already announced rejection gets a handled event.
            self.handled.borrow_mut().push_back(root(promise));
        }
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
        if self.rejections.borrow().is_empty() && self.handled.borrow().is_empty() {
            return Ok(false);
        }
        // Drain late handlers first, including those installed by a handler.
        // Only then freeze this checkpoint's unhandled notifications.
        let mut frozen = false;
        loop {
            let next = if frozen { None } else { self.handled.borrow_mut().pop_front() };
            let (target, frame) = if let Some(target) = next {
                (target, None)
            } else {
                if !frozen {
                    self.notifying.swap(&self.rejections);
                    frozen = true;
                }
                let Some((target, frame)) = self.notifying.borrow_mut().pop_front() else { break };
                (target, Some(frame))
            };
            let handled = frame.is_none();
            rooted!(&in(cx) let promise = target.get());
            rooted!(&in(cx) let saved = self.current.borrow().get());
            if let Some(frame) = frame {
                self.current.replace(frame);
            }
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
                let called = api::JS_CallFunctionName(
                    cx,
                    global,
                    name.as_ptr(),
                    &HandleValueArray::from(&args),
                    result.handle_mut(),
                );
                // Microtasks queued by this event inherit its frame, even
                // when the next notification belongs to another store.
                let recorded = if called { self.record(cx) } else { Ok(()) };
                if !handled {
                    self.current.replace(root(saved.get()));
                }
                recorded?;
                if !called {
                    return Err(exception(cx));
                }
            }
            if !handled && !(result.get().is_boolean() && result.get().to_boolean()) {
                return Err("unhandled Promise rejection".into());
            }
        }
        Ok(true)
    }

    fn record(&self, cx: &JSContext) -> Result<(), String> {
        // SAFETY: These queries only read this context's job counts. Neither
        // retains the pointer, invokes application code or triggers GC.
        let (n, has_debugger_jobs) = unsafe {
            (
                js::GetRegularMicroTaskCount(cx.raw_cx_no_gc()),
                js::HasDebuggerMicroTasks(cx.raw_cx_no_gc()),
            )
        };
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
        q.items.extract_if(.., |item| item.due <= now).collect()
    }
}

// Use a callback-local handle as the upper bound on the State borrow.
// SAFETY: Only the owning context's callbacks may call this helper, after
// Context::new installs its State pointer and before teardown removes it.
unsafe fn state(cx: &NonNull<RawJSContext>) -> &State {
    // SAFETY: The private slot holds this exact State, which outlives the
    // callback-local handle. No mutable State reference is constructed.
    unsafe { &*js::JS_GetContextPrivate(cx.as_ptr()).cast::<State>() }
}

// The RustJobQueue adapter invokes every trap unconditionally. Match the
// default Promise.h implementation for non-GC values: Cavetto never puts
// private host pointers into the engine microtask queue. Our extra roots
// are registered separately via JS_AddExtraGCRootsTracer.
extern "C" fn trace_non_gc_task(_: *mut JSTracer, _: *mut js::Value) {}

// SAFETY: Registered as the extra GC roots tracer with `data` pointing at the
// live `State`; SpiderMonkey calls it on the context thread during GC while all
// rooted heap pointers remain valid and all borrowed RefCells are drained
// without re-entering JS.
unsafe extern "C" fn trace(trc: *mut JSTracer, data: *mut c_void) {
    // SAFETY: The registered State and this engine-owned tracer remain live
    // throughout the callback. Trace all handles in place so a moving GC can
    // update each slot, without running JS while a RefCell is borrowed.
    unsafe {
        let Some(a) = (&*data.cast::<State>()).async_context.as_ref() else {
            return;
        };
        a.current.borrow().trace(trc);
        a.empty.borrow().trace(trc);
        #[cfg(not(target_os = "wasi"))]
        for (promise, frame) in a
            .rejections
            .borrow()
            .iter()
            .chain(a.notifying.borrow().iter())
        {
            promise.trace(trc);
            frame.trace(trc);
        }
        #[cfg(not(target_os = "wasi"))]
        for promise in a.handled.borrow().iter() {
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
    // SAFETY: install registered this exact State allocation on the owner,
    // and close unregisters the callback before releasing it.
    let state = unsafe { &*data.cast::<State>() };
    let Some(a) = state.async_context.as_ref() else {
        return;
    };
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
    let Some(cx) = NonNull::new(cx) else {
        return false;
    };
    // SAFETY: Both calls read only the live context from this queue's trap.
    // The returned global and current snapshot are assigned before any GC.
    let (state, current) = unsafe { (state(&cx), js::CurrentGlobalOrNull(cx.as_ptr())) };
    let Some(a) = state.async_context.as_ref() else {
        return false;
    };
    global.set(current);
    data.set(a.current.borrow().get());
    true
}
// SAFETY: Invoked by SpiderMonkey on the context owner thread with a live `cx`
// and a writable `global` out-handle; only reads the current global.
unsafe extern "C" fn host_global(cx: *mut RawJSContext, global: js::MutableHandleObject) -> bool {
    // SAFETY: The trap supplies the owner context and a rooted out-handle.
    global.set(unsafe { js::CurrentGlobalOrNull(cx) });
    true
}
// The generated mozjs binding models the C++ rvalue reference as an opaque
// pointer. Forward it unchanged to its own compiled C++ ownership adapter.
// SAFETY: SpiderMonkey calls this callback with the `data` pointer registered in
// `install` (a live `Dispatcher`) and passes ownership of the C++ dispatchable
// opaque pointer `p`, which is forwarded unchanged to the compiled adapter.
unsafe extern "C" fn dispatch(data: *mut c_void, p: *mut u8) -> bool {
    // SAFETY: The delayed callback takes the very same dispatchable and
    // registration pointer. Zero requests immediate owner-thread delivery.
    unsafe { dispatch_delayed(data, p, 0) }
}
// SAFETY: Same registration and ownership contract as `dispatch`; `delay` is
// interpreted as milliseconds, and every accepted dispatchable is stored in the
// queue until it is run or shut down by `close`.
unsafe extern "C" fn dispatch_delayed(data: *mut c_void, p: *mut u8, delay: u32) -> bool {
    // SAFETY: This boxed Dispatcher is shared across JS worker callbacks.
    // its synchronized queue stays allocated through ShutdownAsyncTasks.
    let d = unsafe { &*data.cast::<Dispatcher>() };
    let mut q = d.queue.lock().unwrap();
    if q.closed {
        return false;
    }
    let mut slot: Option<DispatchPtr> = None;
    // SAFETY: The upstream adapter calls accept synchronously, once, after
    // wrapping the unique C++ dispatchable. It never stores the closure.
    unsafe extern "C" fn accept(data: *mut c_void, p: *mut glue::DispatchablePointer) -> bool {
        let Some(task) = NonNull::new(p) else {
            return false;
        };
        // SAFETY: The closure points to slot below, exclusively borrowed for
        // the duration of DispatchToEventLoop. Preserve pointer provenance.
        unsafe { *data.cast::<Option<DispatchPtr>>() = Some(task) };
        true
    }
    let mut callback = glue::EventLoopCallbackData {
        dispatchCallback: Some(accept),
        closure: ptr::from_mut(&mut slot).cast(),
    };
    // SAFETY: The adapter consumes the original C++ rvalue reference once.
    // The local callback and slot remain live until it returns synchronously.
    if !unsafe { glue::DispatchToEventLoop(ptr::from_mut(&mut callback).cast(), p.cast()) } {
        return false;
    }
    let Some(ptr) = slot else { return false };
    q.items.push(Dispatch {
        due: Instant::now() + Duration::from_millis(u64::from(delay)),
        ptr,
    });
    #[cfg(not(target_os = "wasi"))]
    if delay == 0 {
        let wake = d.wake.clone();
        drop(q);
        wake.notify();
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
    let handler = |state: &State, cx: &mut JSContext, args: &js::CallArgs| -> Result<(), String> {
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
            a.record(cx)?;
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
    };
    // SAFETY: Forward the live JSNative arguments unchanged. The helper
    // borrows the argument vector only for this call and catches unwinding.
    unsafe { super::callback(cx, argc, vp, handler) }
}
// SAFETY: Installed through `SetJobQueue` with a live `State` in the context
// private slot; SpiderMonkey invokes it only on the owning thread, and all
// dispatchables/rooted values stay alive in `AsyncContext` for the whole call.
unsafe extern "C" fn run_jobs(raw: *mut RawJSContext) {
    let Some(raw) = NonNull::new(raw) else { return };
    // SAFETY: This queue belongs to the context currently invoking runJobs.
    let state = unsafe { state(&raw) };
    let Some(a) = state.async_context.as_ref() else {
        return;
    };
    if a.draining.replace(true) {
        return;
    }
    // SAFETY: SpiderMonkey grants exclusive context access to this callback.
    // Nested drains returned above, so only one local wrapper is created.
    let mut cx = unsafe { JSContext::from_ptr(raw) };
    // Keep the invoking scope rooted through GC, including the error path.
    rooted!(&in(&mut cx) let saved=a.current.borrow().get());
    let result = (|| -> Result<(), String> {
        // Capture optimized jobs before changing to the dispatcher scope.
        a.record(&cx)?;
        a.current.replace(a.empty.borrow().clone());
        for d in a.ready() {
            // SAFETY: This callback owns cx and each removed dispatchable.
            // No mutex is held and the C++ adapter deletes the wrapper.
            unsafe {
                glue::DispatchableRun(
                    cx.raw_cx(),
                    d.ptr.as_ptr(),
                    js::Dispatchable_MaybeShuttingDown::NotShuttingDown,
                );
            }
        }
        a.record(&cx)?;
        // Snapshot the cleanup batch once, after the initial microtasks.
        // Each registry job gets its own microtask checkpoint, including
        // the last one. A GC during a callback cannot extend this batch.
        let mut cleanups_left = None;
        loop {
            // SAFETY: Only check whether the live engine queue is empty.
            // No GC or retained pointer is possible in this query.
            if !unsafe { js::HasRegularMicroTasks(cx.raw_cx_no_gc()) } {
                let left = cleanups_left.get_or_insert_with(|| a.cleanup.borrow().len());
                if *left == 0 {
                    break;
                }
                *left -= 1;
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
                // SAFETY: The registry supplied a function and global, both
                // rooted on the owner stack in that realm. A zero-length array
                // has no elements to access. The result slot is rooted too.
                if !unsafe {
                    api::JS_CallFunction(cx, global, function.handle(), &args, result.handle_mut())
                } {
                    return Err(exception(cx));
                }
                a.record(cx)?;
                a.current.replace(a.empty.borrow().clone());
                continue;
            }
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
            // SAFETY: There is a regular task and no intervening JS. The
            // rooted out-handle remains live until execution has finished.
            let job = unsafe {
                api::JS_DequeueNextMicroTask(&cx, task.handle_mut());
                js::ToMaybeWrappedJSMicroTask(&task.get())
            };
            if job.is_null() {
                return Err("unexpected host microtask".into());
            }
            rooted!(&in(&mut cx) let job=job);
            // SAFETY: job is a non-null rooted engine microtask. Root its
            // execution global before opening the realm or running any JS.
            let global = unsafe { js::GetExecutionGlobalFromJSMicroTask(job.get()) };
            rooted!(&in(&mut cx) let global=global);
            if global.get().is_null() {
                return Err("microtask realm unavailable".into());
            }
            let mut realm = AutoRealm::new_from_handle(&mut cx, global.handle());
            let (_, cx) = realm.global_and_reborrow();
            rooted!(&in(cx) let mut incumbent=ptr::null_mut::<JSObject>());
            rooted!(&in(cx) let mut metadata=ptr::null_mut::<JSObject>());
            // SAFETY: The job and both mutable output slots are rooted on
            // the owner stack throughout the metadata query.
            if !unsafe {
                api::MaybeGetHostDefinedDataFromJSMicroTask(
                    job.get(),
                    incumbent.handle_mut(),
                    metadata.handle_mut(),
                )
            } {
                return Err("microtask metadata unavailable".into());
            }
            a.current.replace(if metadata.get().is_null() {
                root(fallback_value.get())
            } else {
                root(metadata.get())
            });
            // Do not enable CanSkipAwait: optimized synchronous resumes can
            // otherwise bypass the host's scope transition.
            // SAFETY: The current realm is the job's execution global, the
            // job is rooted and no RefCell borrow crosses the JS call.
            if !unsafe { api::RunJSMicroTask(cx, job.handle()) } {
                return Err(exception(cx));
            }
            a.record(cx)?;
            a.current.replace(a.empty.borrow().clone());
        }
        Ok(())
    })();
    a.current.replace(root(saved.get()));
    a.draining.set(false);
    if let Err(e) = result {
        *state.error.borrow_mut() = Some(e);
    }
}
