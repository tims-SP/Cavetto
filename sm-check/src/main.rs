use mozjs::{
    jsapi::{CallArgs, JSJitCompilerOption::*, OnNewGlobalHookOption, Value},
    jsval::{Int32Value, UndefinedValue},
    realm::AutoRealm,
    rooted,
    rust::{
        evaluate_script, wrappers2::*, CompileOptionsWrapper, JSEngine, RealmOptions, Runtime,
        SIMPLE_GLOBAL_CLASS,
    },
};
use std::{ptr, time::Instant};
unsafe extern "C" fn host(_: *mut mozjs::context::RawJSContext, n: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, n);
    if n != 1 || !args.get(0).get().is_int32() {
        return false;
    }
    args.rval()
        .set(Int32Value(args.get(0).get().to_int32() + 1));
    true
}
fn main() {
    let off = std::env::args().any(|a| {
        a == if cfg!(target_arch = "wasm32") {
            "--pbl-off"
        } else {
            "--no-jit"
        }
    });
    if off && !cfg!(target_arch = "wasm32") {
        unsafe { mozjs::jsapi::DisableJitBackend() }
    }
    let engine = JSEngine::init().unwrap();
    let mut rt = Runtime::new(engine.handle());
    let cx = rt.cx();
    println!("engine={} off_requested={off}", unsafe {
        std::ffi::CStr::from_ptr(mozjs::jsapi::JS_GetImplementationVersion())
            .to_str()
            .unwrap()
    });
    #[cfg(target_arch = "wasm32")]
    unsafe {
        JS_SetGlobalJitCompilerOption(cx, JSJITCOMPILER_PORTABLE_BASELINE_ENABLE, (!off) as u32);
    }
    for opt in [
        JSJITCOMPILER_ION_ENABLE,
        JSJITCOMPILER_BASELINE_ENABLE,
        JSJITCOMPILER_BASELINE_INTERPRETER_ENABLE,
        JSJITCOMPILER_PORTABLE_BASELINE_ENABLE,
    ] {
        if off && !cfg!(target_arch = "wasm32") {
            unsafe { JS_SetGlobalJitCompilerOption(cx, opt, 0) }
        }
        let mut v = 999;
        if unsafe { JS_GetGlobalJitCompilerOption(cx, opt, &mut v) } {
            println!("{opt:?}={v}");
        }
    }
    for i in 0..2 {
        let opts = RealmOptions::default();
        rooted!(&in(cx) let global=unsafe{JS_NewGlobalObject(cx,&SIMPLE_GLOBAL_CLASS,ptr::null_mut(),OnNewGlobalHookOption::FireOnNewGlobalHook,&*opts)});
        assert!(!global.get().is_null());
        let mut realm = AutoRealm::new_from_handle(cx, global.handle());
        let (g, c) = realm.global_and_reborrow();
        unsafe {
            assert!(!JS_DefineFunction(c, g, c"host".as_ptr(), Some(host), 1, 0).is_null());
        }
        rooted!(&in(c) let mut out=UndefinedValue());
        let mut run = |s: &str| {
            let opts = CompileOptionsWrapper::new(c, c"rows.js".to_owned(), 1);
            evaluate_script(c, g, s, out.handle_mut(), opts).unwrap();
            assert!(out.get().is_int32());
            out.get().to_int32()
        };
        assert_eq!(
            run("if('token' in globalThis) throw Error(); globalThis.token=41; host(token)"),
            42
        );
        println!("realm={i} callback=42");
        assert_eq!(
            run("globalThis.done=0;Promise.resolve(41).then(x=>done=host(x));done"),
            0
        );
        drop(run);
        unsafe { RunJobs(c) };
        let mut run = |s: &str| {
            let opts = CompileOptionsWrapper::new(c, c"job.js".to_owned(), 1);
            evaluate_script(c, g, s, out.handle_mut(), opts).unwrap();
            assert!(out.get().is_int32());
            out.get().to_int32()
        };
        assert_eq!(run("done"), 42);
        println!("promise=42");
        if i == 0 {
            assert_eq!(run(concat!(include_str!("../rows.js"), "\n1")), 1);
            for n in 0..11 {
                let t = Instant::now();
                let result = run("work()");
                assert_eq!(result, 50184833);
                println!("run={n} sum={result} us={}", t.elapsed().as_micros());
            }
        }
    }

    unsafe {
        let opts = RealmOptions::default();
        let hook = OnNewGlobalHookOption::FireOnNewGlobalHook;
        rooted!(&in(cx) let app=JS_NewGlobalObject(cx,&SIMPLE_GLOBAL_CLASS,ptr::null_mut(),hook,&*opts));
        rooted!(&in(cx) let dbg=JS_NewGlobalObject(cx,&SIMPLE_GLOBAL_CLASS,ptr::null_mut(),hook,&*opts));
        let mut realm = AutoRealm::new_from_handle(cx, dbg.handle());
        let (g, c) = realm.global_and_reborrow();
        assert!(JS_DefineDebuggerObject(c, g));
        rooted!(&in(c) let mut val=mozjs::jsval::ObjectValue(app.get()));
        assert!(JS_WrapValue(c, val.handle_mut()));
        assert!(JS_SetProperty(c, g, c"app".as_ptr(), val.handle()));
        let opts = CompileOptionsWrapper::new(c, c"debug.js".to_owned(), 1);
        let script = r#"let seen=0; let d=new Debugger(app);
 d.onDebuggerStatement=f=>{seen=f.environment.getVariable("x");f.environment.setVariable("x",42);};
 let r=app.eval("(function(){let x=7; debugger; return x;})()");
 seen*100+r"#;
        evaluate_script(c, g, script, val.handle_mut(), opts).unwrap();
        assert!(val.get().is_int32());
        assert_eq!(val.get().to_int32(), 742);
        println!("debugger=7->42");
    }
    unsafe {
        use mozjs::jsapi::JSGCParamKey::*;
        let before = JS_GetGCParameter(cx, JSGC_MAJOR_GC_NUMBER);
        let minor = JS_GetGCParameter(cx, JSGC_MINOR_GC_NUMBER);
        let bytes = JS_GetGCParameter(cx, JSGC_BYTES);
        let t = Instant::now();
        JS_GC(cx, mozjs::jsapi::GCReason::API);
        let us = t.elapsed().as_micros();
        let after = JS_GetGCParameter(cx, JSGC_MAJOR_GC_NUMBER);
        assert!(after > before);
        println!(
            "major={before} minor={minor} forced_gc_us={us} bytes={bytes}->{}",
            JS_GetGCParameter(cx, JSGC_BYTES)
        );
    }
    println!("closing");
    drop(rt);
    println!("runtime dropped");
    drop(engine);
    println!("engine dropped");
}
