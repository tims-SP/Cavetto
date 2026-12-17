//! Standalone SM5 engine check. Only this test executable exposes a controller
//! on standard input. No socket, arbitrary script loading or production hook.
use mozjs::{
    context::{JSContext, RawJSContext},
    conversions::jsstr_to_string,
    jsapi::{self as js, CallArgs, OnNewGlobalHookOption, Value},
    jsval::UndefinedValue,
    realm::AutoRealm,
    rooted,
    rust::{
        evaluate_script, wrappers2 as api, CompileOptionsWrapper, JSEngine, MutableHandle,
        RealmOptions, SIMPLE_GLOBAL_CLASS,
    },
};
use std::{
    ffi::{CStr, CString},
    io::{self, BufRead, Read, Write},
    panic::{catch_unwind, AssertUnwindSafe},
    ptr::{self, NonNull},
};

struct Owner(JSContext);
impl Drop for Owner {
    fn drop(&mut self) {
        // All roots and Realm guards have gone out of scope.
        // SAFETY: `self.0` owns the single context created by `JS_NewContext`
        // and is dropped exactly once after every rooted handle has left scope.
        unsafe { js::JS_DestroyContext(self.0.raw_cx()) }
    }
}

// SAFETY: Registered as a JS native callback; SpiderMonkey passes a non-null
// live context and a valid `(argc, vp)` vector on the owner thread, and
// `catch_unwind` keeps Rust panics from crossing the C ABI boundary.
unsafe extern "C" fn exchange(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    // The JS frame roots the string for the duration of this callback. No
    // handles leave the owner thread, including while waiting for a command.
    // SAFETY: `raw` is non-null and live, `vp`/`argc` form a valid argument
    // vector for the call, and no borrowed JS handle survives the closure.
    catch_unwind(AssertUnwindSafe(|| unsafe {
        let mut cx = JSContext::from_ptr(NonNull::new_unchecked(raw));
        let args = CallArgs::from_vp(vp, argc);
        let event = args.get(0).get();
        if !event.is_string() {
            return false;
        }
        let text = jsstr_to_string(&cx, NonNull::new_unchecked(event.to_string()));
        println!("{text}");
        if io::stdout().flush().is_err() {
            return false;
        }
        let mut line = String::new();
        match io::stdin().lock().take(4097).read_line(&mut line) {
            Ok(1..=4096) => {}
            _ => line = "null".into(),
        }
        let command: Vec<u16> = line.encode_utf16().collect();
        api::JS_ParseJSON(
            &mut cx,
            command.as_ptr(),
            command.len() as u32,
            MutableHandle::from_raw(args.rval()),
        )
    }))
    .unwrap_or(false)
}

fn main() -> Result<(), String> {
    let _engine = JSEngine::init().map_err(|e| format!("SpiderMonkey init: {e:?}"))?;
    // SAFETY: SpiderMonkey owns this static, nul-terminated string for the
    // lifetime of the process.
    let version = unsafe { CStr::from_ptr(js::JS_GetImplementationVersion()) }.to_string_lossy();
    // SAFETY: Runs on the owning thread before any callback is registered;
    // `JS_NewContext` returns an owned pointer moved into `Owner`/`JSContext`,
    // and initializes the stack quota on that live context.
    let mut owner = unsafe {
        let raw = NonNull::new(js::JS_NewContext(128 << 20, ptr::null_mut())).ok_or("context")?;
        js::JS_SetNativeStackQuota(raw.as_ptr(), 1 << 20, 0, 0);
        Owner(JSContext::from_ptr(raw))
    };
    let cx = &mut owner.0;
    // Debugger hooks save/restore the engine's job queue around pauses.
    // SAFETY: `cx` is the live owning-thread context created above.
    unsafe {
        if !api::UseInternalJobQueues(cx) || !api::InitSelfHostedCode(cx, Default::default(), None)
        {
            return Err("initialization failed".into());
        }
    }
    let options = RealmOptions::default();
    // SAFETY: `cx` is live, `options` lives in this frame, and the created
    // global is immediately rooted by `rooted!`.
    rooted!(&in(cx) let app = unsafe {
        api::JS_NewGlobalObject(cx, &SIMPLE_GLOBAL_CLASS, ptr::null_mut(),
            OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
    });
    // SAFETY: Same live context and options as above; the result is rooted.
    rooted!(&in(cx) let inspector = unsafe {
        api::JS_NewGlobalObject(cx, &SIMPLE_GLOBAL_CLASS, ptr::null_mut(),
            OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
    });
    if inspector.get().is_null() || app.get().is_null() {
        return Err("global creation".into());
    }
    {
        let mut realm = AutoRealm::new_from_handle(cx, app.handle());
        // SAFETY: The reborrowed context is entered into the rooted application
        // realm for the duration of initialization.
        if !unsafe { api::InitRealmStandardClasses(realm.global_and_reborrow().1) } {
            return Err("target initialization".into());
        }
    }
    {
        let mut realm = AutoRealm::new_from_handle(cx, inspector.handle());
        let (global, cx) = realm.global_and_reborrow();
        rooted!(&in(cx) let mut target = app.get());
        // SAFETY: `cx` is entered into the rooted inspector realm, `target` is a
        // rooted wrapper of the app global, and `exchange` has `JSNative` ABI.
        unsafe {
            if !api::InitRealmStandardClasses(cx)
                || !api::JS_DefineDebuggerObject(cx, global)
                || !api::JS_WrapObject(cx, target.handle_mut())
                || !api::JS_DefineProperty3(cx, global, c"application".as_ptr(), target.handle(), 0)
                || api::JS_DefineFunction(cx, global, c"exchange".as_ptr(), Some(exchange), 1, 0)
                    .is_null()
            {
                return Err("debugger installation".into());
            }
        }
        rooted!(&in(cx) let mut result = UndefinedValue());
        let opts = CompileOptionsWrapper::new(cx, CString::new("inspector.js").unwrap(), 1);
        evaluate_script(
            cx,
            global,
            include_str!("debugger/inspector.js"),
            result.handle_mut(),
            opts,
        )
        .map_err(|_| "inspector execution")?;
    }
    let mut realm = AutoRealm::new_from_handle(cx, app.handle());
    let (global, cx) = realm.global_and_reborrow();
    rooted!(&in(cx) let mut result = UndefinedValue());
    let opts = CompileOptionsWrapper::new(cx, CString::new("board.js").unwrap(), 1);
    evaluate_script(
        cx,
        global,
        include_str!("debugger/target.js"),
        result.handle_mut(),
        opts,
    )
    .map_err(|_| "target execution")?;
    if !result.get().is_int32() {
        return Err("expected an integer".into());
    }
    println!(
        "{}",
        serde_json::json!({"engine":version,"returned":result.get().to_int32()})
    );
    Ok(())
}
