use std::{
    ffi::{c_char, c_void, CStr, CString},
    marker::PhantomData,
    ptr,
    rc::Rc,
};

pub type MutationCallback = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32;

unsafe extern "C" {
    fn cavetto_hermes_create_with_config(
        init_heap_mb: u32,
        max_heap_mb: u32,
        enable_eval: i32,
    ) -> *mut c_void;
    fn cavetto_hermes_destroy(handle: *mut c_void);
    fn cavetto_hermes_install_runtime_shims(
        handle: *mut c_void,
        out_error: *mut *mut c_char,
    ) -> i32;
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
    fn cavetto_hermes_debugger_eval_in_frame(
        handle: *mut c_void,
        frame_index: u32,
        expr: *const c_char,
        out_json: *mut *mut c_char,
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
    fn cavetto_hermes_pending_timers_count(handle: *mut c_void) -> usize;
    fn cavetto_hermes_drain_timers(
        handle: *mut c_void,
        max_wait_ms: u64,
        out_fired: *mut u32,
        out_error: *mut *mut c_char,
    ) -> i32;
    fn cavetto_hermes_free_string(value: *mut c_char);
}

/// Configuration for creating a Cavetto Full Hermes VM instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HermesRuntimeConfig {
    /// Initial Hermes GC heap size in MiB (`0` leaves Hermes default).
    pub init_heap_mb: u32,
    /// Maximum Hermes GC heap size in MiB (`0` leaves Hermes default).
    pub max_heap_mb: u32,
    /// Controls JS-internal `eval()` and `new Function()` (`withEnableEval`).
    /// Host-side `eval_source()` remains available via Full Hermes VM regardless of this flag.
    pub enable_eval: bool,
}

/// A thread-affine Hermes runtime with real JSI (`cavettoEmit`, `cavettoEmitBinary`,
/// `__cavettoInspectorPublish`), bidirectional event delivery, and optional `DebuggerAPI`.
pub struct HermesBridge {
    handle: *mut c_void,
    _not_send_or_sync: PhantomData<Rc<()>>,
}

impl HermesBridge {
    pub fn new() -> Result<Self, String> {
        Self::new_with_config(HermesRuntimeConfig {
            enable_eval: cfg!(feature = "scope-debug"),
            ..HermesRuntimeConfig::default()
        })
    }

    pub fn new_with_config(config: HermesRuntimeConfig) -> Result<Self, String> {
        cavetto_hermes_sys::ensure_linked();
        let handle = unsafe {
            cavetto_hermes_create_with_config(
                config.init_heap_mb,
                config.max_heap_mb,
                i32::from(config.enable_eval),
            )
        };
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

    /// Installs only base non-UI runtime globals (`console`, `setTimeout`, `clearTimeout`,
    /// `queueMicrotask`, `performance`, `cavettoVmProof`) without Scene or Capability bindings.
    pub fn install_runtime_shims(&mut self) -> Result<(), String> {
        let mut error = ptr::null_mut();
        let status = unsafe { cavetto_hermes_install_runtime_shims(self.handle, &mut error) };
        if status == 0 {
            Ok(())
        } else {
            Err(unsafe { take_string(error) })
        }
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

    pub fn pending_timers_count(&self) -> usize {
        unsafe { cavetto_hermes_pending_timers_count(self.handle) }
    }

    pub fn drain_timers(&mut self, max_wait_ms: u64) -> Result<u32, String> {
        let mut fired: u32 = 0;
        let mut error = ptr::null_mut();
        let status = unsafe {
            cavetto_hermes_drain_timers(self.handle, max_wait_ms, &mut fired, &mut error)
        };
        if status == 0 {
            Ok(fired)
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

    pub fn eval_in_frame(&self, frame_index: u32, expression: &str) -> Result<Value, String> {
        let cexpr = CString::new(expression).map_err(|e| e.to_string())?;
        let mut out = ptr::null_mut();
        let mut err = ptr::null_mut();
        let rc = unsafe {
            cavetto_hermes_debugger_eval_in_frame(
                self.raw as *mut c_void,
                frame_index,
                cexpr.as_ptr(),
                &mut out,
                &mut err,
            )
        };
        if rc == 0 {
            let s = unsafe { take_string(out) };
            serde_json::from_str(&s).map_err(|e| format!("invalid eval_in_frame JSON: {e}"))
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
        let _ = self.runtime.as_mut().expect("live Hermes runtime").drain_timers(0)?;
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
        let _ = self.runtime.as_mut().expect("live Hermes runtime").drain_timers(0)?;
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
        let _ = self.runtime.as_mut().expect("live Hermes runtime").drain_timers(0)?;
        if let Some(error) = &self.state.error {
            return Err(error.clone());
        }
        Ok(())
    }

    pub fn pending_timers_count(&self) -> usize {
        self.runtime
            .as_ref()
            .expect("live Hermes runtime")
            .pending_timers_count()
    }

    pub fn drain_timers(&mut self, max_wait_ms: u64) -> Result<u32, String> {
        let fired = self
            .runtime
            .as_mut()
            .expect("live Hermes runtime")
            .drain_timers(max_wait_ms)?;
        if let Some(error) = &self.state.error {
            return Err(error.clone());
        }
        Ok(fired)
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

/// Resource and security bounds for an isolated Cavetto Runtime eval environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalLimits {
    pub init_heap_mb: u32,
    pub max_heap_mb: u32,
    pub max_source_bytes: usize,
    /// Controls JS-internal `eval()` and `new Function()`; defaults to `false`.
    pub enable_eval: bool,
    /// Wall-clock soft deadline for synchronous `EvalWorker` requests.
    pub timeout: std::time::Duration,
}

impl Default for EvalLimits {
    fn default() -> Self {
        Self {
            init_heap_mb: 8,
            max_heap_mb: 64,
            max_source_bytes: 2 * 1024 * 1024,
            enable_eval: false,
            timeout: std::time::Duration::from_secs(5),
        }
    }
}

/// A thread-affine Full Hermes VM instance isolated from UI/Scene mutation sinks,
/// Inspector publishing, and Host Capability bindings.
pub struct EvalRuntime {
    runtime: HermesBridge,
    limits: EvalLimits,
}

impl EvalRuntime {
    pub fn new(limits: EvalLimits) -> Result<Self, String> {
        let mut runtime = HermesBridge::new_with_config(HermesRuntimeConfig {
            init_heap_mb: limits.init_heap_mb,
            max_heap_mb: limits.max_heap_mb,
            enable_eval: limits.enable_eval,
        })?;
        runtime.install_runtime_shims()?;
        Ok(Self { runtime, limits })
    }

    pub fn limits(&self) -> EvalLimits {
        self.limits
    }

    pub fn bridge(&self) -> &HermesBridge {
        &self.runtime
    }

    pub fn eval_source(&mut self, source: &[u8], source_url: &str) -> Result<String, String> {
        if source.is_empty() {
            return Err("eval_invalid_args: source cannot be empty".into());
        }
        if source.len() > self.limits.max_source_bytes {
            return Err(format!(
                "eval_limit_exceeded: source length {} exceeds max_source_bytes {}",
                source.len(),
                self.limits.max_source_bytes
            ));
        }
        self.runtime.eval_source(source, source_url)
    }

    pub fn eval_hbc(&mut self, bytecode: &[u8]) -> Result<String, String> {
        self.runtime.eval_hbc(bytecode)
    }

    pub fn call_global(&mut self, fn_name: &str, arg_json: Option<&str>) -> Result<String, String> {
        self.runtime.call_global(fn_name, arg_json)
    }

    pub fn heap_stats_json(&self) -> Result<Value, String> {
        let raw = self.runtime.heap_stats()?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())
    }

    pub fn collect_garbage_json(&mut self) -> Result<Value, String> {
        let raw = self.runtime.collect_garbage()?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())
    }
}

enum EvalCmd {
    EvalSource {
        source: Vec<u8>,
        source_url: String,
        reply: std::sync::mpsc::Sender<Result<String, String>>,
    },
    EvalHbc {
        bytecode: Vec<u8>,
        reply: std::sync::mpsc::Sender<Result<String, String>>,
    },
    CallGlobal {
        fn_name: String,
        arg_json: Option<String>,
        reply: std::sync::mpsc::Sender<Result<String, String>>,
    },
    HeapStats {
        reply: std::sync::mpsc::Sender<Result<Value, String>>,
    },
}

struct WorkerConn {
    tx: std::sync::mpsc::Sender<EvalCmd>,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// Dedicated worker-thread host for [`EvalRuntime`].
///
/// Enforces a wall-clock soft timeout per call: if synchronous JS exceeds `limits.timeout`,
/// the caller receives an explicit `eval_timeout` error immediately and the stuck worker is
/// detached and replaced on the next request.
pub struct EvalWorker {
    limits: EvalLimits,
    conn: Option<WorkerConn>,
}

impl EvalWorker {
    pub fn new(limits: EvalLimits) -> Result<Self, String> {
        let mut worker = Self { limits, conn: None };
        worker.ensure_worker()?;
        Ok(worker)
    }

    pub fn limits(&self) -> EvalLimits {
        self.limits
    }

    fn ensure_worker(&mut self) -> Result<&WorkerConn, String> {
        if self.conn.is_none() {
            let limits = self.limits;
            let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<EvalCmd>();
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
            let handle = std::thread::Builder::new()
                .name("cavetto-eval-worker".into())
                .spawn(move || {
                    let mut rt = match EvalRuntime::new(limits) {
                        Ok(rt) => {
                            let _ = ready_tx.send(Ok(()));
                            rt
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    };
                    while let Ok(cmd) = cmd_rx.recv() {
                        match cmd {
                            EvalCmd::EvalSource {
                                source,
                                source_url,
                                reply,
                            } => {
                                let _ = reply.send(rt.eval_source(&source, &source_url));
                            }
                            EvalCmd::EvalHbc { bytecode, reply } => {
                                let _ = reply.send(rt.eval_hbc(&bytecode));
                            }
                            EvalCmd::CallGlobal {
                                fn_name,
                                arg_json,
                                reply,
                            } => {
                                let _ = reply.send(rt.call_global(&fn_name, arg_json.as_deref()));
                            }
                            EvalCmd::HeapStats { reply } => {
                                let _ = reply.send(rt.heap_stats_json());
                            }
                        }
                    }
                })
                .map_err(|e| format!("failed to spawn cavetto-eval-worker: {e}"))?;

            match ready_rx.recv_timeout(limits.timeout) {
                Ok(Ok(())) => {
                    self.conn = Some(WorkerConn {
                        tx: cmd_tx,
                        handle: Some(handle),
                    });
                }
                Ok(Err(e)) => {
                    let _ = handle.join();
                    return Err(e);
                }
                Err(_) => {
                    return Err("eval_worker_init_timeout: EvalRuntime initialization exceeded timeout".into());
                }
            }
        }
        Ok(self.conn.as_ref().expect("worker initialized"))
    }

    fn send_with_timeout<T>(
        &mut self,
        build: impl FnOnce(std::sync::mpsc::Sender<Result<T, String>>) -> EvalCmd,
    ) -> Result<T, String> {
        let timeout = self.limits.timeout;
        let conn = self.ensure_worker()?;
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        if conn.tx.send(build(reply_tx)).is_err() {
            self.conn = None;
            return Err("eval_worker_disconnected: worker channel closed before dispatch".into());
        }
        match reply_rx.recv_timeout(timeout) {
            Ok(res) => res,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Abandon the stuck synchronous worker without joining so callers never hang;
                // the next request lazily spawns a fresh isolated VM.
                if let Some(mut old) = self.conn.take() {
                    drop(old.tx);
                    let _ = old.handle.take();
                }
                Err(format!(
                    "eval_timeout: execution exceeded {} ms soft deadline; worker detached",
                    timeout.as_millis()
                ))
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                self.conn = None;
                Err("eval_worker_disconnected: worker exited during execution".into())
            }
        }
    }

    pub fn eval_source(&mut self, source: &[u8], source_url: &str) -> Result<String, String> {
        if source.is_empty() {
            return Err("eval_invalid_args: source cannot be empty".into());
        }
        if source.len() > self.limits.max_source_bytes {
            return Err(format!(
                "eval_limit_exceeded: source length {} exceeds max_source_bytes {}",
                source.len(),
                self.limits.max_source_bytes
            ));
        }
        let owned = source.to_vec();
        let url = source_url.to_string();
        self.send_with_timeout(|reply| EvalCmd::EvalSource {
            source: owned,
            source_url: url,
            reply,
        })
    }

    pub fn eval_hbc(&mut self, bytecode: &[u8]) -> Result<String, String> {
        let owned = bytecode.to_vec();
        self.send_with_timeout(|reply| EvalCmd::EvalHbc {
            bytecode: owned,
            reply,
        })
    }

    pub fn call_global(&mut self, fn_name: &str, arg_json: Option<&str>) -> Result<String, String> {
        let name = fn_name.to_string();
        let arg = arg_json.map(str::to_string);
        self.send_with_timeout(|reply| EvalCmd::CallGlobal {
            fn_name: name,
            arg_json: arg,
            reply,
        })
    }

    pub fn heap_stats_json(&mut self) -> Result<Value, String> {
        self.send_with_timeout(|reply| EvalCmd::HeapStats { reply })
    }

    pub fn reset(&mut self) -> Result<(), String> {
        if let Some(mut old) = self.conn.take() {
            drop(old.tx);
            if let Some(h) = old.handle.take() {
                let _ = h.join();
            }
        }
        self.ensure_worker().map(|_| ())
    }
}

impl Drop for EvalWorker {
    fn drop(&mut self) {
        if let Some(mut conn) = self.conn.take() {
            drop(conn.tx);
            if let Some(h) = conn.handle.take() {
                let _ = h.join();
            }
        }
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

    #[test]
    fn isolated_eval_runtime_supports_eval_source_without_ui_or_capability_bindings() {
        let mut rt = EvalRuntime::new(EvalLimits::default()).unwrap();
        let out = rt
            .eval_source(
                br#"
                JSON.stringify({
                  proof: cavettoVmProof(),
                  hasConsole: typeof console === "object" && typeof console.log === "function",
                  hasPerf: typeof performance === "object" && typeof performance.now === "function",
                  hasQueueMicrotask: typeof queueMicrotask === "function",
                  hasEmit: typeof cavettoEmit !== "undefined",
                  hasEmitBinary: typeof cavettoEmitBinary !== "undefined",
                  hasRaf: typeof requestAnimationFrame !== "undefined",
                  hasInspector: typeof __cavettoInspectorPublish !== "undefined",
                  hasCapCall: typeof __cavettoCapabilityCall !== "undefined"
                });
                "#,
                "isolated-eval-check.js",
            )
            .unwrap();
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["proof"]["engine"], "native-hermes");
        assert_eq!(parsed["proof"]["vmMode"], "full");
        assert_eq!(parsed["proof"]["bytecodeVersion"], 99);
        assert_eq!(parsed["proof"]["evalSourceSupported"], true);
        assert_eq!(parsed["hasConsole"], true);
        assert_eq!(parsed["hasPerf"], true);
        assert_eq!(parsed["hasQueueMicrotask"], true);
        assert_eq!(parsed["hasEmit"], false);
        assert_eq!(parsed["hasEmitBinary"], false);
        assert_eq!(parsed["hasRaf"], false);
        assert_eq!(parsed["hasInspector"], false);
        assert_eq!(parsed["hasCapCall"], false);
    }

    #[test]
    fn eval_runtime_enforces_with_enable_eval_policy_and_source_limit() {
        let mut default_rt = EvalRuntime::new(EvalLimits {
            max_source_bytes: 128,
            enable_eval: false,
            ..EvalLimits::default()
        })
        .unwrap();
        // Host eval_source works, but JS-internal eval() is rejected by withEnableEval(false).
        let err = default_rt.eval_source(b"eval('1 + 1')", "blocked-eval.js").unwrap_err();
        assert!(!err.is_empty());

        let too_big = vec![b'a'; 256];
        let limit_err = default_rt.eval_source(&too_big, "oversized.js").unwrap_err();
        assert!(limit_err.contains("eval_limit_exceeded"));

        let mut opt_in_rt = EvalRuntime::new(EvalLimits {
            enable_eval: true,
            ..EvalLimits::default()
        })
        .unwrap();
        assert_eq!(
            opt_in_rt.eval_source(b"String(eval('2 + 3'))", "allowed-eval.js").unwrap(),
            "5"
        );
    }

    #[test]
    fn eval_worker_soft_timeout_detaches_and_recreates_worker() {
        let mut worker = EvalWorker::new(EvalLimits {
            timeout: std::time::Duration::from_millis(80),
            ..EvalLimits::default()
        })
        .unwrap();
        assert_eq!(worker.eval_source(b"String(21 * 2)", "ok.js").unwrap(), "42");
        let err = worker
            .eval_source(b"while (true) {}", "infinite-loop.js")
            .unwrap_err();
        assert!(err.contains("eval_timeout"), "unexpected error: {err}");
        // Next request runs cleanly on a newly spawned isolated worker.
        assert_eq!(
            worker.eval_source(b"String(7 * 6)", "recovered.js").unwrap(),
            "42"
        );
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

    #[cfg(feature = "scope-debug")]
    #[test]
    fn l4_paused_frame_eval_mutates_mutable_and_rejects_invalid() {
        let js = r#"
          function compute() {
            var factor = 2;
            const fixedVal = 10;
            debugger;
            return factor * fixedVal;
          }
          compute();
        "#;
        let mut rt = SceneRuntime::new().unwrap();
        rt.bridge().set_debugger_hold_mode(true);
        let ctrl = rt.debug_control_handle();

        let coord = std::thread::spawn(move || {
            struct ResumeGuard(DebugControlHandle);
            impl Drop for ResumeGuard {
                fn drop(&mut self) {
                    let _ = self.0.resume("continue");
                }
            }
            for _ in 0..100 {
                if ctrl.is_paused() {
                    let _guard = ResumeGuard(ctrl);
                    let ok_res = ctrl.eval_in_frame(0, "factor = 7").unwrap();
                    assert_eq!(ok_res["ok"], true, "mutable local edit failed: {ok_res}");
                    assert_eq!(ok_res["value"]["value"].as_f64(), Some(7.0));

                    let bad_res = ctrl.eval_in_frame(0, "fixedVal = 99").unwrap();
                    assert_eq!(bad_res["ok"], false, "const reassignment must report exception");
                    assert!(bad_res["error"].as_str().is_some_and(|s| !s.is_empty()));
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        });

        let out = rt.eval_source(js.as_bytes(), "l4-eval.js").unwrap();
        coord.join().unwrap();
        assert_eq!(out, "70");
    }

    #[test]
    fn timer_scheduler_delay_ordering_and_clear_parity() {
        let mut rt = SceneRuntime::new().unwrap();
        let js = r#"
          globalThis.__log = [];
          globalThis.__intervalTicks = 0;
          Promise.resolve().then(() => globalThis.__log.push("micro"));
          const idCancelled = setTimeout(() => globalThis.__log.push("cancelled"), 5);
          clearTimeout(idCancelled);
          const idLate = setTimeout(() => globalThis.__log.push("t-30"), 30);
          const idSoon = setTimeout(() => globalThis.__log.push("t-10"), 10);
          const idZero = setTimeout(() => globalThis.__log.push("t-0"), 0);
          const ivId = setInterval(() => {
            globalThis.__intervalTicks += 1;
            globalThis.__log.push("iv-" + globalThis.__intervalTicks);
            if (globalThis.__intervalTicks >= 2) {
              clearInterval(ivId);
            }
          }, 8);
          [idCancelled, idLate, idSoon, idZero, ivId].every((x) => typeof x === "number" && x > 0) ? "ok" : "bad";
        "#;
        let out = rt.eval_source(js.as_bytes(), "timer-parity.js").unwrap();
        assert_eq!(out, "ok");

        // Immediately after eval_source: microtask and 0ms timer ran, delayed timers (>= 8ms) must NOT have fired!
        let snap1 = rt.eval_source(b"JSON.stringify(globalThis.__log)", "check1.js").unwrap();
        assert_eq!(snap1, "[\"micro\",\"t-0\"]");
        assert!(rt.pending_timers_count() >= 3);

        // Drain up to 80ms until all scheduled timers + intervals complete
        let mut total_fired = 0;
        for _ in 0..10 {
            if rt.pending_timers_count() == 0 {
                break;
            }
            total_fired += rt.drain_timers(25).unwrap();
        }
        assert!(total_fired >= 4);
        assert_eq!(rt.pending_timers_count(), 0);

        let snap2 = rt.eval_source(b"JSON.stringify(globalThis.__log)", "check2.js").unwrap();
        let parsed: Vec<String> = serde_json::from_str(&snap2).unwrap();
        assert!(!parsed.contains(&"cancelled".to_string()));
        let pos_10 = parsed.iter().position(|s| s == "t-10").unwrap();
        let pos_30 = parsed.iter().position(|s| s == "t-30").unwrap();
        assert!(pos_10 < pos_30, "expected t-10 before t-30, got {parsed:?}");
        assert!(parsed.contains(&"iv-1".to_string()) && parsed.contains(&"iv-2".to_string()));
    }
}
