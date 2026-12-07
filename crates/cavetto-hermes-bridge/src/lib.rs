use std::{
    ffi::{c_char, c_void, CStr, CString},
    marker::PhantomData,
    ptr,
    rc::Rc,
};

pub type MutationCallback = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32;

unsafe extern "C" {
    fn cavetto_hermes_create() -> *mut c_void;
    fn cavetto_hermes_destroy(handle: *mut c_void);
    fn cavetto_hermes_install_mutation_sink(
        handle: *mut c_void,
        callback: MutationCallback,
        user_data: *mut c_void,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_install_inspector_bridge(
        handle: *mut c_void,
        callback: MutationCallback,
        user_data: *mut c_void,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_eval_hbc(
        handle: *mut c_void,
        data: *const u8,
        length: usize,
        out_value: *mut *mut c_char,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_eval_source(
        handle: *mut c_void,
        data: *const u8,
        length: usize,
        source_url: *const c_char,
        out_value: *mut *mut c_char,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_dispatch_event(
        handle: *mut c_void,
        json_bytes: *const u8,
        length: usize,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_debugger_is_supported() -> i32;
    fn cavetto_hermes_debugger_set_mode(handle: *mut c_void, hold_on_pause: i32);
    fn cavetto_hermes_debugger_is_paused(handle: *mut c_void) -> i32;
    fn cavetto_hermes_debugger_take_last_pause(handle: *mut c_void, out_json: *mut *mut c_char) -> i32;
    fn cavetto_hermes_debugger_trigger_async_pause(handle: *mut c_void) -> i32;
    fn cavetto_hermes_debugger_set_breakpoint(
        handle: *mut c_void,
        file: *const c_char,
        line: u32,
        out_id: *mut u64,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_debugger_resume(
        handle: *mut c_void,
        action: *const c_char,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_call_global(
        handle: *mut c_void,
        fn_name: *const c_char,
        arg_json: *const c_char,
        out_value: *mut *mut c_char,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_heap_stats(
        handle: *mut c_void,
        out_json: *mut *mut c_char,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_collect_garbage(
        handle: *mut c_void,
        out_json: *mut *mut c_char,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_free_string(value: *mut c_char);
}

/// A thread-affine Hermes runtime with real JSI (`cavettoEmit`, `cavettoEmitBinary`,
/// `__cavettoInspectorPublish`), bidirectional event delivery, and optional `DebuggerAPI`.
pub struct HermesBridge {
    handle: *mut c_void,
    _not_send_or_sync: PhantomData<Rc<()>>,
}

impl HermesBridge {
    pub fn new() -> Result<Self, String> {
        hermes_lean_sys::ensure_linked();
        let handle = unsafe { cavetto_hermes_create() };
        if handle.is_null() {
            return Err("could not create the pinned Hermes runtime".into());
        }
        Ok(Self {
            handle,
            _not_send_or_sync: PhantomData,
        })
    }

    pub fn raw_handle(&self) -> *mut c_void {
        self.handle
    }

    pub fn install_mutation_sink(
        &mut self,
        callback: MutationCallback,
        user_data: *mut c_void,
    ) -> Result<(), String> {
        let mut error = ptr::null_mut();
        let status = unsafe {
            cavetto_hermes_install_mutation_sink(self.handle, callback, user_data, &mut error)
        };
        if status == 0 {
            Ok(())
        } else {
            Err(unsafe { take_string(error) })
        }
    }

    pub fn install_inspector_bridge(
        &mut self,
        callback: MutationCallback,
        user_data: *mut c_void,
    ) -> Result<(), String> {
        let mut error = ptr::null_mut();
        let status = unsafe {
            cavetto_hermes_install_inspector_bridge(self.handle, callback, user_data, &mut error)
        };
        if status == 0 {
            Ok(())
        } else {
            Err(unsafe { take_string(error) })
        }
    }

    pub fn eval_hbc(&mut self, bytecode: &[u8]) -> Result<String, String> {
        let mut value = ptr::null_mut();
        let mut error = ptr::null_mut();
        let status = unsafe {
            cavetto_hermes_eval_hbc(
                self.handle,
                bytecode.as_ptr(),
                bytecode.len(),
                &mut value,
                &mut error,
            )
        };
        if status == 0 {
            Ok(unsafe { take_string(value) })
        } else {
            Err(unsafe { take_string(error) })
        }
    }

    pub fn eval_source(&mut self, source: &[u8], source_url: &str) -> Result<String, String> {
        let curl = CString::new(source_url).map_err(|e| e.to_string())?;
        let mut value = ptr::null_mut();
        let mut error = ptr::null_mut();
        let status = unsafe {
            cavetto_hermes_eval_source(
                self.handle,
                source.as_ptr(),
                source.len(),
                curl.as_ptr(),
                &mut value,
                &mut error,
            )
        };
        if status == 0 {
            Ok(unsafe { take_string(value) })
        } else {
            Err(unsafe { take_string(error) })
        }
    }

    pub fn dispatch_event(&mut self, json_bytes: &[u8]) -> Result<(), String> {
        let mut error = ptr::null_mut();
        let status = unsafe {
            cavetto_hermes_dispatch_event(self.handle, json_bytes.as_ptr(), json_bytes.len(), &mut error)
        };
        if status == 0 {
            Ok(())
        } else {
            Err(unsafe { take_string(error) })
        }
    }

    pub fn debugger_is_supported() -> bool {
        unsafe { cavetto_hermes_debugger_is_supported() != 0 }
    }

    pub fn set_debugger_hold_mode(&self, hold: bool) {
        unsafe { cavetto_hermes_debugger_set_mode(self.handle, i32::from(hold)) };
    }

    pub fn is_paused(&self) -> bool {
        unsafe { cavetto_hermes_debugger_is_paused(self.handle) != 0 }
    }

    pub fn take_last_pause_json(&self) -> Option<String> {
        let mut out = ptr::null_mut();
        let rc = unsafe { cavetto_hermes_debugger_take_last_pause(self.handle, &mut out) };
        let s = unsafe { take_string(out) };
        if rc == 0 && !s.is_empty() {
            Some(s)
        } else {
            None
        }
    }

    pub fn set_breakpoint(&self, file: &str, line: u32) -> Result<u64, String> {
        let cfile = CString::new(file).map_err(|e| e.to_string())?;
        let mut bp_id = 0u64;
        let mut err = ptr::null_mut();
        let rc = unsafe {
            cavetto_hermes_debugger_set_breakpoint(
                self.handle,
                cfile.as_ptr(),
                line,
                &mut bp_id,
                &mut err,
            )
        };
        if rc == 0 {
            Ok(bp_id)
        } else {
            Err(unsafe { take_string(err) })
        }
    }

    pub fn trigger_async_pause(&self) -> bool {
        unsafe { cavetto_hermes_debugger_trigger_async_pause(self.handle) == 0 }
    }

    pub fn debugger_resume(&self, action: &str) -> Result<(), String> {
        let cact = CString::new(action).map_err(|e| e.to_string())?;
        let mut err = ptr::null_mut();
        let rc = unsafe { cavetto_hermes_debugger_resume(self.handle, cact.as_ptr(), &mut err) };
        if rc == 0 {
            Ok(())
        } else {
            Err(unsafe { take_string(err) })
        }
    }

    pub fn call_global(&mut self, fn_name: &str, arg_json: Option<&str>) -> Result<String, String> {
        let cfn = CString::new(fn_name).map_err(|e| e.to_string())?;
        let carg = arg_json.map(CString::new).transpose().map_err(|e| e.to_string())?;
        let mut out_val = ptr::null_mut();
        let mut out_err = ptr::null_mut();
        let rc = unsafe {
            cavetto_hermes_call_global(
                self.handle,
                cfn.as_ptr(),
                carg.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
                &mut out_val,
                &mut out_err,
            )
        };
        if rc == 0 {
            Ok(unsafe { take_string(out_val) })
        } else {
            Err(unsafe { take_string(out_err) })
        }
    }

    pub fn heap_stats(&self) -> Result<String, String> {
        let mut out_json = ptr::null_mut();
        let mut out_err = ptr::null_mut();
        let rc = unsafe { cavetto_hermes_heap_stats(self.handle, &mut out_json, &mut out_err) };
        if rc == 0 {
            Ok(unsafe { take_string(out_json) })
        } else {
            Err(unsafe { take_string(out_err) })
        }
    }

    pub fn collect_garbage(&mut self) -> Result<String, String> {
        let mut out_json = ptr::null_mut();
        let mut out_err = ptr::null_mut();
        let rc = unsafe { cavetto_hermes_collect_garbage(self.handle, &mut out_json, &mut out_err) };
        if rc == 0 {
            Ok(unsafe { take_string(out_json) })
        } else {
            Err(unsafe { take_string(out_err) })
        }
    }
}

/// Thread-safe handle for signaling pause/step/continue from the runtime control thread
/// while the JS runtime thread is blocked inside Hermes `didPause`.
#[derive(Clone, Copy)]
pub struct DebugControlHandle {
    raw: usize,
}

unsafe impl Send for DebugControlHandle {}
unsafe impl Sync for DebugControlHandle {}

impl DebugControlHandle {
    pub fn is_paused(&self) -> bool {
        unsafe { cavetto_hermes_debugger_is_paused(self.raw as *mut c_void) != 0 }
    }

    pub fn take_last_pause_json(&self) -> Option<Value> {
        let mut out = ptr::null_mut();
        let rc = unsafe { cavetto_hermes_debugger_take_last_pause(self.raw as *mut c_void, &mut out) };
        let s = unsafe { take_string(out) };
        if rc == 0 && !s.is_empty() {
            serde_json::from_str(&s).ok()
        } else {
            None
        }
    }

    pub fn trigger_async_pause(&self) -> bool {
        unsafe { cavetto_hermes_debugger_trigger_async_pause(self.raw as *mut c_void) == 0 }
    }

    pub fn resume(&self, action: &str) -> Result<(), String> {
        let cact = CString::new(action).map_err(|e| e.to_string())?;
        let mut err = ptr::null_mut();
        let rc = unsafe {
            cavetto_hermes_debugger_resume(self.raw as *mut c_void, cact.as_ptr(), &mut err)
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(unsafe { take_string(err) })
        }
    }
}

impl Drop for HermesBridge {
    fn drop(&mut self) {
        unsafe { cavetto_hermes_destroy(self.handle) };
    }
}

unsafe fn take_string(value: *mut c_char) -> String {
    if value.is_null() {
        return String::new();
    }
    let result = CStr::from_ptr(value).to_string_lossy().into_owned();
    cavetto_hermes_free_string(value);
    result
}

pub use cavetto_scene_mutation::{self, matched_control_batch, matched_control_init, Mutation, Scene};
use serde_json::Value;
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    time::Instant,
};

pub const ENGINE_DIGEST: &str = env!("HERMES_ENGINE_DIGEST");
pub const BYTECODE_VERSION: &str = env!("HERMES_BYTECODE_VERSION");
pub const HERMESC_PATH: &str = env!("HERMESC_PATH");

#[derive(Clone, Copy, Debug)]
pub struct PendingTiming {
    pub t0_jsi_entry: Instant,
    pub t1_scene_commit: Instant,
    pub apply_us: u64,
}

#[derive(Default)]
struct MutationState {
    scene: Scene,
    batches: usize,
    error: Option<String>,
    pending_timing: Option<PendingTiming>,
    inspector_updates: Vec<(String, Value)>,
}

unsafe extern "C" fn apply_mutation_batch(
    user_data: *mut c_void,
    payload: *const u8,
    length: usize,
) -> i32 {
    if user_data.is_null() || payload.is_null() {
        return 1;
    }
    let t0_jsi_entry = Instant::now();
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let state = &mut *(user_data as *mut MutationState);
        let bytes = std::slice::from_raw_parts(payload, length);
        let parsed: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        let batch = parsed
            .as_array()
            .ok_or_else(|| "mutation payload must be an array".to_string())?;
        state.scene.apply_batch(batch)?;
        state.batches += 1;
        let t1_scene_commit = Instant::now();
        let apply_us = t1_scene_commit.duration_since(t0_jsi_entry).as_micros() as u64;
        state.pending_timing = Some(PendingTiming {
            t0_jsi_entry,
            t1_scene_commit,
            apply_us,
        });
        Ok::<(), String>(())
    }));
    match outcome {
        Ok(Ok(())) => 0,
        Ok(Err(error)) => {
            (*(user_data as *mut MutationState)).error = Some(error);
            1
        }
        Err(_) => {
            (*(user_data as *mut MutationState)).error =
                Some("Rust mutation callback panicked".into());
            2
        }
    }
}

unsafe extern "C" fn apply_inspector_publish(
    user_data: *mut c_void,
    payload: *const u8,
    length: usize,
) -> i32 {
    if user_data.is_null() || payload.is_null() {
        return 1;
    }
    let state = &mut *(user_data as *mut MutationState);
    let bytes = std::slice::from_raw_parts(payload, length);
    if let Ok(parsed) = serde_json::from_slice::<Value>(bytes) {
        if let Some(m) = parsed.get("module").and_then(Value::as_str) {
            let v = parsed.get("value").cloned().unwrap_or(Value::Null);
            state.inspector_updates.push((m.to_string(), v));
        }
    }
    0
}

/// One thread-affine Hermes VM and the Rust scene receiving its live JSI batches.
pub struct SceneRuntime {
    runtime: Option<HermesBridge>,
    state: Box<MutationState>,
}

impl SceneRuntime {
    pub fn new() -> Result<Self, String> {
        let mut state = Box::<MutationState>::default();
        let mut runtime = HermesBridge::new()?;
        let ptr = (&mut *state as *mut MutationState).cast::<c_void>();
        runtime.install_mutation_sink(apply_mutation_batch, ptr)?;
        runtime.install_inspector_bridge(apply_inspector_publish, ptr)?;
        Ok(Self {
            runtime: Some(runtime),
            state,
        })
    }

    pub fn eval_hbc(&mut self, bytecode: &[u8]) -> Result<String, String> {
        let result = self
            .runtime
            .as_mut()
            .expect("live Hermes runtime")
            .eval_hbc(bytecode)?;
        if let Some(error) = &self.state.error {
            return Err(error.clone());
        }
        Ok(result)
    }

    pub fn eval_source(&mut self, source: &[u8], source_url: &str) -> Result<String, String> {
        let result = self
            .runtime
            .as_mut()
            .expect("live Hermes runtime")
            .eval_source(source, source_url)?;
        if let Some(error) = &self.state.error {
            return Err(error.clone());
        }
        Ok(result)
    }

    pub fn dispatch_host_events(&mut self, events_json: &[u8]) -> Result<(), String> {
        self.runtime
            .as_mut()
            .expect("live Hermes runtime")
            .dispatch_event(events_json)?;
        if let Some(error) = &self.state.error {
            return Err(error.clone());
        }
        Ok(())
    }

    pub fn eval_hbc_timed(&mut self, bytecode: &[u8]) -> Result<(u64, Option<PendingTiming>), String> {
        self.state.pending_timing = None;
        let eval_start = Instant::now();
        let _ = self.eval_hbc(bytecode)?;
        let eval_total_us = eval_start.elapsed().as_micros() as u64;
        let pending = self.state.pending_timing.take();
        Ok((eval_total_us, pending))
    }

    pub fn snapshot(&self) -> Result<Value, String> {
        if let Some(error) = &self.state.error {
            return Err(error.clone());
        }
        self.state.scene.snapshot()
    }

    pub fn scene(&self) -> &Scene {
        &self.state.scene
    }

    pub fn take_inspector_updates(&mut self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.state.inspector_updates)
    }

    pub fn debug_control_handle(&self) -> DebugControlHandle {
        DebugControlHandle {
            raw: self.runtime.as_ref().expect("live Hermes runtime").raw_handle() as usize,
        }
    }

    pub fn bridge(&self) -> &HermesBridge {
        self.runtime.as_ref().expect("live Hermes runtime")
    }

    pub fn call_global(&mut self, fn_name: &str, arg_json: Option<&str>) -> Result<String, String> {
        let res = self
            .runtime
            .as_mut()
            .expect("live Hermes runtime")
            .call_global(fn_name, arg_json)?;
        if let Some(error) = &self.state.error {
            return Err(error.clone());
        }
        Ok(res)
    }

    pub fn heap_stats_json(&self) -> Result<Value, String> {
        let raw = self
            .runtime
            .as_ref()
            .expect("live Hermes runtime")
            .heap_stats()?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())
    }

    pub fn collect_garbage_json(&mut self) -> Result<Value, String> {
        let raw = self
            .runtime
            .as_mut()
            .expect("live Hermes runtime")
            .collect_garbage()?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())
    }

    pub fn batches_count(&self) -> usize {
        self.state.batches
    }

    pub fn take_pending_timing(&mut self) -> Option<PendingTiming> {
        self.state.pending_timing.take()
    }
    pub fn take_pending_at(&mut self) -> Option<Instant> {
        self.state.pending_timing.take().map(|t| t.t0_jsi_entry)
    }
    pub fn batches(&self) -> usize {
        self.state.batches
    }
    pub fn operations(&self) -> usize {
        self.state.scene.operations()
    }
    pub fn node_count(&self) -> usize {
        self.state.scene.node_count()
    }
}

impl Drop for SceneRuntime {
    fn drop(&mut self) {
        drop(self.runtime.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn compile_js(js_source: &str, debug_info: bool) -> Vec<u8> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("cavetto-hermes-test-{}-{n}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let js_path = dir.join("input.js");
        let hbc_path = dir.join("output.hbc");
        std::fs::write(&js_path, js_source).unwrap();
        let mut cmd = Command::new(HERMESC_PATH);
        cmd.arg("-Xes6-block-scoping");
        if debug_info {
            cmd.args(["-Og", "-Xg3"]);
        } else {
            cmd.arg("-O");
        }
        let status = cmd
            .arg("-emit-binary")
            .arg("-out")
            .arg(&hbc_path)
            .arg(&js_path)
            .status()
            .expect("spawn hermesc");
        assert!(status.success(), "hermesc failed");
        std::fs::read(hbc_path).unwrap()
    }

    #[test]
    fn binary_jsi_and_bidirectional_event_dispatch_work() {
        let js = r#"
          var clicked = 0;
          globalThis.__cavettoDispatchEvent = function(ev) {
            if (ev && ev[0] && ev[0].publicId === "btn-1") {
              clicked += 1;
              var txt = '[["text", 2, "Clicks: ' + clicked + '"]]';
              var buf = new ArrayBuffer(txt.length);
              var view = new Uint8Array(buf);
              for (var i = 0; i < txt.length; i++) view[i] = txt.charCodeAt(i);
              cavettoEmitBinary(buf);
            }
          };
          cavettoEmit(JSON.stringify([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "text", "", "Clicks: 0"],
            ["insert", 1, 2, null]
          ]));
          "mounted";
        "#;
        let hbc = compile_js(js, false);
        let mut rt = SceneRuntime::new().unwrap();
        assert_eq!(rt.eval_hbc(&hbc).unwrap(), "mounted");
        rt.dispatch_host_events(br#"[{"publicId":"btn-1","eventType":"click"}]"#)
            .unwrap();
        assert_eq!(rt.scene().text_content(2), "Clicks: 1");
    }

    #[cfg(feature = "scope-debug")]
    #[test]
    fn d0_hermes_debugger_captures_locals_blocks_shadows_closures_and_resumes() {
        assert!(HermesBridge::debugger_is_supported(), "scope-debug requires debug Hermes build");
        let fixture = include_str!("../../../tests/fixtures/scope-probe.js");
        let mut rt = SceneRuntime::new().unwrap();
        rt.bridge().set_debugger_hold_mode(false);
        rt.eval_source(fixture.as_bytes(), "tests/fixtures/scope-probe.js")
            .unwrap();
        let pause_json = rt
            .bridge()
            .take_last_pause_json()
            .expect("debugger observer must capture ProgramState on `debugger;` statement");
        let parsed: Value = serde_json::from_str(&pause_json).unwrap();
        assert_eq!(parsed["reason"], "debugger_statement");

        let frames = parsed["frames"].as_array().unwrap();
        assert!(!frames.is_empty());
        // Flatten visible variables across frames/scopes to verify locals, blocks, closures, shadows, undefined
        let mut vars = std::collections::BTreeMap::new();
        for f in frames {
            for s in f["scopes"].as_array().unwrap() {
                for v in s["variables"].as_array().unwrap() {
                    let name = v["name"].as_str().unwrap().to_string();
                    vars.entry(name).or_insert_with(|| v["value"].clone());
                }
            }
        }
        assert_eq!(vars["blockLocal"]["value"], 7.0);
        assert_eq!(vars["innerNested"]["value"], 47.0);
        assert_eq!(vars["shadowed"]["value"], "inner-shadow");
        assert_eq!(vars["capturedVar"]["value"], 40.0);
        assert_eq!(vars["explicitUndef"]["kind"], "undefined");

        // Verify resumed execution finished `createCounter(4)` -> 48 cleanly!
        assert_eq!(
            rt.eval_source(b"globalThis.__D0_PROBE_RESULT__;", "probe-check.js")
                .unwrap(),
            "48"
        );
    }

    #[cfg(feature = "scope-debug")]
    #[test]
    fn d8_interactive_pause_step_over_and_continue_on_worker_thread() {
        let js = r#"
          function work() {
            var a = 10;
            debugger;
            var b = a + 5;
            return b;
          }
          work();
        "#;
        let mut rt = SceneRuntime::new().unwrap();
        rt.bridge().set_debugger_hold_mode(true);
        let ctrl = rt.debug_control_handle();

        let coord = std::thread::spawn(move || {
            for _ in 0..100 {
                if ctrl.is_paused() {
                    let snap = ctrl.take_last_pause_json().unwrap();
                    assert_eq!(snap["reason"], "debugger_statement");
                    ctrl.resume("step_over").unwrap();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            for _ in 0..100 {
                if ctrl.is_paused() {
                    ctrl.resume("continue").unwrap();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        });

        let out = rt.eval_source(js.as_bytes(), "d8-worker.js").unwrap();
        coord.join().unwrap();
        assert_eq!(out, "15");
    }
}
