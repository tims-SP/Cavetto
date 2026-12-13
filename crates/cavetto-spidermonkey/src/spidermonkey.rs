//! All JSAPI access stays on one owning thread, except interrupt requests.
#[cfg(not(target_os = "wasi"))]
use super::native::Host;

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
#[cfg(not(target_os = "wasi"))]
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

// JSAPI source loading (including authenticated DevTools evaluation) is
// host-controlled. A script must not compile arbitrary strings, even via a
// captured, indirect or async Function constructor.
static APPLICATION_POLICY: js::JSSecurityCallbacks = js::JSSecurityCallbacks {
    contentSecurityPolicyAllows: Some(deny_string_compilation),
    codeForEvalGets: None,
    subsumes: None,
};

unsafe extern "C" fn deny_string_compilation(
    _: *mut js::JSContext,
    _: js::RuntimeCode,
    _: js::HandleString,
    _: js::CompilationType,
    _: js::Handle<mozjs::gc::StackGCVector<*mut js::JSString>>,
    _: js::HandleString,
    _: js::Handle<mozjs::gc::StackGCVector<mozjs::jsval::JSVal>>,
    _: js::HandleValue,
    allowed: *mut bool,
) -> bool {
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
    scene: RefCell<Scene>,
    #[cfg(target_os = "wasi")]
    pub(super) batches: RefCell<Vec<Vec<serde_json::Value>>>,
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

    rooted!(&in(cx) let mut result = UndefinedValue());
    for (name, source) in [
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
        (name.as_str(), source.as_str()),
    ] {
        let name = CString::new(name).map_err(|e| e.to_string())?;
        let opts = CompileOptionsWrapper::new(cx, name, 1);
        evaluate_script(cx, global, source, result.handle_mut(), opts)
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
