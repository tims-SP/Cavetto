use super::spidermonkey::{self, Input, Worker};
#[cfg(feature = "devtools")]
use super::DebugControl;
use super::{
    encode_events,
    stencil::{dir_opt, StencilCache, StencilCacheStats},
    Bundle,
};
use cavetto_core::{
    execution::{Execution, SourceGeneration},
    Subject,
};
use cavetto_scene_mutation::{contract::HostEvent, Scene};
use mozjs::rust::{JSEngine, JSEngineHandle};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Identity is assigned by the host. JS never supplies an instance or generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    instance: u64,
    generation: u64,
}

pub(super) struct Host(Execution);

impl Host {
    pub(super) fn invoke(
        &self,
        capability: &str,
        action: &str,
        payload: Option<String>,
        active: bool,
    ) -> Result<serde_json::Value, String> {
        // Only project the arguments the provider needs. No application
        // supplied path, picker result, grant or caller identity is forwarded.
        let args = match (capability, action) {
            ("os.health", "probe") => serde_json::json!({}),
            ("storage.app", "get" | "set") => {
                if !active && action == "set" {
                    return Err("cannot write during staged activation".into());
                }
                let input = payload
                    .filter(|s| s.len() <= 65536)
                    .ok_or("invalid storage request")?;
                let data: serde_json::Value =
                    serde_json::from_str(&input).map_err(|_| "invalid storage JSON")?;
                let key = data["key"]
                    .as_str()
                    .filter(|k| !k.is_empty() && k.len() <= 256)
                    .ok_or("invalid key")?;
                if action == "set" {
                    serde_json::json!({"key":key,"value":data.get("value").ok_or("missing value")?})
                } else {
                    serde_json::json!({"key":key})
                }
            }
            _ => return Err("capability denied".into()),
        };
        self.0.invoke(capability, action, &args)
    }
}

struct Instance {
    target: Target,
    artifact_id: String,
    generation: SourceGeneration,
    worker: Option<Worker>,
    scene: Scene,
}

struct EngineHolder(JSEngine);

// SAFETY: SpiderMonkey JSEngine is accessed only under SHARED_ENGINE mutex for creation
// and shutdown via atexit after all Runtime/Worker JSEngineHandles have been dropped.
unsafe impl Send for EngineHolder {}

static SHARED_ENGINE: std::sync::Mutex<Option<EngineHolder>> = std::sync::Mutex::new(None);

extern "C" fn shutdown_shared_engine() {
    if let Ok(mut guard) = SHARED_ENGINE.lock() {
        drop(guard.take());
    }
}

extern "C" {
    fn atexit(func: extern "C" fn()) -> std::os::raw::c_int;
}

unsafe extern "C" fn cavetto_build_id_op(
    _build_id: *mut mozjs::jsapi::BuildIdCharVector,
) -> bool {
    true
}

fn shared_engine_handle() -> Result<JSEngineHandle, String> {
    let mut guard = SHARED_ENGINE
        .lock()
        .map_err(|_| "SpiderMonkey engine lock poisoned".to_string())?;
    if let Some(holder) = guard.as_ref() {
        return Ok(holder.0.handle());
    }
    unsafe {
        mozjs::jsapi::SetProcessBuildIdOp(Some(cavetto_build_id_op));
    }
    let engine = JSEngine::init().map_err(|e| format!("SpiderMonkey init failed: {e:?}"))?;
    let handle = engine.handle();
    *guard = Some(EngineHolder(engine));
    unsafe {
        atexit(shutdown_shared_engine);
    }
    Ok(handle)
}

pub struct Runtime {
    // Workers must join before releasing their JSEngineHandle clones.
    instances: BTreeMap<u64, Instance>,
    engine: JSEngineHandle,
    cache: Arc<StencilCache>,
    cache_stats: Arc<Mutex<StencilCacheStats>>,
    next_instance: u64,
    data_root: PathBuf,
    turn_budget: Duration,
}

impl Runtime {
    pub fn new(data_root: PathBuf, turn_budget: Duration) -> Result<Self, String> {
        if turn_budget.is_zero() {
            return Err("a nonzero execution budget is required".into());
        }
        let engine = shared_engine_handle()?;
        let version = spidermonkey::version();
        let cache = Arc::new(StencilCache::open(dir_opt(&data_root), &version)?);
        let cache_stats = Arc::new(Mutex::new(StencilCacheStats::default()));
        Ok(Self {
            instances: BTreeMap::new(),
            engine,
            cache,
            cache_stats,
            next_instance: 1,
            data_root,
            turn_budget,
        })
    }

    pub fn engine_version(&self) -> String {
        spidermonkey::version()
    }

    pub fn stencil_cache_stats(&self) -> StencilCacheStats {
        self.cache_stats.lock().unwrap().clone()
    }

    pub fn stencil_cache_path(&self, artifact_id: &str) -> PathBuf {
        self.cache.path_for(artifact_id)
    }

    /// Compile JS source to SpiderMonkey Stencil bytes without instantiating
    /// an application global or executing any target script statements (SM4).
    pub fn compile_stencil_without_execution(
        &self,
        name: &str,
        source: &str,
    ) -> Result<Vec<u8>, String> {
        if source.is_empty() || source.len() > 2 << 20 {
            return Err("invalid stencil source length".into());
        }
        let t0 = Instant::now();
        let bytes = Worker::compile_stencil_only(
            self.engine.clone(),
            name.to_string(),
            source.to_string(),
        )?;
        let elapsed_us = t0.elapsed().as_micros() as u64;
        if let Ok(mut g) = self.cache_stats.lock() {
            g.compiles += 1;
            g.last_compile_us = elapsed_us;
            g.cache_bytes = bytes.len();
        }
        Ok(bytes)
    }

    #[cfg(feature = "devtools")]
    pub fn debug_control(&self, target: Target) -> Result<DebugControl, String> {
        Ok(self
            .lookup(target)?
            .worker
            .as_ref()
            .ok_or("failed application requires reload")?
            .debug_control())
    }

    #[cfg(feature = "devtools")]
    pub fn debug_sync(&mut self, target: Target) -> Result<(), String> {
        self.turn(target, Input::DebugSync).map(|_| ())
    }

    /// One-shot host evaluation in a fresh VM. No Subject, UI, capability
    /// endpoint or inspector is installed. The worker joins on every exit.
    pub fn eval_isolated(&self, source: String) -> Result<String, String> {
        Worker::isolated(self.engine.clone(), source, self.turn_budget)
    }

    pub fn activate(&mut self, bundle: Bundle, declarations: &[&str]) -> Result<Target, String> {
        let target = Target {
            instance: self.next_instance,
            generation: 1,
        };
        self.next_instance = self
            .next_instance
            .checked_add(1)
            .ok_or("instance id exhausted")?;
        self.start(target, bundle, declarations)
    }

    /// Prepare the new generation before replacing the old one. Access is
    /// supplied afresh by the host and never inherited from the outgoing VM.
    pub fn reload(
        &mut self,
        old: Target,
        bundle: Bundle,
        declarations: &[&str],
    ) -> Result<Target, String> {
        if self.lookup(old)?.artifact_id != bundle.artifact_id {
            return Err("reload cannot change application identity".into());
        }
        let generation = old
            .generation
            .checked_add(1)
            .ok_or("generation exhausted")?;
        self.start(Target { generation, ..old }, bundle, declarations)
    }

    fn start(
        &mut self,
        target: Target,
        bundle: Bundle,
        declarations: &[&str],
    ) -> Result<Target, String> {
        let previous = self
            .instances
            .get(&target.instance)
            .map(|old| old.generation.subject());
        let (generation, endpoint) = SourceGeneration::prepare(
            &bundle.artifact_id,
            &bundle.installation,
            bundle.version,
            previous,
            self.data_root.join(format!(
                "{:x}",
                Sha256::digest(
                    format!("{}\0{}", bundle.artifact_id, bundle.installation).as_bytes()
                )
            )),
            declarations,
        )?;
        let host = Host(endpoint);
        let artifact_id = bundle.artifact_id.clone();
        let (worker, scene) = Worker::start(
            self.engine.clone(),
            bundle,
            host,
            self.turn_budget,
            Some(self.cache.clone()),
            Some(self.cache_stats.clone()),
        )?;
        self.instances.insert(
            target.instance,
            Instance {
                target,
                artifact_id,
                generation,
                worker: Some(worker),
                scene,
            },
        );
        Ok(target)
    }

    fn lookup(&self, target: Target) -> Result<&Instance, String> {
        self.instances
            .get(&target.instance)
            .filter(|app| app.target == target)
            .ok_or_else(|| "stale or closed application target".into())
    }

    pub fn subject(&self, target: Target) -> Result<&Subject, String> {
        let subject = self.lookup(target)?.generation.subject();
        subject
            .is_live()
            .then_some(subject)
            .ok_or_else(|| "retired generation".into())
    }

    pub fn generation(&self, target: Target) -> Result<&SourceGeneration, String> {
        self.subject(target)?;
        Ok(&self.lookup(target)?.generation)
    }

    pub fn scene(&self, target: Target) -> Result<&Scene, String> {
        let app = self.lookup(target)?;
        app.worker
            .as_ref()
            .ok_or("failed application requires reload")?;
        Ok(&app.scene)
    }

    /// Synchronous headless entry point. Do not block a UI thread on JS.
    pub fn dispatch(&mut self, target: Target, events: &[HostEvent]) -> Result<(), String> {
        let scene = self.scene(target)?;
        if events.is_empty() {
            return Ok(());
        }
        let payload = encode_events(scene, events)?;
        self.turn(target, Input::Events(payload)).map(|_| ())
    }

    /// Execute one benchmark step in the live standalone benchmark bundle (`__cavettoDispatchEvent`).
    pub fn dispatch_bench_step(&mut self, target: Target, event: &HostEvent) -> Result<(), String> {
        let _ = self.scene(target)?;
        if !matches!(
            event.event_type.as_str(),
            "__cavetto_bench_step" | "__cavetto_matched_init" | "__cavetto_matched_step"
        ) {
            return Err("invalid benchmark event type".into());
        }
        let payload = serde_json::to_string(&[event]).map_err(|e| e.to_string())?;
        self.turn(target, Input::Events(payload)).map(|_| ())
    }

    /// Deliver a JSON message to the installed provider's fixed entry point.
    /// The provider cannot take this route to address a peer or select a grant.
    pub fn message(
        &mut self,
        target: Target,
        data: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let [result] = self.messages([(target, data)]);
        result
    }

    /// Enqueue independent turns before waiting. A failed peer cannot prevent
    /// another worker from running. Always drain every submitted turn so the
    /// caller can safely handle errors or retire a target after this returns.
    pub fn messages<const N: usize>(
        &mut self,
        inputs: [(Target, &serde_json::Value); N],
    ) -> [Result<serde_json::Value, String>; N] {
        let mut index = 0;
        let pending = inputs.map(|(target, data)| {
            let duplicate = inputs[..index].iter().any(|(other, _)| *other == target);
            index += 1;
            if duplicate {
                return Err("duplicate target in one turn".to_string());
            }
            let start = self.send(
                target,
                Input::Call {
                    name: c"__cavettoReceive",
                    argument: data.to_string(),
                },
            )?;
            Ok((target, start))
        });
        pending.map(|pending| {
            let (target, start) = pending?;
            let reply = self.receive(target, start)?;
            serde_json::from_str(&reply).map_err(|e| e.to_string())
        })
    }

    /// Only an authorized Dev Runtime may admit code into this live target.
    #[cfg(feature = "devtools")]
    pub fn dev_eval(
        &mut self,
        target: Target,
        source: String,
        url: &str,
    ) -> Result<String, String> {
        let url = std::ffi::CString::new(url).map_err(|e| e.to_string())?;
        self.turn(target, Input::Evaluate { source, url })
    }

    #[cfg(feature = "devtools")]
    pub fn dev_call(
        &mut self,
        target: Target,
        name: &'static std::ffi::CStr,
        argument: serde_json::Value,
    ) -> Result<String, String> {
        self.turn(
            target,
            Input::Call {
                name,
                argument: argument.to_string(),
            },
        )
    }

    fn turn(&mut self, target: Target, payload: Input) -> Result<String, String> {
        let start = self.send(target, payload)?;
        self.receive(target, start)
    }

    fn send(&mut self, target: Target, payload: Input) -> Result<Instant, String> {
        let app = self
            .instances
            .get_mut(&target.instance)
            .filter(|a| a.target == target)
            .ok_or("stale or closed application target")?;
        // Transfer ownership for the turn instead of copying an entire Scene.
        let worker = app
            .worker
            .as_ref()
            .ok_or("failed application requires reload")?;
        let result = worker.send(std::mem::take(&mut app.scene), payload);
        if result.is_err() {
            app.generation.retire();
            app.worker.take();
        }
        result
    }

    fn receive(&mut self, target: Target, start: Instant) -> Result<String, String> {
        // Private send/receive pairs run under the same exclusive Runtime borrow.
        let app = self.instances.get_mut(&target.instance).unwrap();
        let worker = app.worker.as_ref().unwrap();
        match worker.receive(start) {
            Ok(completed) => {
                app.scene = completed.scene;
                completed.value
            }
            Err(error) => {
                // A thrown handler may already have changed JS state. Never
                // keep delivering events to a diverged VM and Scene.
                // Retain the identity only, so the host can recover via reload.
                app.generation.retire();
                app.worker.take();
                Err(error)
            }
        }
    }

    pub fn close(&mut self, target: Target) -> Result<(), String> {
        self.lookup(target)?;
        self.instances.remove(&target.instance);
        Ok(())
    }
}
