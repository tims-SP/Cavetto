//! All JSAPI access stays on one owning thread, except interrupt requests.
#[cfg(not(target_os = "wasi"))]
use super::native::Host;
use super::Bundle;
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
mod async_context;
#[cfg(not(target_os = "wasi"))]
mod worker;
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
    // SpiderMonkey owns this static, nul-terminated string.
    unsafe { CStr::from_ptr(js::JS_GetImplementationVersion()) }
        .to_string_lossy()
        .into_owned()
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
            let raw = NonNull::new(js::JS_NewContext(128 << 20, ptr::null_mut()))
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
        #[cfg(any(
            all(feature = "node-compat", not(target_os = "wasi")),
            all(feature = "node-compat-web", target_os = "wasi")
        ))]
        if let Some(a) = &self._state.async_context {
            unsafe { a.close(&mut self.cx, self._state) }
        }
        // All rooted handles and realm guards have left scope by now.
        unsafe { js::JS_DestroyContext(self.cx.raw_cx()) };
    }
}

#[cfg_attr(target_os = "wasi", derive(Default))]
pub(super) struct State {
    #[cfg(not(target_os = "wasi"))]
    host: Host,
    #[cfg(any(
        all(feature = "node-compat", not(target_os = "wasi")),
        all(feature = "node-compat-web", target_os = "wasi")
    ))]
    async_context: Option<async_context::AsyncContext>,
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    web_crypto: Option<RefCell<super::node_crypto::CryptoTable>>,
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    web_binary: Option<Arc<super::node_binary::BinaryMetrics>>,

    #[cfg(not(target_os = "wasi"))]
    interrupt: Arc<worker::Interrupt>,
    scene: RefCell<Scene>,
    #[cfg(target_os = "wasi")]
    pub(super) batches: RefCell<Vec<Vec<serde_json::Value>>>,
    error: RefCell<Option<String>>,
    unhandled: Cell<usize>,
}

#[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
impl State {
    pub(super) fn new_web() -> Self {
        let binary = Arc::new(super::node_binary::BinaryMetrics::default());
        Self {
            async_context: Some(async_context::AsyncContext::new_web()),
            web_crypto: Some(RefCell::new(super::node_crypto::CryptoTable::new(
                binary.clone(),
            ))),
            web_binary: Some(binary),
            ..Self::default()
        }
    }
}
// The private pointer borrows State for Context's lifetime. Only its owner
// thread calls these functions. Engine-internal interrupts must be allowed.
#[cfg(not(target_os = "wasi"))]
unsafe extern "C" fn check_interrupt(cx: *mut RawJSContext) -> bool {
    let state = &*js::JS_GetContextPrivate(cx).cast::<State>();
    if state.interrupt.requested.load(Ordering::Acquire) {
        #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
        if state.async_context.is_none() {
            js::StopDrainingJobQueue(cx);
        }
        #[cfg(not(all(feature = "node-compat", not(target_os = "wasi"))))]
        js::StopDrainingJobQueue(cx);
        return false;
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
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    CollectGarbage,
    #[cfg(feature = "devtools")]
    Evaluate {
        source: String,
        url: CString,
    },
    Call {
        name: &'static CStr,
        argument: String,
    },
}

pub(crate) struct Completed {
    pub scene: Scene,
    pub value: Result<String, String>,
}

pub(super) fn run(
    engine: JSEngineHandle,
    state: &State,
    bundle: Bundle,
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
    let mut realm = AutoRealm::new_from_handle(cx, global.handle());
    let (global, cx) = realm.global_and_reborrow();
    unsafe {
        if !api::InitRealmStandardClasses(cx)
            || api::JS_DefineFunction(cx, global, c"cavettoEmit".as_ptr(), Some(emit), 1, 0)
                .is_null()
        {
            return Err(exception(cx));
        }
        #[cfg(feature = "devtools")]
        if api::JS_DefineFunction(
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
        if api::JS_DefineFunction(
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

    rooted!(&in(cx) let mut result = UndefinedValue());
    for (name, source) in [
        ("cavetto-bootstrap.js", include_str!("bootstrap.js")),
        #[cfg(feature = "devtools")]
        ("cavetto-dev.js", include_str!("devtools.js")),
    ] {
        let opts = CompileOptionsWrapper::new(cx, CString::new(name).unwrap(), 1);
        evaluate_script(cx, global, source, result.handle_mut(), opts)
            .map_err(|_| exception(cx))?;
    }
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    if let Some(node) = &state.host.node {
        for (name, f, n) in [
            (
                c"__cavettoNodeControl",
                node_op as unsafe extern "C" fn(*mut RawJSContext, u32, *mut Value) -> bool,
                1,
            ),
            (c"__cavettoNodeWrite", node_write, 3),
            (c"__cavettoNodeRead", node_read, 3),
            (c"__cavettoNodeTask", node_task, 2),
            (c"__cavettoNodeCrypto", node_crypto, 5),
            (c"structuredClone", structured_clone, 1),
            (c"__cavettoAsyncSwap", async_context::swap, 1),
        ] {
            if unsafe { api::JS_DefineFunction(cx, global, name.as_ptr(), Some(f), n, 0) }.is_null()
            {
                return Err(exception(cx));
            }
        }
        let boot = node.borrow().config.bootstrap.clone();
        let opts =
            CompileOptionsWrapper::new(cx, CString::new("node-compat-bootstrap.js").unwrap(), 1);
        evaluate_script(cx, global, &boot, result.handle_mut(), opts).map_err(|_| exception(cx))?;
    }
    #[cfg(all(feature = "node-compat-web", target_os = "wasi"))]
    for (name, f, n) in [
        (
            c"__cavettoNodeCrypto",
            node_crypto as unsafe extern "C" fn(*mut RawJSContext, u32, *mut Value) -> bool,
            5,
        ),
        (c"__cavettoAsyncSwap", async_context::swap, 1),
        (c"structuredClone", structured_clone, 1),
    ] {
        if unsafe { api::JS_DefineFunction(cx, global, name.as_ptr(), Some(f), n, 0) }.is_null() {
            return Err(exception(cx));
        }
    }
    let name = CString::new(bundle.artifact_id.as_str()).map_err(|e| e.to_string())?;
    let opts = CompileOptionsWrapper::new(cx, name, 1);
    evaluate_script(
        cx,
        global,
        bundle.source.as_str(),
        result.handle_mut(),
        opts,
    )
    .map_err(|_| exception(cx))?;
    drop(bundle);
    let mut value = Ok(String::new());
    #[cfg(any(
        all(feature = "node-compat", not(target_os = "wasi")),
        all(feature = "node-compat-web", target_os = "wasi")
    ))]
    let mut last_key_gc = 0usize;
    loop {
        // Drain real engine jobs, then let Solid publish any pending work.
        unsafe {
            api::RunJobs(cx);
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
                    .node
                    .as_ref()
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
                        api::RunJobs(cx);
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
            api::RunJobs(cx);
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
        state.scene.replace(scene);
        value = match input {
            #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
            Input::CollectGarbage => {
                unsafe { api::JS_GC(cx, js::GCReason::API) };
                Ok(String::new())
            }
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
            Input::Call { name, argument } => {
                call(cx, global, name, &argument, result.handle_mut())
                    .and_then(|_| value_string(cx, result.handle()))
            }
        };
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
        let response = state
            .host
            .invoke(&id, &action)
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
unsafe extern "C" fn node_op(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    callback(cx, argc, vp, |state, cx, args| {
        let input = string_arg(cx, args, 0)?;
        if input.len() > 4 * 1024 * 1024 {
            return Err("control budget".into());
        }
        let req = serde_json::from_str(&input).map_err(|e| e.to_string())?;
        let r = state
            .host
            .node
            .as_ref()
            .ok_or("Node compatibility disabled")?
            .borrow_mut()
            .op(req);
        let out = match r {
            Ok(v) => serde_json::Value::Object(serde_json::Map::from_iter([("ok".into(), v)])),
            Err(e) => serde_json::json!({"error":e}),
        };
        if !parse_json(
            cx,
            &out.to_string(),
            mozjs::rust::MutableHandle::from_raw(args.rval()),
        ) {
            return Err("cannot encode control result".into());
        }
        Ok(())
    })
}
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
unsafe extern "C" fn node_write(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    callback(cx, argc, vp, |state, cx, args| {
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
            Some(
                state
                    .host
                    .node
                    .as_ref()?
                    .borrow()
                    .write(id, cb, a.as_slice_safe(cx.no_gc())?),
            )
        })()
        .unwrap_or(false);
        args.rval().set(mozjs::jsval::BooleanValue(ok));
        Ok(())
    })
}
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
unsafe extern "C" fn node_task(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    callback(cx, argc, vp, |state, cx, args| {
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
        let result = state
            .host
            .node
            .as_ref()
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
        if !parse_json(
            cx,
            &out.to_string(),
            mozjs::rust::MutableHandle::from_raw(args.rval()),
        ) {
            return Err("task result encoding".into());
        }
        Ok(())
    })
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
unsafe extern "C" fn drop_external(_: *mut c_void, owner: *mut c_void) {
    let o = Box::from_raw(owner.cast::<ExternalRead>());
    o.metrics
        .external_capacity
        .fetch_sub(o.bytes.capacity(), Ordering::Relaxed);
    o.metrics.external_freed.fetch_add(1, Ordering::Relaxed);
}
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
unsafe extern "C" fn node_read(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    callback(cx, argc, vp, |state, cx, args| {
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
            .node
            .as_ref()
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
        return_external(cx, args, bytes, metrics)?;
        Ok(())
    })
}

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
        rooted!(&in(cx) let view=api::JS_NewUint8Array(cx,n));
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
    rooted!(&in(cx) let ab=api::NewExternalArrayBuffer(cx,n,data,Some(drop_external),owner));
    if ab.get().is_null() {
        return Err("external allocation failed".into());
    }
    rooted!(&in(cx) let view=api::JS_NewUint8ArrayWithBuffer(cx,ab.handle(),0,n as i64));
    if view.get().is_null() {
        return Err("view allocation failed".into());
    }
    args.rval().set(mozjs::jsval::ObjectValue(view.get()));
    Ok(())
}
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
unsafe extern "C" fn node_crypto(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    callback(cx, argc, vp, |state, cx, args| {
        use super::node_binary::ResultData;
        let req: serde_json::Value =
            serde_json::from_str(&string_arg(cx, args, 0)?).map_err(|e| e.to_string())?;
        #[cfg(not(target_os = "wasi"))]
        let (result, metrics) = {
            let mut host = state
                .host
                .node
                .as_ref()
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
        let out = match result {
            Ok(ResultData {
                bytes: Some(bytes), ..
            }) => return return_external(cx, args, bytes, metrics),
            Ok(ResultData { value, .. }) => serde_json::json!({"ok":value}),
            Err(e) => serde_json::json!({"error":e}),
        };
        if !parse_json(
            cx,
            &out.to_string(),
            mozjs::rust::MutableHandle::from_raw(args.rval()),
        ) {
            return Err("crypto result encoding".into());
        }
        Ok(())
    })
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
    let lease = if matches!(op, "asym.sign" | "asym.verify") {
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
    let derived = if op == "pbkdf2" && req["key"].is_u64() && req["usage"] == "deriveKey" {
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
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
unsafe extern "C" fn structured_clone(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let mut cx = JSContext::from_ptr(NonNull::new_unchecked(cx));
    let args = CallArgs::from_vp(vp, argc);
    if argc > 1 && !args.get(1).get().is_undefined() {
        js::JS_ReportErrorASCII(
            cx.raw_cx(),
            c"structuredClone transfer options not supported".as_ptr(),
        );
        return false;
    }
    api::JS_StructuredClone(
        &mut cx,
        mozjs::rust::Handle::from_raw(args.get(0)),
        mozjs::rust::MutableHandle::from_raw(args.rval()),
        ptr::null(),
        ptr::null_mut(),
    )
}
