//! All JSAPI access stays on one owning thread, except interrupt requests.
#[cfg(not(target_os = "wasi"))]
use super::{
    native::Host,
    stencil::{
        compile_to_stencil_bytes, load_or_compile_and_execute, StencilCache, StencilCacheStats,
    },
};
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
mod async_context;
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
mod call_sites;
#[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
mod web_codec;
#[cfg(target_os = "wasi")]
mod web_capability;
#[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
mod web_timers;
#[cfg(not(target_os = "wasi"))]
mod worker;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
pub(crate) mod worker_data;
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
use crate::debug::DebugSession;
use cavetto_scene_mutation::Scene;
use mozjs::{
    context::{JSContext, RawJSContext},
    conversions::jsstr_to_string,
    jsapi::{self as js, CallArgs, HandleValueArray, OnNewGlobalHookOption, Value},
    jsval::UndefinedValue,
    realm::AutoRealm,
    rooted,
    rust::{
        evaluate_script, wrappers2 as api, CompileOptionsWrapper, JSEngineHandle, RealmOptions,
        SIMPLE_GLOBAL_CLASS,
    },
};
#[cfg(not(target_os = "wasi"))]
use std::sync::Mutex;
#[cfg(any(not(target_os = "wasi"), feature = "node-compat-web"))]
use std::sync::{atomic::Ordering, Arc};
use std::{
    cell::{Cell, RefCell},
    ffi::{c_void, CStr, CString},
    panic::{catch_unwind, AssertUnwindSafe},
    ptr::{self, NonNull},
};
#[cfg(not(target_os = "wasi"))]
pub(super) use worker::Worker;

pub(super) fn version() -> String {
    // SAFETY: SpiderMonkey owns this static, nul-terminated string for the
    // lifetime of the process, so constructing a borrowed CStr is valid.
    unsafe { CStr::from_ptr(js::JS_GetImplementationVersion()) }
        .to_string_lossy()
        .into_owned()
}

// JSAPI source loading (including authenticated DevTools evaluation) is
// host-controlled. A script must not compile arbitrary strings, even via a
// captured, indirect or async Function constructor.
static APPLICATION_POLICY: js::JSSecurityCallbacks = js::JSSecurityCallbacks {
    contentSecurityPolicyAllows: Some(deny_string_compilation),
    codeForEvalGets: None,
    subsumes: None,
};

// SAFETY: Installed as the realm security callback; SpiderMonkey passes a live
// context (or null), valid JS handles, and a writable `allowed` decision pointer
// on the owning thread for the duration of the call.
unsafe extern "C" fn deny_string_compilation(
    cx: *mut js::JSContext,
    _: js::RuntimeCode,
    _: js::HandleString,
    _: js::CompilationType,
    _: js::Handle<mozjs::gc::StackGCVector<*mut js::JSString>>,
    _: js::HandleString,
    _: js::Handle<mozjs::gc::StackGCVector<mozjs::jsval::JSVal>>,
    _: js::HandleValue,
    allowed: *mut bool,
) -> bool {
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    if !cx.is_null() {
        // SAFETY: JSAPI passes a live context whose private slot is a `State`
        // owned by this context for the duration of the callback.
        let priv_ptr = unsafe { js::JS_GetContextPrivate(cx) };
        if !priv_ptr.is_null() {
            // SAFETY: non-null private slot was installed from `Box::into_raw`
            // and stays alive while the context exists; access is owner-thread only.
            let state = unsafe { &*priv_ptr.cast::<State>() };
            if state.allow_debugger_eval.get() {
                // SAFETY: JSAPI supplies a valid out-parameter for the decision.
                unsafe { *allowed = true };
                return true;
            }
        }
    }
    #[cfg(not(all(not(target_os = "wasi"), feature = "devtools")))]
    let _ = cx;
    // SAFETY: JSAPI supplies a valid out-parameter for the policy decision.
    unsafe { *allowed = false };
    true
}

struct Context<'a> {
    cx: JSContext,
    _state: &'a State,
    _engine: JSEngineHandle,
}

pub(super) const APP_GC_HEAP_BYTES: u32 = 128 << 20;

impl<'a> Context<'a> {
    fn new(engine: JSEngineHandle, state: &'a State) -> Result<Self, String> {
        // mozjs::Runtime::new initializes self-hosted code immediately. The
        // internal job queue must be installed *before* that step (JSContext.cpp).
        // SAFETY: Runs on the owning thread before the context is exposed to
        // callbacks; `JS_NewContext` returns an owned pointer transferred into
        // the `JSContext` RAII wrapper, `state` outlives this context, and all
        // initialization APIs are called on the live context. The async queue
        // is installed before self-hosted initialization as that API requires.
        unsafe {
            let raw = NonNull::new(js::JS_NewContext(state.gc_heap_bytes(), ptr::null_mut()))
                .ok_or("cannot create SpiderMonkey context")?;
            let mut owner = Self {
                cx: JSContext::from_ptr(raw),
                _state: state,
                _engine: engine,
            };
            let cx = &mut owner.cx;
            js::JS_SetNativeStackQuota(raw.as_ptr(), 1 << 20, 0, 0);
            let data = ptr::from_ref(state).cast_mut().cast();
            api::JS_SetContextPrivate(cx, data);
            #[cfg(any(
                all(feature = "node-compat", not(target_os = "wasi")),
                all(feature = "node-compat-web", target_os = "wasi")
            ))]
            let use_custom = if let Some(a) = &state.async_context {
                if !a.install(cx, state) {
                    return Err("async queue initialization failed".into());
                }
                true
            } else {
                false
            };
            #[cfg(not(any(
                all(feature = "node-compat", not(target_os = "wasi")),
                all(feature = "node-compat-web", target_os = "wasi")
            )))]
            let use_custom = false;
            if (!use_custom && !api::UseInternalJobQueues(cx))
                || !api::InitSelfHostedCode(cx, Default::default(), None)
            {
                return Err("SpiderMonkey initialization failed".into());
            }
            api::JS_SetSecurityCallbacks(cx, &APPLICATION_POLICY);
            api::SetPromiseRejectionTrackerCallback(cx, Some(track_rejection), data);
            #[cfg(not(target_os = "wasi"))]
            {
                if let Some(host) = &state.host {
                    let actual = api::JS_GetGCParameter(cx, js::JSGCParamKey::JSGC_MAX_BYTES);
                    if actual != host.gc_heap_bytes {
                        return Err("SpiderMonkey JS GC heap limit mismatch".into());
                    }
                }
                if !api::JS_AddInterruptCallback(cx, Some(check_interrupt)) {
                    return Err("cannot install interrupt callback".into());
                }
                *state.interrupt.target.lock().unwrap() = Some(worker::InterruptTarget(raw));
                if state.interrupt.requested.load(Ordering::Acquire) {
                    return Err("startup cancelled".into());
                }
            }
            Ok(owner)
        }
    }
}

impl Drop for Context<'_> {
    fn drop(&mut self) {
        #[cfg(not(target_os = "wasi"))]
        self._state.interrupt.target.lock().unwrap().take();
        #[cfg(any(
            all(feature = "node-compat", not(target_os = "wasi")),
            all(feature = "node-compat-web", target_os = "wasi")
        ))]
        if let Some(a) = &self._state.async_context {
            // SAFETY: `self.cx` and `self._state` are the live context/state pair
            // registered in `Context::new`, the interrupt target was removed
            // above, and no JS callbacks can run during `Drop`.
            unsafe { a.close(&mut self.cx, self._state) }
        }
        // All rooted handles and realm guards have left scope by now.
        // SAFETY: `JS_NewContext` created this context exactly once, all
        // registered interrupt/async callbacks were removed above, and its
        // owning wrapper `self.cx` owns the pointer being destroyed here.
        unsafe { js::JS_DestroyContext(self.cx.raw_cx()) };
    }
}

#[cfg_attr(target_os = "wasi", derive(Default))]
pub(super) struct State {
    #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
    storage: Option<crate::web_storage::Storage>,
    #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
    pub(super) picker_generation: Option<u64>,
    picker: crate::picker::PickerTurn,
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    child: Option<worker_data::Child>,
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    exit_code: Cell<Option<i32>>,
    #[cfg(not(target_os = "wasi"))]
    host: Option<Host>,
    #[cfg(not(target_os = "wasi"))]
    active: Cell<bool>,
    #[cfg(any(
        all(feature = "node-compat", not(target_os = "wasi")),
        all(feature = "node-compat-web", target_os = "wasi")
    ))]
    async_context: Option<async_context::AsyncContext>,
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    web_crypto: Option<RefCell<super::node_crypto::CryptoTable>>,
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    web_binary: Option<Arc<super::node_binary::BinaryMetrics>>,
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    web_codec: Option<RefCell<crate::node_codec::WebCodecs>>,
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    web_clock: Option<std::time::Instant>,
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    pub(super) web_timer_delay: Cell<Option<u32>>,
    #[cfg(not(target_os = "wasi"))]
    interrupt: Arc<worker::Interrupt>,
    #[cfg(not(target_os = "wasi"))]
    cache: Option<Arc<StencilCache>>,
    #[cfg(not(target_os = "wasi"))]
    cache_stats: Option<Arc<Mutex<StencilCacheStats>>>,
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    debug: Option<Arc<DebugSession>>,
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    allow_debugger_eval: Cell<bool>,
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    inspector_global: Cell<*mut js::JSObject>,
    scene: RefCell<Scene>,
    #[cfg(target_os = "wasi")]
    pub(super) batches: RefCell<Vec<Vec<serde_json::Value>>>,
    #[cfg(all(target_os = "wasi", feature = "devtools"))]
    pub(super) inspector_updates: RefCell<Vec<(String, serde_json::Value)>>,
    error: RefCell<Option<String>>,
    unhandled: Cell<usize>,
}

impl State {
    #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
    pub(super) fn with_web_access(
        mut self,
        storage: Option<crate::web_storage::Storage>,
        picker_generation: Option<u64>,
    ) -> Self {
        self.storage = storage;
        self.picker_generation = picker_generation;
        self
    }

    fn gc_heap_bytes(&self) -> u32 {
        #[cfg(target_os = "wasi")]
        return APP_GC_HEAP_BYTES;
        #[cfg(not(target_os = "wasi"))]
        self.host
            .as_ref()
            .map_or(64 << 20, |host| host.gc_heap_bytes)
    }

    fn isolated(&self) -> bool {
        #[cfg(target_os = "wasi")]
        {
            false
        }
        #[cfg(not(target_os = "wasi"))]
        {
            self.host.is_none()
        }
    }

    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    pub(super) fn new_web() -> Self {
        let binary = Arc::new(super::node_binary::BinaryMetrics::default());
        Self {
            async_context: Some(async_context::AsyncContext::new_web()),
            web_crypto: Some(RefCell::new(super::node_crypto::CryptoTable::new(
                binary.clone(),
            ))),
            web_binary: Some(binary),
            web_codec: Some(RefCell::default()),
            web_clock: Some(std::time::Instant::now()),
            ..Self::default()
        }
    }
}
// The private pointer borrows State for Context's lifetime. Only its owner
// thread calls these functions. Engine-internal interrupts must be allowed.
// SAFETY: Installed as the interrupt callback; SpiderMonkey invokes it on the
// owning thread with a live context whose private slot holds `State` for the
// context lifetime. The callback reports cancellation and inspector pauses
// without letting Rust unwind across the C ABI.
#[cfg(not(target_os = "wasi"))]
unsafe extern "C" fn check_interrupt(cx: *mut RawJSContext) -> bool {
    // SAFETY: JSAPI calls this on the owner thread with a live context whose
    // private slot points to the `State` kept alive by the context owner.
    let state = unsafe { &*js::JS_GetContextPrivate(cx).cast::<State>() };
    if state.interrupt.requested.load(Ordering::Acquire) {
        #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
        if state.async_context.is_none() {
            // SAFETY: `cx` is the live JSContext provided by the callback;
            // stopping the job queue is valid on the owner thread.
            unsafe { js::StopDrainingJobQueue(cx) };
        }
        #[cfg(not(all(feature = "node-compat", not(target_os = "wasi"))))]
        // SAFETY: `cx` is the live JSContext provided by the callback;
        // stopping the job queue is valid on the owner thread.
        unsafe {
            js::StopDrainingJobQueue(cx)
        };
        return false;
    }
    #[cfg(all(feature = "node-compat", target_os = "linux"))]
    {
        let reply = state.interrupt.trace.lock().ok().and_then(|mut slot| slot.take());
        if let Some(reply) = reply {
            // SAFETY: This is the live context on the owning JS thread. Only
            // formatted text, never JS pointers, goes to the waiting thread.
            let text = std::panic::catch_unwind(|| {
                let mut js_cx = unsafe { JSContext::from_ptr(NonNull::new_unchecked(cx)) };
                call_sites::trace(&mut js_cx)
            }).unwrap_or_default();
            let _ = reply.try_send(text);
        }
    }
    #[cfg(feature = "devtools")]
    if let Some(ref debug) = state.debug {
        if debug.pause_flag.swap(false, Ordering::AcqRel) && !debug.is_paused_flag() {
            let insp = state.inspector_global.get();
            if !insp.is_null() {
                // SAFETY: `cx` is a live context owned by this thread, and the
                // inspector global remains rooted in `state` while borrowed.
                let mut js_cx = unsafe { JSContext::from_ptr(NonNull::new_unchecked(cx)) };
                rooted!(&in(&mut js_cx) let insp_root = insp);
                let mut realm = AutoRealm::new_from_handle(&mut js_cx, insp_root.handle());
                let (insp_global, realm_cx) = realm.global_and_reborrow();
                rooted!(&in(realm_cx) let mut rval = UndefinedValue());
                let empty = HandleValueArray {
                    length_: 0,
                    elements_: ptr::null(),
                };
                // SAFETY: `realm_cx` and `insp_global` are rooted live JSAPI
                // handles for the duration of this call.
                let _ = unsafe {
                    api::JS_CallFunctionName(
                        realm_cx,
                        insp_global,
                        c"__cavettoDebugInterrupt".as_ptr(),
                        &empty,
                        rval.handle_mut(),
                    )
                };
            }
        }
    }
    true
}

// SAFETY: Registered through `SetPromiseRejectionTrackerCallback` with `data`
// pointing at the live `State`; SpiderMonkey calls it on the owning thread with
// valid handles and keeps `State` alive for the context lifetime.
unsafe extern "C" fn track_rejection(
    _: *mut RawJSContext,
    _: bool,
    _promise: js::HandleObject,
    status: js::PromiseRejectionHandlingState,
    data: *mut c_void,
) {
    // SAFETY: the runtime passes the `State` pointer registered as its
    // rejection callback data, which stays alive for the runtime lifetime.
    let state = unsafe { &*data.cast::<State>() };
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    if let Some(queue) = &state.async_context {
        queue.track_rejection(
            _promise.get(),
            matches!(status, js::PromiseRejectionHandlingState::Handled),
        );
        return;
    }
    let count = &state.unhandled;
    count.set(match status {
        js::PromiseRejectionHandlingState::Unhandled => count.get().saturating_add(1),
        js::PromiseRejectionHandlingState::Handled => count.get().saturating_sub(1),
    });
}

pub(crate) enum Input {
    #[cfg(not(target_os = "wasi"))]
    Admission {
        argument: String,
        delivery: Box<crate::native::Delivery>,
    },
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    WebTimerWake,
    PickerEvents(String),
    Events(String),
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    DependencyEvents(String),
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    CollectGarbage,
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    WorkerMessage(worker_data::ClonePacket),
    #[cfg(feature = "devtools")]
    Evaluate {
        source: String,
        url: CString,
    },
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    DebugSync,
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    Inspector,
    Call {
        name: &'static CStr,
        argument: String,
    },
}

pub(crate) struct Completed {
    #[cfg(not(target_os = "wasi"))]
    pub thread_cpu: Option<std::time::Duration>,
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    pub exit_code: Option<i32>,
    pub scene: Scene,
    pub value: Result<String, String>,
}

#[cfg(not(target_os = "wasi"))]
pub(super) fn compile_stencil_isolated(
    engine: JSEngineHandle,
    name: &str,
    source: &str,
) -> Result<Vec<u8>, String> {
    let state = State {
        #[cfg(feature = "node-compat")]
        exit_code: Cell::new(None),
        host: None,
        active: Cell::new(false),
        picker: Default::default(),
        #[cfg(feature = "node-compat")]
        async_context: None,
        #[cfg(feature = "node-compat")]
        child: None,
        interrupt: Arc::default(),
        cache: None,
        cache_stats: None,
        #[cfg(feature = "devtools")]
        debug: None,
        #[cfg(feature = "devtools")]
        allow_debugger_eval: Cell::new(false),
        #[cfg(feature = "devtools")]
        inspector_global: Cell::new(ptr::null_mut()),
        scene: RefCell::default(),
        error: RefCell::default(),
        unhandled: Cell::new(0),
    };
    let mut owner = Context::new(engine, &state)?;
    let cx = &mut owner.cx;
    let options = RealmOptions::default();
    // SAFETY: `cx` is a live owning-thread context, `options` lives in this
    // frame, and the returned global pointer is immediately rooted by `rooted!`.
    rooted!(&in(cx) let global = unsafe {
        api::JS_NewGlobalObject(cx, &SIMPLE_GLOBAL_CLASS, ptr::null_mut(),
                               OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
    });
    if global.get().is_null() {
        return Err("cannot create stencil compiler global".into());
    }
    let mut realm = AutoRealm::new_from_handle(cx, global.handle());
    let (_, cx) = realm.global_and_reborrow();
    compile_to_stencil_bytes(cx, name, source, exception)
}

#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
fn sync_inspector_debug(cx: &mut JSContext, state: &State, allow_probe: bool) {
    let Some(ref debug) = state.debug else {
        return;
    };
    let insp = state.inspector_global.get();
    if insp.is_null() {
        return;
    }
    let (bps, pause_now, reset) = debug.snapshot_sync_inputs();
    let bps_json = serde_json::to_string(&bps).unwrap_or_else(|_| "[]".into());
    let should_pause = allow_probe && pause_now;
    rooted!(&in(cx) let insp_root = insp);
    let mut realm = AutoRealm::new_from_handle(cx, insp_root.handle());
    let (insp_global, realm_cx) = realm.global_and_reborrow();
    rooted!(&in(realm_cx) let mut js_bps = UndefinedValue());
    if !new_js_string(realm_cx, &bps_json, js_bps.handle_mut()) {
        return;
    }
    let arg_vals = [
        js_bps.get(),
        mozjs::jsval::BooleanValue(should_pause),
        mozjs::jsval::BooleanValue(reset),
    ];
    let args = HandleValueArray {
        length_: arg_vals.len(),
        elements_: arg_vals.as_ptr(),
    };
    rooted!(&in(realm_cx) let mut rval = UndefinedValue());
    // SAFETY: `realm_cx` is entered into the rooted inspector realm and all
    // argument/result values are live rooted handles for the duration of the call.
    unsafe {
        let _ = api::JS_CallFunctionName(
            realm_cx,
            insp_global,
            c"__cavettoDebugSync".as_ptr(),
            &args,
            rval.handle_mut(),
        );
    }
}

pub(super) fn run(
    engine: JSEngineHandle,
    state: &State,
    name: String,
    source: String,
    on_started: impl FnOnce() -> Result<(), String>,
    mut next: impl FnMut(Completed) -> Result<Option<(Scene, Input)>, String>,
) -> Result<(), String> {
    #[cfg(not(target_os = "wasi"))]
    let mut startup = crate::stencil::Startup::new(state.cache_stats.as_deref(), source.len());
    let mut owner = Context::new(engine, state)?;
    let cx = &mut owner.cx;
    #[cfg_attr(not(all(feature = "node-compat", not(target_os = "wasi"))), allow(unused_mut))]
    let mut options = RealmOptions::default();
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    if state.child.is_some() || state.host.as_ref().is_some_and(|h| h.node.is_some()) {
        // mozjs exposes the RealmCreationOptions switch through its Rust
        // JSAPI bindings. Only opt-in native Node realms use shared memory.
        options.creationOptions_.sharedMemoryAndAtomics_ = true;
    }
    // SAFETY: `cx` is a live owning-thread context, `options` lives in this
    // frame, and the returned global pointer is immediately rooted by `rooted!`.
    rooted!(&in(cx) let global = unsafe {
        api::JS_NewGlobalObject(cx, &SIMPLE_GLOBAL_CLASS, ptr::null_mut(),
                               OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
    });
    if global.get().is_null() {
        return Err("cannot create application global".into());
    }
    {
        let mut realm = AutoRealm::new_from_handle(cx, global.handle());
        let (global, cx) = realm.global_and_reborrow();
        // SAFETY: `cx` is entered into the rooted application global's realm;
        // every callback pointer matches the JS native ABI and stays live for
        // the context lifetime.
        unsafe {
            if !api::InitRealmStandardClasses(cx)
                || (!state.isolated()
                    && api::JS_DefineFunction(
                        cx,
                        global,
                        c"cavettoEmit".as_ptr(),
                        Some(emit),
                        1,
                        0,
                    )
                    .is_null())
            {
                return Err(exception(cx));
            }
            #[cfg(feature = "devtools")]
            if !state.isolated()
                && api::JS_DefineFunction(
                    cx,
                    global,
                    c"__cavettoLog".as_ptr(),
                    Some(console_log),
                    2,
                    0,
                )
                .is_null()
            {
                return Err(exception(cx));
            }
            #[cfg(any(not(target_os = "wasi"), feature = "devtools"))]
            let install_callback = !state.isolated();
            #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
            let install_callback = state.storage.is_some() || state.picker_generation.is_some();
            #[cfg(not(target_os = "wasi"))]
            if state.host.as_ref().is_some_and(|host| host.confirmed_install)
                && api::JS_DefineFunction(
                    cx,
                    global,
                    c"__cavettoReadAdmissionResult".as_ptr(),
                    Some(read_admission),
                    1,
                    0,
                )
                .is_null()
            {
                return Err(exception(cx));
            }
            if install_callback
                && api::JS_DefineFunction(
                    cx,
                    global,
                    c"__cavettoCapabilityCall".as_ptr(),
                    Some(capability),
                    3,
                    0,
                )
                .is_null()
            {
                return Err(exception(cx));
            }
        }
    }

    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    // SAFETY: `cx` is live on the owning thread, `options` lives in this frame,
    // and the returned global pointer (or null) is immediately rooted.
    rooted!(&in(cx) let inspector = unsafe {
        if !state.isolated() && state.debug.is_some() {
            api::JS_NewGlobalObject(
                cx,
                &SIMPLE_GLOBAL_CLASS,
                ptr::null_mut(),
                OnNewGlobalHookOption::FireOnNewGlobalHook,
                &*options,
            )
        } else {
            ptr::null_mut()
        }
    });
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    if !inspector.get().is_null() {
        let mut insp_realm = AutoRealm::new_from_handle(cx, inspector.handle());
        let (insp_global, insp_cx) = insp_realm.global_and_reborrow();
        rooted!(&in(insp_cx) let mut target = global.get());
        // SAFETY: `insp_cx` is entered into the rooted inspector realm, `target`
        // is a rooted wrapper of the application global, and every debugger
        // function pointer matches the JS native ABI.
        unsafe {
            if !api::InitRealmStandardClasses(insp_cx)
                || !api::JS_DefineDebuggerObject(insp_cx, insp_global)
                || !api::JS_WrapObject(insp_cx, target.handle_mut())
                || !api::JS_DefineProperty3(
                    insp_cx,
                    insp_global,
                    c"application".as_ptr(),
                    target.handle(),
                    0,
                )
                || api::JS_DefineFunction(
                    insp_cx,
                    insp_global,
                    c"__cavettoDebugExchangePause".as_ptr(),
                    Some(debug_exchange_pause),
                    1,
                    0,
                )
                .is_null()
                || api::JS_DefineFunction(
                    insp_cx,
                    insp_global,
                    c"__cavettoDebugReply".as_ptr(),
                    Some(debug_reply),
                    2,
                    0,
                )
                .is_null()
                || api::JS_DefineFunction(
                    insp_cx,
                    insp_global,
                    c"__cavettoDebugEvalWithPermit".as_ptr(),
                    Some(debug_eval_with_permit),
                    2,
                    0,
                )
                .is_null()
            {
                return Err(exception(insp_cx));
            }
        }
        rooted!(&in(insp_cx) let mut insp_res = UndefinedValue());
        let opts = CompileOptionsWrapper::new(
            insp_cx,
            CString::new("cavetto-debugger-inspector.js").unwrap(),
            1,
        );
        evaluate_script(
            insp_cx,
            insp_global,
            include_str!("debugger_inspector.js"),
            insp_res.handle_mut(),
            opts,
        )
        .map_err(|_| exception(insp_cx))?;
        state.inspector_global.set(inspector.get());
    }

    let mut realm = AutoRealm::new_from_handle(cx, global.handle());
    let (global, cx) = realm.global_and_reborrow();

    rooted!(&in(cx) let mut result = UndefinedValue());
    for (boot_name, boot_src) in [
        ("cavetto-bootstrap.js", include_str!("bootstrap.js")),
        #[cfg(feature = "devtools")]
        (
            "cavetto-dev.js",
            if state.isolated() {
                ""
            } else {
                include_str!("devtools.js")
            },
        ),
    ] {
        if boot_src.is_empty() {
            continue;
        }
        let cname = CString::new(boot_name).map_err(|e| e.to_string())?;
        let opts = CompileOptionsWrapper::new(cx, cname, 1);
        evaluate_script(cx, global, boot_src, result.handle_mut(), opts)
            .map_err(|_| exception(cx))?;
    }

    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    if let Some(node) = state.host.as_ref().and_then(|h| h.node.as_ref()) {
        for (name, f, n) in [
            (
                c"__cavettoNodeControl",
                node_op as unsafe extern "C" fn(*mut RawJSContext, u32, *mut Value) -> bool,
                1,
            ),
            (c"__cavettoNodeExit", node_exit, 1),
            (c"__cavettoNodeSyntax", node_syntax, 1),
            (c"__cavettoNodeWrite", node_write, 3),
            (c"__cavettoNodeRead", node_read, 3),
            (c"__cavettoNodeTask", node_task, 2),
            (c"__cavettoNodeCrypto", node_crypto, 5),
            (c"__cavettoMarkPromise", mark_promise, 1),
            (c"__cavettoBuiltinClass", node_builtin_class, 1),
            (c"__cavettoCallSites", call_sites::capture, 1),
            (c"structuredClone", structured_clone, 1),
            (c"__cavettoAsyncSwap", async_context::swap, 1),
        ] {
            // SAFETY: `cx` and the rooted `global` are live in the application
            // realm, and each function pointer in the table matches `JSNative`.
            if unsafe { api::JS_DefineFunction(cx, global, name.as_ptr(), Some(f), n, 0) }.is_null()
            {
                return Err(exception(cx));
            }
        }
        node.borrow_mut().prepare_entry_map(&name, &source);
        let boot = node.borrow().config.bootstrap.clone();
        #[cfg(target_os = "linux")]
        let cache = node.borrow().entry_bootstrap_cache(state.cache.as_deref());
        #[cfg(not(target_os = "linux"))]
        let cache: Option<Arc<StencilCache>> = None;
        let script = crate::stencil::NODE_BOOTSTRAP;
        if let Some(cache) = cache {
            // Remain under the initialization deadline. Application counters
            // and the first JS turn start independently after host bootstrap.
            let mut stats = StencilCacheStats::default();
            load_or_compile_and_execute(
                cx,
                global,
                script,
                &boot,
                result.handle_mut(),
                Some(&cache),
                &mut stats,
                exception,
                || Ok(()),
            )?;
            #[cfg(target_os = "linux")]
            node.borrow().io.metrics.entry_bootstrap.get_or_init(|| stats);
        } else {
            let filename = CString::new(script).expect("static bootstrap filename has no NUL");
            let opts = CompileOptionsWrapper::new(cx, filename, 1);
            evaluate_script(cx, global, &boot, result.handle_mut(), opts)
                .map_err(|_| exception(cx))?;
        }
        node.borrow_mut().finish_bootstrap();
    }
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    if let Some(child) = &state.child {
        // SAFETY: Only the child JS owner may block. The parent stays live
        // and the normal per-turn watchdog interrupts outstanding waits.
        unsafe { api::JS_SetFutexCanWait(cx) };
        for (name, f, n) in [
            (c"__cavettoThreadControl", worker_data::control as unsafe extern "C" fn(*mut RawJSContext, u32, *mut Value) -> bool, 2),
            (c"__cavettoThreadClock", worker_data::clock, 0),
            (c"__cavettoNodeTask", node_task, 2),
            (c"__cavettoNodeCrypto", node_crypto, 5),
            (c"__cavettoNodeExit", node_exit, 1),
            (c"__cavettoMarkPromise", mark_promise, 1),
            (c"__cavettoBuiltinClass", node_builtin_class, 1),
            (c"__cavettoCallSites", call_sites::capture, 1),
            (c"structuredClone", structured_clone, 1),
        ] {
            // Internal loader workers retain their synchronous protocol.
            if name == c"__cavettoThreadClock" && child.timer_origin.is_none() {
                continue;
            }
            // SAFETY: Global and context are live on this worker's owner thread.
            if unsafe { api::JS_DefineFunction(cx, global, name.as_ptr(), Some(f), n, 0) }.is_null() {
                return Err(exception(cx));
            }
        }
    }
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    rooted!(&in(cx) let mut worker_clock = UndefinedValue());
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    if state.child.as_ref().is_some_and(|child| child.timer_origin.is_some()) {
        // SAFETY: Capture the private clock before bootstrap removes its global binding.
        if !unsafe {
            api::JS_GetProperty(
                cx,
                global,
                c"__cavettoThreadClock".as_ptr(),
                worker_clock.handle_mut(),
            )
        } {
            return Err(exception(cx));
        }
    }
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    rooted!(&in(cx) let mut web_driver = UndefinedValue());
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    if state.web_clock.is_some() {
        for (name, f, n) in [
            (
                c"__cavettoNodeCrypto",
                node_crypto as unsafe extern "C" fn(*mut RawJSContext, u32, *mut Value) -> bool,
                5,
            ),
            (c"__cavettoWebCodec", web_codec::call, 2),
            (c"__cavettoTimerClock", web_timers::clock, 0),
            (c"__cavettoAsyncSwap", async_context::swap, 1),
            (c"__cavettoMarkPromise", mark_promise, 1),
            (c"__cavettoBuiltinClass", node_builtin_class, 1),
            (c"__cavettoCallSites", call_sites::capture, 1),
            (c"structuredClone", structured_clone, 1),
        ] {
            // SAFETY: `cx` and the rooted `global` are live in the application
            // realm, and each function pointer in the table matches `JSNative`.
            if unsafe { api::JS_DefineFunction(cx, global, name.as_ptr(), Some(f), n, 0) }.is_null()
            {
                return Err(exception(cx));
            }
        }

        let name = CString::new("node-web-bootstrap.js").map_err(|e| e.to_string())?;
        let mut opts = CompileOptionsWrapper::new(cx, name, 1);
        opts.set_no_script_rval(false);
        evaluate_script(
            cx,
            global,
            include_str!("../../../tools/node-compat/dist/bootstrap-web.js"),
            web_driver.handle_mut(),
            opts,
        )
        .map_err(|_| exception(cx))?;
    }
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    sync_inspector_debug(cx, state, true);

    // The native application path can prepare an inert Stencil under the
    // startup deadline. Arm its first turn immediately before executing JS.
    // Isolated/WASI evaluation combines compilation and execution, so retain
    // the boundary before evaluating the source on those paths.
    #[cfg(not(target_os = "wasi"))]
    startup.bootstrap_complete();

    #[cfg(all(not(target_os = "wasi"), feature = "node-compat"))]
    let bundled_worker = state.child.is_some();
    #[cfg(all(not(target_os = "wasi"), not(feature = "node-compat")))]
    let bundled_worker = false;

    #[cfg(not(target_os = "wasi"))]
    if bundled_worker {
        // This immutable entry belongs to the parent bundle. Keep parsing under
        // the startup cap without persisting it in the application's cache.
        let stencil = crate::stencil::compile_stencil(cx, &name, &source, exception)?;
        crate::stencil::execute_stencil(
            cx, global, &name, stencil, result.handle_mut(), exception, on_started,
        )?;
    } else if !state.isolated() {
        // Prefer the generation's activated Node compile cache namespace when
        // present; clone the Arc so no host borrow is held across JS execution.
        #[cfg(feature = "node-compat")]
        let active_cache = state
            .host
            .as_ref()
            .and_then(|h| h.node.as_ref())
            .and_then(|n| n.borrow().active_cache.clone());
        #[cfg(not(feature = "node-compat"))]
        let active_cache: Option<Arc<StencilCache>> = None;
        let cache = active_cache.as_deref().or(state.cache.as_deref());
        load_or_compile_and_execute(
            cx,
            global,
            &name,
            &source,
            result.handle_mut(),
            cache,
            &mut startup.sample,
            exception,
            on_started,
        )?;
    } else {
        on_started()?;
        let cname = CString::new(name.as_str()).map_err(|e| e.to_string())?;
        let opts = CompileOptionsWrapper::new(cx, cname, 1);
        evaluate_script(cx, global, &source, result.handle_mut(), opts)
            .map_err(|_| exception(cx))?;
    }
    #[cfg(target_os = "wasi")]
    {
        on_started()?;
        let cname = CString::new(name.as_str()).map_err(|e| e.to_string())?;
        let opts = CompileOptionsWrapper::new(cx, cname, 1);
        evaluate_script(cx, global, &source, result.handle_mut(), opts)
            .map_err(|_| exception(cx))?;
    }
    drop(source);
    let mut value = if state.isolated() {
        value_string(cx, result.handle())
    } else {
        Ok(String::new())
    };
    #[cfg(any(
        all(feature = "node-compat", not(target_os = "wasi")),
        all(feature = "node-compat-web", target_os = "wasi")
    ))]
    let mut last_key_gc = 0usize;
    let checkpoint = |cx: &mut JSContext| {
        drain_jobs(
            cx,
            global,
            state,
            #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
            worker_clock.handle(),
            #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
            web_driver.handle(),
        )
    };
    loop {
        // Drain real engine jobs, then let Solid publish any pending work.
        // SAFETY: Every call uses the live `cx` and rooted `global` on the
        // owning thread. GC/job draining happen only at this host checkpoint
        // outside native callbacks, and all handles used here are live roots.
        unsafe {
            checkpoint(cx)?;
            if let Some(error) = state.error.take() {
                return Err(error);
            }
            // Native keys have far less JS heap pressure than their original
            // ArrayBuffer representation. Collect only at the host checkpoint,
            // never re-enter JS while a native crypto callback borrows memory.
            #[cfg(any(
                all(feature = "node-compat", not(target_os = "wasi")),
                all(feature = "node-compat-web", target_os = "wasi")
            ))]
            {
                #[cfg(not(target_os = "wasi"))]
                let binary = state
                    .host
                    .as_ref()
                    .and_then(|h| h.node.as_ref())
                    .map(|n| n.borrow().io.metrics.binary.clone());
                #[cfg(target_os = "wasi")]
                let binary = state.web_binary.clone();
                if let Some(metrics) = binary {
                    let live = metrics.active_crypto_keys.load(Ordering::Relaxed);
                    if live < 2048 {
                        last_key_gc = 0;
                    } else if live >= last_key_gc.saturating_add(512) {
                        metrics.crypto_pressure_gc.fetch_add(1, Ordering::Relaxed);
                        api::JS_GC(cx, js::GCReason::API);
                        checkpoint(cx)?;
                        last_key_gc = metrics.active_crypto_keys.load(Ordering::Relaxed);
                        if let Some(error) = state.error.take() {
                            return Err(error);
                        }
                    }
                }
            }
            let empty = HandleValueArray {
                length_: 0,
                elements_: ptr::null(),
            };
            if !api::JS_CallFunctionName(
                cx,
                global,
                c"__cavettoCheckpoint".as_ptr(),
                &empty,
                result.handle_mut(),
            ) {
                return Err(exception(cx));
            }
            checkpoint(cx)?;
        }
        #[cfg(all(target_os = "wasi", feature = "devtools"))]
        if !state.isolated() {
            rooted!(&in(cx) let mut updates_val = UndefinedValue());
            let empty = HandleValueArray {
                length_: 0,
                elements_: ptr::null(),
            };
            // SAFETY: `cx` and rooted `global` are live on the owning thread and
            // all value handles stay valid for the duration of the call.
            if unsafe {
                !api::JS_CallFunctionName(
                    cx,
                    global,
                    c"__cavettoTakeInspectorUpdates".as_ptr(),
                    &empty,
                    updates_val.handle_mut(),
                )
            } {
                return Err(exception(cx));
            }
            let raw = value_string(cx, updates_val.handle())?;
            let parsed: Vec<(String, serde_json::Value)> =
                serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            if !parsed.is_empty() {
                state.inspector_updates.borrow_mut().extend(parsed);
            }
        }
        #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
        if let Some(ref debug) = state.debug {
            debug.finish_turn();
        }
        if let Some(error) = state.error.take() {
            return Err(error);
        }
        if state.unhandled.get() != 0 {
            return Err("unhandled Promise rejection".into());
        }
        #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
        if state.web_clock.is_some() {
            let delay = web_timers::delay(cx, global, web_driver.handle())?;
            state.web_timer_delay.set(delay);
        }
        #[cfg(not(target_os = "wasi"))]
        startup.finish();
        // This realm is idle while the owner is waiting for the next turn.
        // Do not count synchronous I/O or work performed by the JS job queue.
        #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
        let idle = state
            .host
            .as_ref()
            .and_then(|host| host.node.as_ref())
            .map(|node| (node, std::time::Instant::now()));
        let Some((scene, input)) = next(Completed {
            #[cfg(not(target_os = "wasi"))]
            thread_cpu: worker::thread_cpu(),
            #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
            exit_code: None,
            scene: state.scene.take(),
            value,
        })?
        else {
            break;
        };
        // Reading the initial inspector batch can execute getters and jobs.
        // It must never activate a staged VM or deactivate an already live one.
        #[cfg(not(target_os = "wasi"))]
        match &input {
            #[cfg(feature = "devtools")]
            Input::Inspector => {}
            _ => state.active.set(true),
        }
        #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
        if let Some((node, begin)) = idle {
            node.borrow_mut().record_wait(begin);
        }
        #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
        if let Some(storage) = &state.storage {
            storage.activate();
        }
        state.scene.replace(scene);
        #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
        sync_inspector_debug(cx, state, true);
        value = match input {
            #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
            Input::CollectGarbage => {
                // SAFETY: Requested only between turns on the live owning-thread
                // context, never while a native callback holds a JS slice.
                unsafe { api::JS_GC(cx, js::GCReason::API) };
                Ok(String::new())
            }
            #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
            Input::WebTimerWake => {
                web_timers::wake(cx, global, state, web_driver.handle())?;
                Ok(String::new())
            }
            Input::PickerEvents(payload) => {
                // A failed listener can leave partially updated state and an
                // outstanding Promise. Retire this VM exactly as for Events.
                let reply = state.picker.dispatch(|| {
                    call(
                        cx,
                        global,
                        c"__cavettoDispatchEvent",
                        &payload,
                        result.handle_mut(),
                    )
                })?;
                Ok(reply)
            }
            Input::Events(payload) => {
                call(
                    cx,
                    global,
                    c"__cavettoDispatchEvent",
                    &payload,
                    result.handle_mut(),
                )?;
                #[cfg(not(target_os = "wasi"))]
                let consumed = result.get().is_boolean() && result.get().to_boolean();
                #[cfg(not(target_os = "wasi"))]
                let reply = consumed.to_string();
                #[cfg(target_os = "wasi")]
                let reply = String::new();
                Ok(reply)
            }
            #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
            Input::DependencyEvents(payload) => {
                // No Promise jobs or other input are run between these calls.
                // Late requests stay in the ordinary, unscoped publish path.
                call(cx, global, c"__cavettoTakeDependencyCalls", "null", result.handle_mut())?;
                let before = value_string(cx, result.handle())?;
                call(cx, global, c"__cavettoDispatchEvent", &payload, result.handle_mut())?;
                let consumed = result.get().is_boolean() && result.get().to_boolean();
                call(cx, global, c"__cavettoTakeDependencyCalls", "null", result.handle_mut())?;
                let synchronous = value_string(cx, result.handle())?;
                serde_json::to_string(&([before, synchronous], consumed))
                    .map_err(|error| error.to_string())
            }
            #[cfg(feature = "devtools")]
            Input::Evaluate { source, url } => {
                let opts = CompileOptionsWrapper::new(cx, url, 1);
                evaluate_script(cx, global, &source, result.handle_mut(), opts)
                    .map_err(|_| exception(cx))
                    .and_then(|_| value_string(cx, result.handle()))
            }
            #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
            Input::DebugSync => Ok(String::new()),
            #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
            Input::Inspector => call(
                cx,
                global,
                c"__cavettoTakeInspectorUpdates",
                "null",
                result.handle_mut(),
            )
            .and_then(|_| value_string(cx, result.handle())),
            #[cfg(not(target_os = "wasi"))]
            Input::Admission { argument, delivery } => {
                let host = state.host.as_ref().ok_or("missing task recipient")?;
                let name = c"__cavettoAdmissionAvailable";
                let mut present = false;
                // SAFETY: The realm owns the rooted global and context. The
                // name and boolean output remain live throughout this query.
                if !unsafe { api::JS_HasOwnProperty(cx, global, name.as_ptr(), &mut present) } {
                    Err(exception(cx))
                } else if !present {
                    Ok("false".into())
                } else {
                    host.delivery.set(Some(delivery));
                    let reply = call(cx, global, name, &argument, result.handle_mut());
                    // Close before Promise jobs or any later message. Do not
                    // run application conversion code to get an acknowledgement.
                    host.delivery.set(None);
                    reply.map(|_| {
                        (result.get().is_boolean() && result.get().to_boolean()).to_string()
                    })
                }
            }
            #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
            Input::WorkerMessage(packet) => {
                if state.child.is_none() {
                    Err("Worker message outside a child realm".into())
                } else {
                    call_with(cx, global, result.handle_mut(), |cx, mut slot| {
                        let port = packet.port.is_some();
                        match packet.read(cx, slot.reborrow()) {
                            Ok(()) if port => Ok(c"__cavettoThreadReceivePort"),
                            Ok(()) => Ok(c"__cavettoThreadReceive"),
                            Err(error) if error == ENGINE_OOM => Err(error),
                            Err(_) => {
                                // Never expose a partially decoded graph. Listener
                                // exceptions still propagate out of the call below.
                                slot.set(UndefinedValue());
                                Ok(c"__cavettoThreadMessageError")
                            }
                        }
                    })
                    .map(|_| String::new())
                }
            }
            Input::Call { name, argument } => {
                call(cx, global, name, &argument, result.handle_mut()).and_then(|_| {
                    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
                    if name == c"__cavettoThreadTimer" {
                        // A timer has no return protocol. Never invoke guest
                        // conversion hooks on the callback's return value.
                        return Ok(String::new());
                    }
                    // Resume a suspended Node timer batch only after the previous
                    // callback returned and released all native borrows.
                    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
                    while name == c"__cavettoNodePump"
                        && result.get().is_boolean()
                        && result.get().to_boolean()
                    {
                        checkpoint(cx)?;
                        call(cx, global, name, &argument, result.handle_mut())?;
                    }
                    value_string(cx, result.handle())
                })
            }
        };
    }
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    state.inspector_global.set(ptr::null_mut());
    Ok(())
}

// Node drains nextTick before the Promise queue and repeats when a Promise
// callback queued more ticks. Other realms keep the engine's normal checkpoint.
fn drain_jobs(
    cx: &mut JSContext,
    _global: mozjs::rust::HandleObject,
    _state: &State,
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    worker_clock: mozjs::rust::HandleValue,
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    web_driver: mozjs::rust::HandleValue,
) -> Result<(), String> {
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    if _state.web_clock.is_some() {
        // Only the Node Web bootstrap returns a private timer and tick driver.
        web_timers::ticks(cx, _global, web_driver)?;
        loop {
            // SAFETY: This checkpoint owns the live context and has no native borrows.
            unsafe { api::RunJobs(cx) };
            if let Some(error) = _state.error.take() {
                return Err(error);
            }
            if !web_timers::ticks(cx, _global, web_driver)? {
                return Ok(());
            }
        }
    }
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    if _state.exit_code.get().is_some() {
        return Err("application exited".into());
    }
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    rooted!(&in(cx) let mut clock = ptr::null_mut::<js::JSObject>());
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    let tick_entry = if worker_clock.get().is_object() {
        clock.set(worker_clock.get().to_object());
        let mut installed = false;
        // SAFETY: The child bootstrap owns this rooted clock. Before startup
        // and for older bundles it has no private drain method.
        if !unsafe {
            api::JS_HasOwnProperty(cx, clock.handle(), c"drain".as_ptr(), &mut installed)
        } {
            return Err(exception(cx));
        }
        installed.then_some((clock.handle(), c"drain"))
    } else {
        _state.host.as_ref().is_some_and(|h| h.node.is_some())
            .then_some((_global, c"__cavettoNodeTicks"))
    };
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    if let Some((target, name)) = tick_entry {
        rooted!(&in(cx) let mut ticks = UndefinedValue());
        let empty = HandleValueArray {
            length_: 0,
            elements_: ptr::null(),
        };
        let mut first = true;
        loop {
            // SAFETY: We are in the live application realm on the owning thread.
            // The callback is installed by trusted bootstrap and the result rooted.
            if !unsafe {
                api::JS_CallFunctionName(
                    cx,
                    target,
                    name.as_ptr(),
                    &empty,
                    ticks.handle_mut(),
                )
            } {
                return Err(exception(cx));
            }
            if _state.exit_code.get().is_some() {
                return Err("application exited".into());
            }
            if !first && !(ticks.get().is_boolean() && ticks.get().to_boolean()) {
                let Some(queue) = &_state.async_context else {
                    return Ok(());
                };
                if !queue.notify_rejections(cx, _global)? {
                    return Ok(());
                }
                first = true;
                continue;
            }
            first = false;
            // SAFETY: This checkpoint owns the live context and has no native borrows.
            unsafe { api::RunJobs(cx) };
            if let Some(error) = _state.error.take() {
                return Err(error);
            }
        }
    }
    // SAFETY: Called only from the owning thread with a live context.
    unsafe { api::RunJobs(cx) };
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    if _state.exit_code.get().is_some() {
        return Err("worker exited".into());
    }
    Ok(())
}

fn call(
    cx: &mut JSContext,
    global: mozjs::rust::HandleObject,
    name: &CStr,
    payload: &str,
    result: mozjs::rust::MutableHandleValue,
) -> Result<(), String> {
    call_with(cx, global, result, |cx, event| {
        if parse_json(cx, payload, event) {
            Ok(name)
        } else {
            Err(exception(cx))
        }
    })
}

fn call_with<'a>(
    cx: &mut JSContext,
    global: mozjs::rust::HandleObject,
    result: mozjs::rust::MutableHandleValue,
    prepare: impl FnOnce(&mut JSContext, mozjs::rust::MutableHandleValue) -> Result<&'a CStr, String>,
) -> Result<(), String> {
    rooted!(&in(cx) let mut event = UndefinedValue());
    // Only the host chooses the entry point. Pass data via JSAPI, never
    // interpolate event or provider data into source.
    let name = prepare(cx, event.handle_mut())?;
    let args = HandleValueArray {
        length_: 1,
        elements_: event.as_ptr(),
    };
    // SAFETY: `cx` and rooted `global` are live in the same realm, `args`
    // contains a root held in `event`, and `result` is a valid out-handle.
    if !unsafe { api::JS_CallFunctionName(cx, global, name.as_ptr(), &args, result) } {
        return Err(exception(cx));
    }
    Ok(())
}

fn value_string(cx: &mut JSContext, value: mozjs::rust::HandleValue) -> Result<String, String> {
    // SAFETY: `cx` is live and `value` is a valid handle; ToString may run JS
    // and returns a raw JSString pointer owned by the JS heap or null.
    let string = unsafe { mozjs::rust::ToString(cx, value) };
    let s = NonNull::new(string).ok_or_else(|| exception(cx))?;
    // SAFETY: `s` is non-null and still rooted by the live handle above;
    // `jsstr_to_string` only copies the string contents.
    Ok(unsafe { jsstr_to_string(cx, s) })
}

fn parse_json(cx: &mut JSContext, text: &str, out: mozjs::rust::MutableHandleValue) -> bool {
    let chars: Vec<u16> = text.encode_utf16().collect();
    let Ok(len) = u32::try_from(chars.len()) else {
        return false;
    };
    // SAFETY: `cx` is live, `chars` remains allocated for the call with length
    // `len`, and `out` is a valid handle in that context.
    unsafe { api::JS_ParseJSON(cx, chars.as_ptr(), len, out) }
}

#[cfg(not(target_os = "wasi"))]
const ENGINE_OOM: &str = "SpiderMonkey out of memory";

fn exception(cx: &mut JSContext) -> String {
    rooted!(&in(cx) let mut value = UndefinedValue());
    // SAFETY: `cx` is a live owning-thread context and its pending-exception
    // state is queried/cleared only here while `value` is a valid rooted handle.
    unsafe {
        // Avoid allocating a JS string while reporting an engine OOM.
        #[cfg(not(target_os = "wasi"))]
        if api::JS_IsThrowingOutOfMemory(cx) {
            api::JS_ClearPendingException(cx);
            return ENGINE_OOM.into();
        }
        if api::JS_IsExceptionPending(cx) && api::JS_GetPendingException(cx, value.handle_mut()) {
            api::JS_ClearPendingException(cx);
            if let Some(s) = NonNull::new(mozjs::rust::ToString(cx, value.handle())) {
                return jsstr_to_string(cx, s);
            }
        }
    }
    "SpiderMonkey execution failed".into()
}

// SAFETY: Registered as a JS native function; SpiderMonkey supplies a live
// context/argument vector on the owning thread, and `callback` catches panics
// and converts host errors before returning across the C ABI.
#[cfg(feature = "devtools")]
unsafe extern "C" fn console_log(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |_: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let level = string_arg(cx, args, 0)?;
        let message = string_arg(cx, args, 1)?;
        eprintln!("Cavetto JS {level:?}: {message:?}");
        args.rval().set(UndefinedValue());
        Ok(())
    };
    // SAFETY: JSAPI calls this native function with a live context, argv
    // pointer, and argument count valid for the duration of the call.
    unsafe { callback(cx, argc, vp, handler) }
}

// SAFETY: Registered as `cavettoEmit` in the application realm; SpiderMonkey
// supplies a live context/argument vector and `callback` seals panics/errors
// across the FFI boundary.
unsafe extern "C" fn emit(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let text = string_arg(cx, args, 0)?;
        let batch: Vec<serde_json::Value> =
            serde_json::from_str(&text).map_err(|e| e.to_string())?;
        state.scene.borrow_mut().apply_batch(&batch)?;
        #[cfg(target_os = "wasi")]
        if !batch.is_empty() {
            state.batches.borrow_mut().push(batch);
        }
        args.rval().set(UndefinedValue());
        Ok(())
    };
    // SAFETY: JSAPI calls this native function with a live context, argv
    // pointer, and argument count valid for the duration of the call.
    unsafe { callback(cx, argc, vp, handler) }
}

#[cfg(not(target_os = "wasi"))]
// SAFETY: A signed VM registers this native entry with the JSAPI callback ABI.
// The shared trampoline checks the live context and contains panics.
unsafe extern "C" fn read_admission(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let host = state.host.as_ref().ok_or("missing application host")?;
        #[cfg(feature = "devtools")]
        let paused = state
            .debug
            .as_ref()
            .is_some_and(|debug| debug.is_paused_flag());
        #[cfg(not(feature = "devtools"))]
        let paused = false;
        let payload = if argc == 1 && state.active.get() && !paused {
            string_arg(cx, args, 0).ok()
        } else {
            None
        };
        let reply = host.read_delivery(payload.as_deref());
        // SAFETY: the native call owns this live return slot.
        let out = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
        if !new_js_string(cx, &reply, out) {
            return Err("cannot encode task result".into());
        }
        Ok(())
    };
    // SAFETY: JSAPI supplies the context and argument vector for this invocation.
    unsafe { callback(cx, argc, vp, handler) }
}

// SAFETY: Registered as `__cavettoCapabilityCall`; SpiderMonkey supplies a live
// context/argument vector and `callback` catches panics and reports host errors
// without crossing the C ABI.
unsafe extern "C" fn capability(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |_state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
        if argc < 2 {
            return Err("missing capability arguments".into());
        }
        let id = string_arg(cx, args, 0)?;
        let action = string_arg(cx, args, 1)?;
        let payload = if matches!(
            id.as_str(),
            "storage.app" | "file.picker" | "notifications" | "clipboard"
        ) && argc >= 3
        {
            string_arg(cx, args, 2).ok()
        } else {
            None
        };
        let linux_only = matches!(id.as_str(), "notifications" | "clipboard");
        let response = if linux_only && !cfg!(target_os = "linux") {
            serde_json::json!({"status":"unsupported"})
        } else if id == "file.picker" {
            #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
            let paused = _state
                .debug
                .as_ref()
                .is_some_and(|debug| debug.is_paused_flag());
            #[cfg(any(target_os = "wasi", not(feature = "devtools")))]
            let paused = false;
            #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
            let supported = _state.picker_generation.is_some();
            #[cfg(any(not(target_os = "wasi"), feature = "devtools"))]
            let supported = true;
            if !supported {
                serde_json::json!({"status":"unsupported"})
            } else if argc == 3 && !paused {
                _state.picker.request(&action, payload.as_deref())
            } else {
                serde_json::json!({"status":"denied"})
            }
        } else {
            #[cfg(not(target_os = "wasi"))]
            let result = _state
                .host
                .as_ref()
                .ok_or("missing application host")?
                .invoke(&id, &action, payload, _state.active.get());
            #[cfg(target_os = "wasi")]
            let result = web_capability::invoke(
                &id,
                &action,
                payload.as_deref(),
                #[cfg(not(feature = "devtools"))]
                _state.storage.as_ref(),
            );
            #[cfg(not(target_os = "wasi"))]
            { super::native::capability_response(&id, result) }
            #[cfg(target_os = "wasi")]
            { result.unwrap_or_else(|error| serde_json::json!({"status":"denied", "error":error})) }
        };
        // SAFETY: `args.rval()` is a live output slot for this native call.
        let out = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
        if !parse_json(cx, &response.to_string(), out) {
            return Err("cannot encode capability response".into());
        }
        Ok(())
    };
    // SAFETY: JSAPI calls this native function with a live context, argv
    // pointer, and argument count valid for the duration of the call.
    unsafe { callback(cx, argc, vp, handler) }
}

/// The REPL only receives a boolean. No script is instantiated, cached,
/// executed or exposed to JS, including on a failed parse.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
unsafe extern "C" fn node_syntax(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    fn handle(_: &State, cx: &mut JSContext, args: &CallArgs) -> Result<(), String> {
        let source = string_arg(cx, args, 0)?;
        let valid = crate::stencil::compile_stencil(cx, "repl", &source, |cx| {
            // SAFETY: This is the current realm's live context. Clear the
            // parse error without invoking user-defined Error.toString.
            unsafe { api::JS_ClearPendingException(cx) };
            String::new()
        })
        .is_ok();
        args.rval().set(mozjs::jsval::BooleanValue(valid));
        Ok(())
    }
    // SAFETY: The native call frame is live and callback catches panics.
    unsafe { callback(cx, argc, vp, handle) }
}

// SAFETY: Registered only in native Node application and child realms. JSAPI
// supplies the live context and argument vector on its owning thread.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
unsafe extern "C" fn node_exit(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    // Returning false without a pending exception terminates the current
    // execution, including try/catch. The owner observes the typed exit code
    // after the context unwinds. Never request a process-wide shutdown.
    // SAFETY: JSAPI holds State and the argument slots live for this call.
    let (state, args) = unsafe {
        (&*js::JS_GetContextPrivate(cx).cast::<State>(), CallArgs::from_vp(vp, argc))
    };
    if argc == 1 {
        let code = args.get(0).get();
        if code.is_int32() {
            state.exit_code.set(Some(code.to_int32()));
            if state.child.is_some() && state.async_context.is_none() {
                // SAFETY: This worker owns the live context and uses the
                // internal queue. Exiting from a Promise must also stop jobs
                // already queued after it in the current checkpoint.
                unsafe { js::StopDrainingJobQueue(cx) };
            }
        }
    }
    false
}

fn string_arg(cx: &JSContext, args: &CallArgs, index: u32) -> Result<String, String> {
    let value = args.get(index).get();
    if !value.is_string() {
        return Err("expected a string".into());
    }
    // SAFETY: `value.is_string()` was checked above, so `to_string()` returns a
    // non-null JSString rooted by the argument vector, and `cx` is live on the
    // owning thread. No GC or user coercion can run during this copy.
    Ok(unsafe { jsstr_to_string(cx, NonNull::new(value.to_string()).unwrap()) })
}

// SAFETY: Called only from registered JS native entry points with a valid live
// context, `argc`, and `vp`; the context private slot holds `State` for the
// context lifetime, and `catch_unwind` prevents Rust unwinding across the ABI.
unsafe fn callback(
    cx: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
    f: impl FnOnce(&State, &mut JSContext, &CallArgs) -> Result<(), String>,
) -> bool {
    // JSAPI grants exclusive use of the context during a native callback.
    // SAFETY: JSAPI calls this on the owner thread with a live context whose
    // private slot points to the live `State`.
    let state = unsafe { &*js::JS_GetContextPrivate(cx).cast::<State>() };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the context pointer is non-null and uniquely owned for the
        // callback; no Rust unwind or borrowed JS value crosses the ABI.
        let mut context = unsafe { JSContext::from_ptr(NonNull::new_unchecked(cx)) };
        // SAFETY: JSAPI supplies `vp` and `argc` for the live native call.
        let args = unsafe { CallArgs::from_vp(vp, argc) };
        f(state, &mut context, &args)
    }));
    let error = match outcome {
        Ok(Ok(())) => return true,
        Ok(Err(e)) => e,
        Err(_) => "Rust host callback panicked".into(),
    };
    state.error.replace(Some(error));
    // SAFETY: `cx` is the live context supplied to this native callback.
    unsafe { js::JS_ReportErrorASCII(cx, c"Cavetto host callback failed".as_ptr()) };
    false
}

#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
fn node_id(args: &CallArgs, index: u32) -> Option<u64> {
    let v = args.get(index).get();
    if v.is_number() {
        let n = v.to_number();
        if n.is_finite() && n >= 0. && n <= 9007199254740991. && n.fract() == 0. {
            return Some(n as u64);
        }
    }
    None
}

#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
fn node_memory_usage(cx: &JSContext, rss: serde_json::Value) -> serde_json::Value {
    use js::JSGCParamKey as Key;

    // SAFETY: node_op holds the live context on its owner thread. These
    // read-only parameter queries neither run JS nor request a collection.
    let get = |key| u64::from(unsafe { api::JS_GetGCParameter(cx, key) });
    // Match SpiderMonkey's gcHeapChunkTotal. JSGC_BYTES counts allocated
    // tenured arenas, including free cells in those arenas. Neither measure
    // includes the nursery, for which only capacity is exposed here.
    let total = get(Key::JSGC_TOTAL_CHUNKS) * get(Key::JSGC_CHUNK_BYTES);
    serde_json::json!({"rss": rss, "heapTotal": total, "heapUsed": get(Key::JSGC_BYTES)})
}

// SAFETY: Registered as a JS native function in the application realm;
// SpiderMonkey passes a live context/argument vector and `callback` catches
// panics while converting errors to JS exceptions.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
unsafe extern "C" fn node_op(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let input = string_arg(cx, args, 0)?;
        node_request(state, cx, args, &input)
    };
    // SAFETY: JSAPI calls this native function with a live context/argv pair.
    unsafe { callback(cx, argc, vp, handler) }
}

// Both providers use the same clone admission and detach path. Only the
// application realm can reach non-worker controls.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
fn node_request(
    state: &State,
    cx: &mut JSContext,
    args: &CallArgs,
    input: &str,
) -> Result<(), String> {
    if input.len() > 4 * 1024 * 1024 {
        return Err("control budget".into());
    }
    let req: serde_json::Value = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let packet = if req[0] == "worker_start" && !args.get(1).get().is_undefined() {
        worker_data::ClonePacket::capture(cx, args).map(Some)
    } else if req[0] == "worker_post_clone" {
        // An explicitly undefined value is a valid structured message.
        worker_data::ClonePacket::message(cx, args, worker_data::MESSAGE_LIMIT).map(
            |(mut packet, _)| {
                packet.port = if req[1][1] == true {
                    Some(i64::MIN)
                } else {
                    req[1][1].as_i64().filter(|&id| id != 0)
                };
                Some(packet)
            },
        )
    } else {
        Ok(None)
    };
    let packet = match packet {
        Ok(packet) => packet,
        Err(error) if error.starts_with("ENOBUFS:") => {
            // Refusing a large packet is recoverable. No queue or
            // transfer has been touched at this point.
            args.rval().set(mozjs::jsval::Int32Value(-2));
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    let starting = req[0] == "worker_start";
    let transfers = if packet.is_some() && args.argc_ > 3 {
        let limit = if starting {
            262_144
        } else {
            worker_data::MESSAGE_LIMIT
        };
        let Some(list) = worker_data::BufferTransfers::check(cx, args, limit, 3) else {
            // The private wrapper maps false to a catchable DataCloneError.
            args.rval().set(mozjs::jsval::BooleanValue(false));
            return Ok(());
        };
        Some(list)
    } else {
        None
    };
    let parent = || {
        state
            .host
            .as_ref()
            .and_then(|h| h.node.as_ref())
            .ok_or("Node compatibility disabled")
    };
    if req[0] == "worker_receive_port" {
        let id = node_id(args, 1).ok_or("EINVAL: worker id")?;
        let port = worker_data::port_id(args, 2).ok_or("EINVAL: port ticket")?;
        let packet = if let Some(child) = &state.child {
            child.descendants()?.borrow().take_port(id, port)
        } else {
            parent()?.borrow().take_worker_port(id, port)
        };
        let Some(packet) = packet else {
            args.rval().set(UndefinedValue());
            return Ok(());
        };
        // SAFETY: JSAPI roots the return slot. Neither the host nor the
        // mailbox is borrowed across deserialization.
        let rval = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
        return packet.read(cx, rval);
    }
    if req[0] == "worker_take_clone" {
        let id = node_id(args, 1).ok_or("EINVAL: worker id")?;
        let slot = node_id(args, 2)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("EINVAL: worker packet slot")?;
        // Release the NodeHost borrow before re-entering SpiderMonkey.
        let packet = if let Some(child) = &state.child {
            child.descendants()?.borrow_mut().take_packet(id, slot)
        } else {
            parent()?.borrow_mut().take_worker_packet(id, slot)
        }
        .ok_or("EINVAL: unavailable worker packet")?;
        // SAFETY: JSAPI keeps the return slot rooted during this call.
        let rval = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
        return packet.read(cx, rval);
    }
    // A child can address only its own immediate descendants. It has
    // no NodeHost and never reaches the application's control provider.
    let r = if let Some(child) = &state.child {
        child.descendants().and_then(|threads| {
            threads
                .borrow_mut()
                .descendant_op(&req, packet, &child.crypto.borrow())
                .map_err(|error| error.to_string())
        })
    } else if req[0] == "process_memory_usage" {
        let rss = parent()?
            .borrow_mut()
            .op(serde_json::json!(["process_rss", []]), None);
        rss.map(|rss| node_memory_usage(cx, rss))
    } else if req[0] == "wasi_clock_wait" {
        #[cfg(target_os = "linux")]
        let waited = req
            .as_array()
            .filter(|request| request.len() == 2)
            .and_then(|request| request[1].as_array())
            .filter(|args| args.len() == 1)
            .and_then(|args| args[0].as_u64())
            .filter(|&nanos| nanos <= 9_007_199_254_740_991)
            .is_some_and(|nanos| state.interrupt.wait_wasi_clock(nanos));
        #[cfg(not(target_os = "linux"))]
        let waited = false;
        Ok(serde_json::Value::Bool(waited))
    } else if req[0] == "wasi_sched_yield" {
        #[cfg(target_os = "linux")]
        let yielded = req.as_array().is_some_and(|request| {
            request.len() == 2 && request[1].as_array().is_some_and(Vec::is_empty)
        }) && state.interrupt.wait_wasi_clock(0)
            && {
                // A zero-duration budget check releases the interrupt
                // lock before relinquishing the VM thread's time slice.
                std::thread::yield_now();
                state.interrupt.wait_wasi_clock(0)
            };
        #[cfg(not(target_os = "linux"))]
        let yielded = false;
        Ok(serde_json::Value::Bool(yielded))
    } else {
        parent()?.borrow_mut().op(req, packet)
    };
    if let Some(list) = transfers {
        if r.as_ref()
            .is_ok_and(|value| starting || value.as_bool() == Some(true))
        {
            list.detach(cx)?;
        }
    }
    let out = match r {
        Ok(v) => serde_json::Value::Object(serde_json::Map::from_iter([("ok".into(), v)])),
        Err(e) => serde_json::json!({"error":e}),
    };
    // SAFETY: `args.rval()` is a live output slot for this native call.
    let rval = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
    if !parse_json(cx, &out.to_string(), rval) {
        return Err("cannot encode control result".into());
    }
    Ok(())
}
// SAFETY: Registered as a JS native function in the application realm;
// SpiderMonkey passes a live context/argument vector and `callback` seals
// panics/errors across the FFI boundary.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
unsafe extern "C" fn node_write(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let ok = (|| {
            let id = node_id(args, 0)?;
            let cb = node_id(args, 1)?;
            let v = args.get(2).get();
            if !v.is_object() {
                return None;
            }
            let a = mozjs::typedarray::Uint8Array::from(v.to_object()).ok()?;
            if a.is_shared() {
                return None;
            }
            let node = state.host.as_ref()?.node.as_ref()?.borrow();
            if argc == 4 {
                let port = u16::try_from(node_id(args, 3)?).ok()?;
                return Some(node.io.write_to(id, cb, a.as_slice_safe(cx.no_gc())?, Some(port)));
            }
            Some(node.write(id, cb, a.as_slice_safe(cx.no_gc())?))
        })()
        .unwrap_or(false);
        args.rval().set(mozjs::jsval::BooleanValue(ok));
        Ok(())
    };
    // SAFETY: JSAPI calls this native function with a live context/argv pair.
    unsafe { callback(cx, argc, vp, handler) }
}
// SAFETY: Registered as a JS native function in the application realm;
// SpiderMonkey passes a live context/argument vector and `callback` catches
// panics while reporting host errors to JS.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
unsafe extern "C" fn node_task(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let req: serde_json::Value =
            serde_json::from_str(&string_arg(cx, args, 0)?).map_err(|e| e.to_string())?;
        let id = req["id"].as_u64().ok_or("invalid task id")?;
        let op = req["op"].as_str().ok_or("invalid task op")?.to_owned();
        let v = args.get(1).get();
        let input = if v.is_object() {
            let a = mozjs::typedarray::Uint8Array::from(v.to_object())
                .map_err(|_| "invalid task bytes")?;
            if a.is_shared() {
                return Err("shared task input not supported".into());
            }
            let slice = a.as_slice_safe(cx.no_gc()).ok_or("detached task bytes")?;
            if slice.len() > super::node_tasks::MAX_BINARY {
                return Err("task bytes budget".into());
            }
            slice.to_vec()
        } else {
            Vec::new()
        };
        if let Some(child) = &state.child {
            // Only synchronous, worker-local SQLite operations are available.
            // No worker task can reach the parent reactor or its file table.
            if !op.starts_with("sqlite.") || req["async"] != false {
                return Err("EACCES: unsupported worker task".into());
            }
            let result = child
                .databases
                .try_borrow_mut()
                .map_err(|_| "ERR_INVALID_STATE: worker database busy")?
                .call(op, req["args"].clone(), input);
            return return_task_result(cx, args, result, child.metrics.clone());
        }
        let result = state
            .host
            .as_ref()
            .and_then(|h| h.node.as_ref())
            .ok_or("Node compatibility disabled")?
            .borrow_mut()
            .tasks
            .submit(
                id,
                op,
                req["args"].clone(),
                input,
                req["async"].as_bool() == Some(true),
            );
        let out = match result {
            Ok(v) => serde_json::json!({"ok":v}),
            Err(e) => serde_json::json!({"error":e}),
        };
        // SAFETY: `args.rval()` is a live output slot for this native call.
        let rval = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
        if !parse_json(cx, &out.to_string(), rval) {
            return Err("task result encoding".into());
        }
        Ok(())
    };
    // SAFETY: JSAPI calls this native function with a live context/argv pair.
    unsafe { callback(cx, argc, vp, handler) }
}
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
struct ExternalRead {
    bytes: Vec<u8>,
    metrics: Arc<super::node_binary::BinaryMetrics>,
}
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
// SAFETY: Passed as the ArrayBuffer free callback together with an `owner`
// created by `Box::into_raw` in `return_external`; SpiderMonkey invokes it once
// when the buffer is released, so reconstructing the Box is unique and valid.
unsafe extern "C" fn drop_external(_: *mut c_void, owner: *mut c_void) {
    // SAFETY: JSAPI invokes this finalizer once with the `Box::into_raw`
    // owner pointer supplied by `NewExternalArrayBuffer`.
    let o = unsafe { Box::from_raw(owner.cast::<ExternalRead>()) };
    o.metrics
        .external_capacity
        .fetch_sub(o.bytes.capacity(), Ordering::Relaxed);
    o.metrics.external_freed.fetch_add(1, Ordering::Relaxed);
}
// SAFETY: Registered as a JS native function in the application realm;
// SpiderMonkey supplies a live context/argument vector and `callback` contains
// panics while translating errors to JS exceptions.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
unsafe extern "C" fn node_read(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let id = node_id(args, 0).ok_or("invalid id")?;
        let task = args.get(2).get().is_boolean() && args.get(2).get().to_boolean();
        let max = if task || id >= super::node_server::SERVER_ID_BASE {
            super::node_tasks::MAX_BINARY as u64
        } else {
            65536
        };
        let n = node_id(args, 1).filter(|v| *v <= max).ok_or("read size")? as usize;
        let mut host = state
            .host
            .as_ref()
            .and_then(|h| h.node.as_ref())
            .ok_or("Node compatibility disabled")?
            .borrow_mut();
        let bytes = if task {
            host.tasks.take(id, n)
        } else {
            host.take_read(id, n)
        };
        let Some(bytes) = bytes else {
            args.rval().set(mozjs::jsval::NullValue());
            return Ok(());
        };
        let metrics = host.io.metrics.binary.clone();
        drop(host);
        // SAFETY: `cx` and `args` belong to this live native callback.
        unsafe { return_external(cx, args, bytes, metrics)? };
        Ok(())
    };
    // SAFETY: JSAPI calls this native function with a live context/argv pair.
    unsafe { callback(cx, argc, vp, handler) }
}

// SAFETY: Called from node_read or return_task_result on the owning thread with a live
// context and argument vector; ownership of `bytes`/`metrics` is either copied
// into a JS-owned array or transferred to the Box whose owner pointer is paired
// with `drop_external` for the lifetime of the external ArrayBuffer.
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
unsafe fn return_external(
    cx: &mut JSContext,
    args: &CallArgs,
    bytes: Vec<u8>,
    metrics: Arc<super::node_binary::BinaryMetrics>,
) -> Result<(), String> {
    let n = bytes.len();
    if n == 0 || !metrics.reserve_external(bytes.capacity(), n) {
        // SAFETY: `cx` is a live context for this native callback.
        rooted!(&in(cx) let view=unsafe { api::JS_NewUint8Array(cx,n) });
        if view.get().is_null() {
            return Err("array allocation failed".into());
        }
        let mut a = mozjs::typedarray::Uint8Array::from(view.get()).map_err(|_| "array type")?;
        a.as_mut_slice_safe(cx.no_gc())
            .ok_or("detached buffer")?
            .copy_from_slice(&bytes);
        args.rval().set(mozjs::jsval::ObjectValue(view.get()));
        return Ok(());
    }
    let mut o = Box::new(ExternalRead { bytes, metrics });
    let data = o.bytes.as_mut_ptr().cast();
    let owner = Box::into_raw(o).cast();
    // SAFETY: `cx` is live, `data` remains owned by the leaked `ExternalRead`
    // until `drop_external` runs, and `owner` is a valid pointer for it.
    rooted!(&in(cx) let ab=unsafe { api::NewExternalArrayBuffer(cx,n,data,Some(drop_external),owner) });
    if ab.get().is_null() {
        return Err("external allocation failed".into());
    }
    // SAFETY: `ab` is a rooted live array buffer handle for this callback.
    rooted!(&in(cx) let view=unsafe { api::JS_NewUint8ArrayWithBuffer(cx,ab.handle(),0,n as i64) });
    if view.get().is_null() {
        return Err("view allocation failed".into());
    }
    args.rval().set(mozjs::jsval::ObjectValue(view.get()));
    Ok(())
}
// SAFETY: Registered as a JS native function in the application realm;
// SpiderMonkey supplies a live context/argument vector and `callback` catches
// panics and converts host failures into JS exceptions.
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
unsafe extern "C" fn node_crypto(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let req: serde_json::Value =
            serde_json::from_str(&string_arg(cx, args, 0)?).map_err(|e| e.to_string())?;
        #[cfg(not(target_os = "wasi"))]
        let (result, metrics) = if let Some(child) = &state.child {
            let result = crypto_operation(cx, args, &req, &mut child.crypto.borrow_mut(), &child.metrics, None);
            (result, child.metrics.clone())
        } else {
            let mut host = state
                .host
                .as_ref()
                .and_then(|h| h.node.as_ref())
                .ok_or("Node compatibility disabled")?
                .borrow_mut();
            let host = &mut *host;
            let metrics = host.io.metrics.binary.clone();
            let result = crypto_operation(
                cx,
                args,
                &req,
                &mut host.crypto,
                &metrics,
                Some(&mut |id, meta, owned, key| {
                    host.tasks.submit_crypto(id, meta, owned, key).map(|_| ())
                }),
            );
            (result, metrics)
        };
        #[cfg(target_os = "wasi")]
        let (result, metrics) = {
            let mut table = state
                .web_crypto
                .as_ref()
                .ok_or("Web Crypto disabled")?
                .borrow_mut();
            let metrics = state.web_binary.as_ref().unwrap().clone();
            let result = crypto_operation(cx, args, &req, &mut table, &metrics, None);
            (result, metrics)
        };
        return_task_result(cx, args, result, metrics)
    };
    // SAFETY: JSAPI calls this native function with a live context/argv pair.
    unsafe { callback(cx, argc, vp, handler) }
}

#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
fn return_task_result(
    cx: &mut JSContext,
    args: &CallArgs,
    result: super::node_binary::TaskResult,
    metrics: Arc<super::node_binary::BinaryMetrics>,
) -> Result<(), String> {
    use super::node_binary::ResultData;
    let out = match result {
        Ok(ResultData {
            bytes: Some(bytes), ..
        }) => {
            // SAFETY: `cx` and `args` belong to this live native callback.
            return unsafe { return_external(cx, args, bytes, metrics) };
        }
        Ok(ResultData { value, .. }) => serde_json::json!({"ok":value}),
        Err(e) => serde_json::json!({"error":e}),
    };
    // SAFETY: `args.rval()` is a live output slot for this native call.
    let rval = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
    if !parse_json(cx, &out.to_string(), rval) {
        return Err("binary task result encoding".into());
    }
    Ok(())
}

#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
fn crypto_operation(
    cx: &mut JSContext,
    args: &CallArgs,
    req: &serde_json::Value,
    table: &mut super::node_crypto::CryptoTable,
    metrics: &super::node_binary::BinaryMetrics,
    mut submit: Option<
        &mut dyn FnMut(
            u64,
            serde_json::Value,
            Vec<u8>,
            Option<super::node_crypto::CryptoLease>,
        ) -> Result<(), String>,
    >,
) -> super::node_binary::TaskResult {
    use super::node_binary::{empty, MAX_BINARY};
    let op = req["op"].as_str().ok_or("EINVAL: crypto op")?;
    let view = |i| {
        let v = args.get(i).get();
        if !v.is_object() {
            return Err("EINVAL: expected byte view");
        }
        let a =
            mozjs::typedarray::Uint8Array::from(v.to_object()).map_err(|_| "EINVAL: byte view")?;
        if a.is_shared() {
            return Err("EINVAL: shared crypto input");
        }
        Ok(a)
    };
    let mut a = view(1)?;
    if op == "random.fill" {
        let slice = a
            .as_mut_slice_safe(cx.no_gc())
            .ok_or("EINVAL: detached crypto input")?;
        if slice.len() > MAX_BINARY {
            return Err("ERR_OUT_OF_RANGE: crypto input budget".into());
        }
        super::node_crypto::fill(slice)?;
        metrics
            .crypto_input_borrowed
            .fetch_add(slice.len() as u64, Ordering::Relaxed);
        return empty(serde_json::Value::Null);
    }
    let (b, c, d) = (view(2)?, view(3)?, view(4)?);
    let a = a
        .as_slice_safe(cx.no_gc())
        .ok_or("EINVAL: detached crypto input")?;
    let b = b
        .as_slice_safe(cx.no_gc())
        .ok_or("EINVAL: detached crypto input")?;
    let c = c
        .as_slice_safe(cx.no_gc())
        .ok_or("EINVAL: detached crypto input")?;
    let d = d
        .as_slice_safe(cx.no_gc())
        .ok_or("EINVAL: detached crypto input")?;
    let asynchronous = req["async"].as_bool() == Some(true);
    if !asynchronous && !req["key"].is_u64() {
        let n = a.len() + b.len() + c.len() + d.len();
        if n > MAX_BINARY {
            return Err("ERR_OUT_OF_RANGE: crypto input budget".into());
        }
        metrics
            .crypto_input_borrowed
            .fetch_add(n as u64, Ordering::Relaxed);
        return table.execute(op, &req["args"], a, b, c, d);
    }
    let lease = if matches!(
        op,
        "asym.sign" | "asym.verify" | "asym.encrypt" | "asym.decrypt" | "asym.derive"
            | "asym.encapsulate" | "asym.decapsulate"
    ) {
        let id = req["key"].as_u64().ok_or("EINVAL: asymmetric key")?;
        Some(super::node_crypto::CryptoLease::Asym(table.asym_key(
            id,
            op,
            &req["args"],
            req["usage"].as_str().unwrap_or(""),
        )?))
    } else if let Some(id) = req["key"].as_u64() {
        Some(table.key_material(id, op, req["usage"].as_str().unwrap_or(""))?)
    } else {
        None
    };
    let n = a.len() + b.len() + c.len() + d.len();
    if n > MAX_BINARY {
        return Err("ERR_OUT_OF_RANGE: crypto input budget".into());
    }
    let derived = if (super::node_crypto::is_kdf(op) || op == "asym.derive")
        && req["key"].is_u64()
        && req["usage"] == "deriveKey"
    {
        req["derive"].clone()
    } else {
        serde_json::Value::Null
    };
    if asynchronous {
        let enqueue = submit
            .as_mut()
            .ok_or("ENOTSUP: background crypto worker unavailable")?;
        let id = req["id"].as_u64().ok_or("EINVAL: crypto task id")?;
        let mut owned = Vec::with_capacity(
            n + if super::node_crypto::is_cipher(op) {
                32
            } else {
                0
            },
        );
        for s in [a, b, c, d] {
            owned.extend_from_slice(s)
        }
        metrics
            .crypto_input_copied
            .fetch_add(n as u64, Ordering::Relaxed);
        let meta = serde_json::json!([op, req["args"], a.len(), b.len(), c.len(), derived]);
        enqueue(id, meta, owned, lease)?;
        empty(serde_json::Value::Null)
    } else {
        metrics
            .crypto_input_borrowed
            .fetch_add(n as u64, Ordering::Relaxed);
        let mut result = if let Some(key) = lease {
            super::node_crypto::lease_sync(key, op, &req["args"], a, b, c, d)?
        } else {
            super::node_crypto::stateless(op, &req["args"], a, b, c, d)?
        };
        if !derived.is_null() {
            table.key_insert(
                &derived,
                result.bytes.take().ok_or("EIO: missing derived key")?,
            )
        } else {
            Ok(result)
        }
    }
}
// Marking a promise must not consult user-defined .then or Symbol.species.
// SAFETY: This JSNative is registered only on a Node realm. JSAPI provides
// the owning context and its live argument vector for the entire call.
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
unsafe extern "C" fn node_builtin_class(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    fn handle(_: &State, cx: &mut JSContext, args: &CallArgs) -> Result<(), String> {
        let value = args.get(0).get();
        let mut class = js::ESClass::Other;
        let mut direct = false;
        if value.is_object() {
            rooted!(&in(cx) let object = value.to_object());
            // SAFETY: The object is rooted and remains alive in this realm; the
            // raw JSObject is used only transiently and not held across calls.
            let clasp = unsafe { mozjs::rust::get_object_class(object.get()) };
            // SAFETY: get_object_class returns a non-null JSClass pointer for
            // a valid JSObject, and its name field is a valid C string.
            let (name, flags) =
                unsafe { (CStr::from_ptr((*clasp).name).to_bytes(), (*clasp).flags) };
            direct = flags & js::JSCLASS_IS_PROXY == 0;
            if !direct && name == b"Proxy" {
                args.rval().set(mozjs::jsval::Int32Value(12));
                return Ok(());
            }
            if name == b"Generator" || name == b"AsyncGenerator" {
                args.rval().set(mozjs::jsval::Int32Value(13));
                return Ok(());
            }
            // SAFETY: The object is rooted in this realm and GetBuiltinClass
            // inspects only its native class without invoking user code,
            // consuming iterators, or touching promise handling.
            if !unsafe { api::GetBuiltinClass(cx, object.handle(), &mut class) } {
                return Err("Failed to inspect built-in class".into());
            }
            if direct && matches!(class, js::ESClass::Other) {
                // SAFETY: The object is rooted and direct excludes proxies and
                // wrappers. Only a native typed array reaches the second call.
                let plain_view = unsafe {
                    js::JS_IsTypedArrayObject(object.get())
                        && !js::NativeObjectHasOwnProperties(object.get())
                };
                if plain_view {
                    // console-table.ts can preview the view without listing its indices.
                    args.rval().set(mozjs::jsval::Int32Value(15));
                    return Ok(());
                }
            }
        }
        use js::ESClass as Brand;
        let code: i32 = match class {
            Brand::Date => 1,
            Brand::RegExp => 2,
            Brand::Error => 3,
            Brand::Promise => 4,
            Brand::Arguments => 5,
            Brand::Map => 6,
            Brand::Set => 7,
            Brand::MapIterator => 8,
            Brand::SetIterator => 9,
            Brand::ArrayBuffer => 10,
            Brand::SharedArrayBuffer => 11,
            // Only direct PlainObject/ArrayObject instances use the engine's
            // enumerable-property clone path. Never project a proxy wrapper.
            Brand::Object | Brand::Array if direct => 14,
            _ => 0,
        };
        args.rval().set(mozjs::jsval::Int32Value(code));
        Ok(())
    }
    // SAFETY: The native call frame is live and callback contains Rust panics.
    unsafe { callback(cx, argc, vp, handle) }
}

// SAFETY: This JSNative is registered only on a Node realm. JSAPI provides
// the owning context and its live argument vector for the entire call.
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
unsafe extern "C" fn mark_promise(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    fn handle(_: &State, cx: &mut JSContext, args: &CallArgs) -> Result<(), String> {
        args.rval().set(mozjs::jsval::BooleanValue(false));
        let value = args.get(0).get();
        if value.is_object() {
            rooted!(&in(cx) let object = value.to_object());
            // SAFETY: The object is rooted in this realm and IsPromiseObject
            // checks its native class before we change the rejection tracker.
            if unsafe { api::IsPromiseObject(object.handle()) } {
                // SAFETY: The checked promise remains rooted across JSAPI's
                // notification of the owning runtime's rejection tracker.
                if !unsafe { api::SetAnyPromiseIsHandled(cx, object.handle()) } {
                    return Err("Failed to mark promise as handled".into());
                }
                args.rval().set(mozjs::jsval::BooleanValue(true));
            }
        }
        Ok(())
    }
    // SAFETY: The native call frame is live and callback contains Rust panics.
    unsafe { callback(cx, argc, vp, handle) }
}

// SAFETY: Registered as a JS native function; SpiderMonkey passes a non-null
// live context and a valid `(argc, vp)` argument vector on the owning thread
// for the duration of the call.
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
unsafe extern "C" fn structured_clone(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    // SAFETY: JSAPI calls this native function with a live context/argv pair.
    let mut cx = unsafe { JSContext::from_ptr(NonNull::new_unchecked(cx)) };
    // SAFETY: JSAPI supplies `vp` and `argc` for the live native call.
    let args = unsafe { CallArgs::from_vp(vp, argc) };
    if argc > 1 && !args.get(1).get().is_undefined() {
        // SAFETY: `cx` is the live context supplied to this native callback.
        unsafe {
            js::JS_ReportErrorASCII(
                cx.raw_cx(),
                c"structuredClone transfer options not supported".as_ptr(),
            );
        }
        return false;
    }
    // SAFETY: argument 0 and `args.rval()` are live handles for this call.
    unsafe {
        api::JS_StructuredClone(
            &mut cx,
            mozjs::rust::Handle::from_raw(args.get(0)),
            mozjs::rust::MutableHandle::from_raw(args.rval()),
            ptr::null(),
            ptr::null_mut(),
        )
    }
}
#[cfg(not(target_os = "wasi"))]
fn new_js_string(cx: &mut JSContext, text: &str, mut out: mozjs::rust::MutableHandleValue) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: `cx` is live and `units` remains allocated for the call; the
    // returned JSString pointer may be null and is checked before use.
    let s = unsafe { api::JS_NewUCStringCopyN(cx, units.as_ptr(), units.len()) };
    let Some(non_null) = NonNull::new(s) else {
        return false;
    };
    // SAFETY: `non_null` was checked and points to a live JSString allocated in
    // this context; creating a JS value from it keeps it rooted via `out`.
    out.set(mozjs::jsval::StringValue(unsafe { non_null.as_ref() }));
    true
}

// SAFETY: Registered as a JS native function in the inspector realm;
// SpiderMonkey passes a live context/argument vector on the owning thread and
// `callback` catches panics while reporting host errors to JS.
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
unsafe extern "C" fn debug_exchange_pause(
    cx: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let text = string_arg(cx, args, 0)?;
        let parsed: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let reason = parsed["reason"].as_str().unwrap_or("pause").to_string();
        let frames = parsed["frames"].as_array().cloned().unwrap_or_default();
        let debug = state.debug.as_ref().ok_or("missing debug session")?;
        if let Some(cmd_json) = debug
            .exchange_pause(reason, frames)
            .and_then(|c| c.to_json())
        {
            // SAFETY: `args.rval()` is a live output slot for this native call.
            let mut rval = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
            if !new_js_string(cx, &cmd_json, rval.reborrow()) {
                return Err("failed to allocate debug command string".into());
            }
        } else {
            args.rval().set(UndefinedValue());
        }
        Ok(())
    };
    // SAFETY: JSAPI calls this native function with a live context, argv
    // pointer, and argument count valid for the duration of the call.
    unsafe { callback(cx, argc, vp, handler) }
}

// SAFETY: Registered as a JS native function in the inspector realm;
// SpiderMonkey passes a live context/argument vector and `callback` seals
// panics/errors across the FFI boundary.
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
unsafe extern "C" fn debug_reply(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        // SAFETY: argument 0 belongs to the live native call's argument vector.
        let ok = unsafe { mozjs::rust::ToBoolean(mozjs::rust::Handle::from_raw(args.get(0))) };
        let payload = string_arg(cx, args, 1)?;
        let val: serde_json::Value = serde_json::from_str(&payload).map_err(|e| e.to_string())?;
        let debug = state.debug.as_ref().ok_or("missing debug session")?;
        if ok {
            debug.complete_eval(Ok(val));
        } else {
            let msg = val["error"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| val.to_string());
            debug.complete_eval(Err(msg));
        }
        args.rval().set(UndefinedValue());
        Ok(())
    };
    // SAFETY: JSAPI calls this native function with a live context, argv
    // pointer, and argument count valid for the duration of the call.
    unsafe { callback(cx, argc, vp, handler) }
}

#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
struct EvalPermitGuard<'a>(&'a Cell<bool>);
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
impl Drop for EvalPermitGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

// SAFETY: Registered as a JS native function in the inspector realm;
// SpiderMonkey supplies a live context/argument vector and `callback` catches
// panics while restoring the eval permit guard before returning.
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
unsafe extern "C" fn debug_eval_with_permit(
    cx: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
) -> bool {
    let handler = |state: &State, cx: &mut JSContext, args: &CallArgs| -> Result<(), String> {
        let target_val = args.get(0).get();
        if !target_val.is_object() {
            return Err("expected Debugger.Frame object".into());
        }
        let expr = string_arg(cx, args, 1)?;
        rooted!(&in(cx) let frame_obj = target_val.to_object());
        rooted!(&in(cx) let mut js_expr = UndefinedValue());
        if !new_js_string(cx, &expr, js_expr.handle_mut()) {
            return Err("failed to allocate eval expression string".into());
        }
        let arg_vals = [js_expr.get()];
        let call_args = HandleValueArray {
            length_: 1,
            elements_: arg_vals.as_ptr(),
        };
        state.allow_debugger_eval.set(true);
        let _guard = EvalPermitGuard(&state.allow_debugger_eval);
        // SAFETY: `cx`, `frame_obj`, and `args.rval()` are live JSAPI handles
        // for the duration of this native callback.
        let called = unsafe {
            api::JS_CallFunctionName(
                cx,
                frame_obj.handle(),
                c"eval".as_ptr(),
                &call_args,
                mozjs::rust::MutableHandle::from_raw(args.rval()),
            )
        };
        if !called {
            return Err(exception(cx));
        }
        Ok(())
    };
    // SAFETY: JSAPI calls this native function with a live context, argv
    // pointer, and argument count valid for the duration of the call.
    unsafe { callback(cx, argc, vp, handler) }
}
