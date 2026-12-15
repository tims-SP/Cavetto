//! All JSAPI access stays on one owning thread, except interrupt requests.
#[cfg(not(target_os = "wasi"))]
use super::{
    native::Host,
    stencil::{compile_to_stencil_bytes, load_or_compile_and_execute, StencilCache, StencilCacheStats},
};

#[cfg(not(target_os = "wasi"))]
mod worker;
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
use std::sync::{atomic::Ordering, Arc, Mutex};
use std::{
    cell::{Cell, RefCell},
    ffi::{c_void, CStr, CString},
    panic::{catch_unwind, AssertUnwindSafe},
    ptr::{self, NonNull},
};
#[cfg(not(target_os = "wasi"))]
pub(super) use worker::Worker;

pub(super) fn version() -> String {
    // SpiderMonkey owns this static, nul-terminated string.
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
        let priv_ptr = unsafe { js::JS_GetContextPrivate(cx) };
        if !priv_ptr.is_null() {
            let state = unsafe { &*priv_ptr.cast::<State>() };
            if state.allow_debugger_eval.get() {
                unsafe { *allowed = true };
                return true;
            }
        }
    }
    #[cfg(not(all(not(target_os = "wasi"), feature = "devtools")))]
    let _ = cx;
    // JSAPI supplies a valid out-parameter for the policy decision.
    unsafe { *allowed = false };
    true
}

struct Context<'a> {
    cx: JSContext,
    _state: &'a State,
    _engine: JSEngineHandle,
}

impl<'a> Context<'a> {
    fn new(engine: JSEngineHandle, state: &'a State) -> Result<Self, String> {
        // mozjs::Runtime::new initializes self-hosted code immediately. The
        // internal job queue must be installed *before* that step (JSContext.cpp).
        unsafe {
            let raw = NonNull::new(js::JS_NewContext(
                if state.isolated() {
                    64 << 20
                } else {
                    128 << 20
                },
                ptr::null_mut(),
            ))
            .ok_or("cannot create SpiderMonkey context")?;
            let mut owner = Self {
                cx: JSContext::from_ptr(raw),
                _state: state,
                _engine: engine,
            };
            let cx = &mut owner.cx;
            js::JS_SetNativeStackQuota(raw.as_ptr(), 1 << 20, 0, 0);
            if !api::UseInternalJobQueues(cx)
                || !api::InitSelfHostedCode(cx, Default::default(), None)
            {
                return Err("SpiderMonkey initialization failed".into());
            }
            let data = ptr::from_ref(state).cast_mut().cast();
            api::JS_SetSecurityCallbacks(cx, &APPLICATION_POLICY);
            api::JS_SetContextPrivate(cx, data);
            api::SetPromiseRejectionTrackerCallback(cx, Some(track_rejection), data);
            #[cfg(not(target_os = "wasi"))]
            {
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
        // All rooted handles and realm guards have left scope by now.
        unsafe { js::JS_DestroyContext(self.cx.raw_cx()) };
    }
}

#[cfg_attr(target_os = "wasi", derive(Default))]
pub(super) struct State {
    #[cfg(not(target_os = "wasi"))]
    host: Option<Host>,
    #[cfg(not(target_os = "wasi"))]
    active: Cell<bool>,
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
}

// The private pointer borrows State for Context's lifetime. Only its owner
// thread calls these functions. Engine-internal interrupts must be allowed.
#[cfg(not(target_os = "wasi"))]
unsafe extern "C" fn check_interrupt(cx: *mut RawJSContext) -> bool {
    let state = &*js::JS_GetContextPrivate(cx).cast::<State>();
    if state.interrupt.requested.load(Ordering::Acquire) {
        js::StopDrainingJobQueue(cx);
        return false;
    }
    #[cfg(feature = "devtools")]
    if let Some(ref debug) = state.debug {
        if debug.pause_flag.swap(false, Ordering::AcqRel) && !debug.is_paused_flag() {
            let insp = state.inspector_global.get();
            if !insp.is_null() {
                let mut js_cx = JSContext::from_ptr(NonNull::new_unchecked(cx));
                rooted!(&in(&mut js_cx) let insp_root = insp);
                let mut realm = AutoRealm::new_from_handle(&mut js_cx, insp_root.handle());
                let (insp_global, realm_cx) = realm.global_and_reborrow();
                rooted!(&in(realm_cx) let mut rval = UndefinedValue());
                let empty = HandleValueArray {
                    length_: 0,
                    elements_: ptr::null(),
                };
                let _ = api::JS_CallFunctionName(
                    realm_cx,
                    insp_global,
                    c"__cavettoDebugInterrupt".as_ptr(),
                    &empty,
                    rval.handle_mut(),
                );
            }
        }
    }
    true
}

unsafe extern "C" fn track_rejection(
    _: *mut RawJSContext,
    _: bool,
    _: js::HandleObject,
    status: js::PromiseRejectionHandlingState,
    data: *mut c_void,
) {
    let count = &(*data.cast::<State>()).unhandled;
    count.set(match status {
        js::PromiseRejectionHandlingState::Unhandled => count.get().saturating_add(1),
        js::PromiseRejectionHandlingState::Handled => count.get().saturating_sub(1),
    });
}

pub(crate) enum Input {
    Events(String),
    #[cfg(feature = "devtools")]
    Evaluate {
        source: String,
        url: CString,
    },
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    DebugSync,
    Call {
        name: &'static CStr,
        argument: String,
    },
}

pub(crate) struct Completed {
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
        host: None,
        active: Cell::new(false),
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
    let (bps, pause_now) = debug.snapshot_sync_inputs();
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
    ];
    let args = HandleValueArray {
        length_: 2,
        elements_: arg_vals.as_ptr(),
    };
    rooted!(&in(realm_cx) let mut rval = UndefinedValue());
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
    mut next: impl FnMut(Completed) -> Result<Option<(Scene, Input)>, String>,
) -> Result<(), String> {
    let mut owner = Context::new(engine, state)?;
    let cx = &mut owner.cx;
    let options = RealmOptions::default();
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
        unsafe {
            if !api::InitRealmStandardClasses(cx)
                || (!state.isolated()
                    && api::JS_DefineFunction(cx, global, c"cavettoEmit".as_ptr(), Some(emit), 1, 0)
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
            #[cfg(not(target_os = "wasi"))]
            if !state.isolated()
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

    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    sync_inspector_debug(cx, state, true);

    #[cfg(not(target_os = "wasi"))]
    if !state.isolated() {
        load_or_compile_and_execute(
            cx,
            global,
            &name,
            &source,
            result.handle_mut(),
            state.cache.as_deref(),
            state.cache_stats.as_deref(),
            exception,
        )?;
    } else {
        let cname = CString::new(name.as_str()).map_err(|e| e.to_string())?;
        let opts = CompileOptionsWrapper::new(cx, cname, 1);
        evaluate_script(cx, global, &source, result.handle_mut(), opts)
            .map_err(|_| exception(cx))?;
    }
    #[cfg(target_os = "wasi")]
    {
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
    loop {
        // Drain real engine jobs, then let Solid publish any pending work.
        unsafe {
            api::RunJobs(cx);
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
            api::RunJobs(cx);
        }
        #[cfg(all(target_os = "wasi", feature = "devtools"))]
        if !state.isolated() {
            rooted!(&in(cx) let mut updates_val = UndefinedValue());
            let empty = HandleValueArray {
                length_: 0,
                elements_: ptr::null(),
            };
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
        let Some((scene, input)) = next(Completed {
            scene: state.scene.take(),
            value,
        })?
        else {
            break;
        };
        #[cfg(not(target_os = "wasi"))]
        state.active.set(true);
        state.scene.replace(scene);
        #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
        sync_inspector_debug(cx, state, true);
        value = match input {
            Input::Events(payload) => {
                call(
                    cx,
                    global,
                    c"__cavettoDispatchEvent",
                    &payload,
                    result.handle_mut(),
                )?;
                Ok(String::new())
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
            Input::Call { name, argument } => {
                call(cx, global, name, &argument, result.handle_mut())
                    .and_then(|_| value_string(cx, result.handle()))
            }
        };
    }
    #[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
    state.inspector_global.set(ptr::null_mut());
    Ok(())
}

fn call(
    cx: &mut JSContext,
    global: mozjs::rust::HandleObject,
    name: &CStr,
    payload: &str,
    result: mozjs::rust::MutableHandleValue,
) -> Result<(), String> {
    rooted!(&in(cx) let mut event = UndefinedValue());
    // Pass data via JSAPI, never interpolate event or provider data into source.
    if !parse_json(cx, payload, event.handle_mut()) {
        return Err(exception(cx));
    }
    let args = HandleValueArray {
        length_: 1,
        elements_: event.as_ptr(),
    };
    if !unsafe { api::JS_CallFunctionName(cx, global, name.as_ptr(), &args, result) } {
        return Err(exception(cx));
    }
    Ok(())
}

fn value_string(cx: &mut JSContext, value: mozjs::rust::HandleValue) -> Result<String, String> {
    let string = unsafe { mozjs::rust::ToString(cx, value) };
    let s = NonNull::new(string).ok_or_else(|| exception(cx))?;
    Ok(unsafe { jsstr_to_string(cx, s) })
}

fn parse_json(cx: &mut JSContext, text: &str, out: mozjs::rust::MutableHandleValue) -> bool {
    let chars: Vec<u16> = text.encode_utf16().collect();
    let Ok(len) = u32::try_from(chars.len()) else {
        return false;
    };
    unsafe { api::JS_ParseJSON(cx, chars.as_ptr(), len, out) }
}

fn exception(cx: &mut JSContext) -> String {
    rooted!(&in(cx) let mut value = UndefinedValue());
    unsafe {
        if api::JS_IsExceptionPending(cx) && api::JS_GetPendingException(cx, value.handle_mut()) {
            api::JS_ClearPendingException(cx);
            if let Some(s) = NonNull::new(mozjs::rust::ToString(cx, value.handle())) {
                return jsstr_to_string(cx, s);
            }
        }
    }
    "SpiderMonkey execution failed".into()
}

#[cfg(feature = "devtools")]
unsafe extern "C" fn console_log(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    callback(cx, argc, vp, |_, cx, args| {
        let level = string_arg(cx, args, 0)?;
        let message = string_arg(cx, args, 1)?;
        eprintln!("Cavetto JS {level:?}: {message:?}");
        args.rval().set(UndefinedValue());
        Ok(())
    })
}

unsafe extern "C" fn emit(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    callback(cx, argc, vp, |state, cx, args| {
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
    })
}

#[cfg(not(target_os = "wasi"))]
unsafe extern "C" fn capability(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    callback(cx, argc, vp, |state, cx, args| {
        let id = string_arg(cx, args, 0)?;
        let action = string_arg(cx, args, 1)?;
        let payload = if id == "storage.app" && argc >= 3 {
            string_arg(cx, args, 2).ok()
        } else {
            None
        };
        let response = state
            .host
            .as_ref()
            .ok_or("missing application host")?
            .invoke(&id, &action, payload, state.active.get())
            .unwrap_or_else(|error| serde_json::json!({"status":"denied", "error":error}));
        if !parse_json(
            cx,
            &response.to_string(),
            mozjs::rust::MutableHandle::from_raw(args.rval()),
        ) {
            return Err("cannot encode capability response".into());
        }
        Ok(())
    })
}

fn string_arg(cx: &JSContext, args: &CallArgs, index: u32) -> Result<String, String> {
    let value = args.get(index).get();
    if !value.is_string() {
        return Err("expected a string".into());
    }
    // The JS stack roots this argument. No GC or user coercion is needed.
    Ok(unsafe { jsstr_to_string(cx, NonNull::new(value.to_string()).unwrap()) })
}

unsafe fn callback(
    cx: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
    f: impl FnOnce(&State, &mut JSContext, &CallArgs) -> Result<(), String>,
) -> bool {
    // JSAPI grants exclusive use of the context during a native callback.
    // No Rust unwind or borrowed JS value may cross the ABI.
    let state = &*js::JS_GetContextPrivate(cx).cast::<State>();
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let mut context = JSContext::from_ptr(NonNull::new_unchecked(cx));
        f(state, &mut context, &CallArgs::from_vp(vp, argc))
    }));
    let error = match outcome {
        Ok(Ok(())) => return true,
        Ok(Err(e)) => e,
        Err(_) => "Rust host callback panicked".into(),
    };
    state.error.replace(Some(error));
    js::JS_ReportErrorASCII(cx, c"Cavetto host callback failed".as_ptr());
    false
}

#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
fn new_js_string(
    cx: &mut JSContext,
    text: &str,
    mut out: mozjs::rust::MutableHandleValue,
) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    let s = unsafe { api::JS_NewUCStringCopyN(cx, units.as_ptr(), units.len()) };
    let Some(non_null) = NonNull::new(s) else {
        return false;
    };
    out.set(mozjs::jsval::StringValue(unsafe { non_null.as_ref() }));
    true
}

#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
unsafe extern "C" fn debug_exchange_pause(
    cx: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
) -> bool {
    callback(cx, argc, vp, |state, cx, args| {
        let text = string_arg(cx, args, 0)?;
        let parsed: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let reason = parsed["reason"].as_str().unwrap_or("pause").to_string();
        let frames = parsed["frames"].as_array().cloned().unwrap_or_default();
        let debug = state.debug.as_ref().ok_or("missing debug session")?;
        if let Some(cmd_json) = debug.exchange_pause(reason, frames).and_then(|c| c.to_json()) {
            let mut rval = mozjs::rust::MutableHandle::from_raw(args.rval());
            if !new_js_string(cx, &cmd_json, rval.reborrow()) {
                return Err("failed to allocate debug command string".into());
            }
        } else {
            args.rval().set(UndefinedValue());
        }
        Ok(())
    })
}

#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
unsafe extern "C" fn debug_reply(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    callback(cx, argc, vp, |state, cx, args| {
        let ok = mozjs::rust::ToBoolean(mozjs::rust::Handle::from_raw(args.get(0)));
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
    })
}

#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
unsafe extern "C" fn debug_eval_with_permit(
    cx: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
) -> bool {
    struct EvalPermitGuard<'a>(&'a Cell<bool>);
    impl Drop for EvalPermitGuard<'_> {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }
    callback(cx, argc, vp, |state, cx, args| {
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
        if !api::JS_CallFunctionName(
            cx,
            frame_obj.handle(),
            c"eval".as_ptr(),
            &call_args,
            mozjs::rust::MutableHandle::from_raw(args.rval()),
        ) {
            return Err(exception(cx));
        }
        Ok(())
    })
}

