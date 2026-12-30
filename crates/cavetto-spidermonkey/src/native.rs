#[cfg(feature = "node-compat")]
use super::node_server::{NodeServer, LISTEN_CAPABILITY, UNIX_LISTEN};
#[cfg(feature = "node-compat")]
use super::node_tasks::{NodeTasks, DNS_CAPABILITY, FS_CAPABILITY};
mod admission;
pub(crate) use admission::Delivery;
mod picker;
mod worker_limits;
use super::spidermonkey::{self, Input, Worker};
#[cfg(feature = "devtools")]
use super::DebugControl;
use super::{
    encode_events,
    stencil::{dir_opt, StencilCache, StencilCacheStats},
    Bundle,
};
#[cfg(feature = "node-compat")]
use super::{
    node_host::{NodeConfig, NodeHost, NodeObserver},
    node_io::{udp_scope, NodeIo, PROCESS_CAPABILITY, TCP_CAPABILITY, UDP_CAPABILITY},
};
#[cfg(feature = "node-compat")]
use cavetto_capability_gateway::{
    network::{HttpEvidence, HttpScope},
    CapabilityDescriptor, CapabilitySupport, GrantScope, CAP_NET_HTTP,
};
use cavetto_core::{
    execution::{Execution, SourceGeneration},
    storage::StorageSpaces,
    Subject,
};
use cavetto_scene_mutation::{contract::HostEvent, Scene};
use mozjs::rust::{JSEngine, JSEngineHandle};
pub use picker::PickerRequest;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

// Storage providers tag only data/I/O failures after normal admission. Never
// infer permission from an OS error kind, or forward private store diagnostics.
pub(super) fn capability_response(
    capability: &str,
    result: Result<serde_json::Value, String>,
) -> serde_json::Value {
    match result {
        Ok(reply) => reply,
        Err(error) if capability == "storage.app" && error.starts_with("STORAGE_ERROR:") => {
            serde_json::json!({"status":"error", "code":"STORAGE_ERROR"})
        }
        Err(error) => serde_json::json!({"status":"denied", "error":error}),
    }
}

/// Identity is assigned by the host. JS never supplies an instance or generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    instance: u64,
    generation: u64,
}

/// Consumption and committed Scene revision from one completed application turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputDispatchReceipt {
    /// The JavaScript dispatch entry explicitly reported that a listener ran.
    pub consumed: bool,
    /// The logical Scene revision after this turn and its pending jobs committed.
    pub scene_revision: u64,
}

pub(super) struct Host {
    pub(super) gc_heap_bytes: u32,
    execution: Execution,
    pub(super) confirmed_install: bool,
    pub(super) delivery: std::cell::Cell<Option<Box<Delivery>>>,
    #[cfg(feature = "node-compat")]
    pub(super) node: Option<std::cell::RefCell<NodeHost>>,
}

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
            ("clipboard", "read" | "write") => {
                return Ok(self.clipboard(action, payload, active));
            }
            ("notifications", "send") => {
                return Ok(self.send_notification(payload.as_deref(), active));
            }
            ("storage.app", "get" | "set") => {
                if !active && action == "set" {
                    return Err("cannot write during staged activation".into());
                }
                super::project_storage_request(action, payload.as_deref())?
            }
            _ => return Err("capability denied".into()),
        };
        self.execution.invoke(capability, action, &args)
    }

    fn clipboard(&self, action: &str, payload: Option<String>, active: bool) -> serde_json::Value {
        use serde_json::json;

        if !active || !self.confirmed_install {
            return json!({"status": "denied"});
        }
        let args = match (action, payload) {
            ("read", None) => json!({}),
            ("write", Some(text)) if !text.contains('\0') => json!({"text": text}),
            _ => return json!({"status": "invalid"}),
        };
        // The signed app only requests system text. Do not report the
        // headless provider's private buffer as a successful system transfer.
        match self.execution.invoke("clipboard", action, &args) {
            Ok(reply) if reply.get("backend").is_some() => json!({"status": "unsupported"}),
            Ok(reply) => reply,
            Err(error) if error.starts_with("UNSUPPORTED_CAPABILITY:") => {
                json!({"status": "unsupported"})
            }
            Err(error)
                if error.starts_with("clipboard ") || error.starts_with("system clipboard ") =>
            {
                json!({"status": "unavailable"})
            }
            Err(_) => json!({"status": "denied"}),
        }
    }

    fn send_notification(&self, payload: Option<&str>, active: bool) -> serde_json::Value {
        use serde_json::{json, Value};

        // A trial or developer VM cannot use grants belonging to an installation.
        if !active || !self.confirmed_install {
            return json!({"status": "denied"});
        }
        // Leave room for JSON escapes. The provider enforces the decoded UTF-8 limits.
        let Some(args) = payload
            .filter(|text| text.len() <= 32 * 1024)
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .filter(|value| {
                value.as_object().is_some_and(|fields| {
                    fields
                        .keys()
                        .all(|key| matches!(key.as_str(), "title" | "body"))
                })
            })
        else {
            return json!({"status": "invalid"});
        };
        // Return a fixed status to JS, never diagnostics or the submitted text.
        let status = match self.execution.invoke("notifications", "send", &args) {
            Ok(reply) => return reply,
            Err(error) if error.starts_with("RATE_LIMITED:") => "rate_limited",
            Err(error) if error.contains("UNSUPPORTED_CAPABILITY:") => "unsupported",
            Err(error) if error.starts_with("invalid notification") => "invalid",
            Err(error) if error == "notification delivery unconfirmed" => "unconfirmed",
            Err(_) => "denied",
        };
        json!({"status": status})
    }
}

// Installed applications already supply their verified storage directory.
// Standalone VMs keep the legacy storage base and its node-files subdirectory.
#[derive(Clone)]
enum AppStorage {
    Standalone(PathBuf),
    Installed(PathBuf),
    Signed(PathBuf, Arc<cavetto_core::app::InstalledApp>),
}

impl AppStorage {
    fn directory(&self) -> &std::path::Path {
        match self {
            Self::Standalone(path) | Self::Installed(path) | Self::Signed(path, _) => path,
        }
    }

    #[cfg(feature = "node-compat")]
    fn sandbox(&self) -> &std::path::Path {
        match self {
            Self::Standalone(path) => path,
            Self::Installed(storage) | Self::Signed(storage, _) => {
                storage.parent().expect("installed storage has a sandbox")
            }
        }
    }
}

/// Latest inspector values keyed by module for one application turn.
#[cfg(feature = "devtools")]
pub type InspectorUpdates = Vec<(String, serde_json::Value)>;

/// Exclusive host access to one generation's serial message stream.
/// A port can move to a scoped host thread. JS stays on its existing worker.
pub struct MessagePort<'a>(&'a mut Instance);

impl MessagePort<'_> {
    /// Run the debugger checkpoint on this generation only.
    ///
    /// # Errors
    /// Returns the worker's execution or transport error.
    #[cfg(feature = "devtools")]
    pub fn debug_sync(&mut self) -> Result<(), String> {
        let start = self.0.send(Input::DebugSync)?;
        self.0.receive(start).map(|_| ())
    }

    /// Last completed scene, including any mutations from a drain.
    pub fn scene(&self) -> &Scene {
        &self.0.scene
    }

    /// Send one message and wait for this target only, off the UI thread.
    ///
    /// # Errors
    /// Returns the same execution and reply errors as [`Runtime::message`].
    pub fn message(&mut self, data: &serde_json::Value) -> Result<serde_json::Value, String> {
        let queued = self.0.send_message(data, None)?;
        self.0.receive_message(queued)
    }

    /// Dispatch input for this generation's painted snapshot off the UI thread.
    ///
    /// # Errors
    /// Rejects stale snapshots, invalid listeners and failed worker turns.
    pub fn dispatch(&mut self, origin: &Scene, events: &[HostEvent]) -> Result<&Scene, String> {
        if !self.0.generation.subject().is_live() {
            return Err("retired generation".into());
        }
        if !self.0.scene.same_snapshot(origin) {
            return Err("stale input snapshot".into());
        }
        self.0.dispatch(events)?;
        Ok(&self.0.scene)
    }
}

struct Instance {
    target: Target,
    artifact_id: String,
    generation: SourceGeneration,
    worker: Option<Worker>,
    thread_cpu: Option<Duration>,
    scene: Scene,
    sandbox_dir: AppStorage,
    #[cfg(feature = "node-compat")]
    node_observer: Option<NodeObserver>,
    #[cfg(feature = "node-compat")]
    exit_code: Option<i32>,
}

#[cfg(feature = "node-compat")]
impl Instance {
    // Retain the final scene and status for the host until close/reload.
    // Joining this one worker drops its NodeHost and all owned resources.
    fn finish_exit(&mut self, code: i32) {
        self.exit_code = Some(code);
        self.generation.retire();
        self.worker.take();
    }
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

// Prepare the ASCII identifier outside the FFI callback, before engine startup.
static STENCIL_BUILD_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();

unsafe extern "C" fn cavetto_build_id_op(build_id: *mut mozjs::jsapi::BuildIdCharVector) -> bool {
    let Some(id) = STENCIL_BUILD_ID.get() else {
        return false;
    };
    // SAFETY: SpiderMonkey supplies a writable vector for this callback.
    // SetBuildId copies the static ASCII bytes and reports allocation failure.
    unsafe { mozjs::glue::SetBuildId(build_id, id.as_ptr().cast(), id.len()) }
}

fn shared_engine_handle() -> Result<JSEngineHandle, String> {
    let mut guard = SHARED_ENGINE
        .lock()
        .map_err(|_| "SpiderMonkey engine lock poisoned".to_string())?;
    if let Some(holder) = guard.as_ref() {
        return Ok(holder.0.handle());
    }
    STENCIL_BUILD_ID
        .get_or_init(|| format!("{:x}", super::stencil::engine_tag(&spidermonkey::version())));
    // SAFETY: The shared engine mutex guarantees this process-global callback is
    // installed once before `JSEngine::init`, and `cavetto_build_id_op` matches
    // the C ABI and uses the initialized, process-lifetime identifier.
    unsafe {
        mozjs::jsapi::SetProcessBuildIdOp(Some(cavetto_build_id_op));
    }
    let engine = JSEngine::init().map_err(|e| format!("SpiderMonkey init failed: {e:?}"))?;
    let handle = engine.handle();
    *guard = Some(EngineHolder(engine));
    // SAFETY: `shutdown_shared_engine` is a valid `extern "C"` function with no
    // arguments that runs before process exit and only locks the static engine
    // mutex. Registration is protected by the same mutex and happens once.
    unsafe {
        atexit(shutdown_shared_engine);
    }
    Ok(handle)
}

#[cfg(feature = "node-compat")]
type NodeStartup = (NodeConfig, Vec<(String, String)>, Vec<HttpScope>);

#[cfg(feature = "node-compat")]
struct NodeAppHost {
    configure: Box<dyn Fn(&Bundle) -> Option<(NodeConfig, Vec<HttpScope>)> + Send + Sync>,
    wake: Arc<dyn Fn(Target) + Send + Sync>,
}

pub struct Runtime {
    #[cfg(feature = "node-compat")]
    node_apps: Option<NodeAppHost>,
    #[cfg(feature = "node-compat")]
    node_http_evidence: Option<HttpEvidence>,
    // Workers must join before releasing their JSEngineHandle clones.
    instances: BTreeMap<u64, Instance>,
    engine: JSEngineHandle,
    cache: Arc<StencilCache>,
    cache_stats: Arc<Mutex<StencilCacheStats>>,
    next_instance: u64,
    spaces: StorageSpaces,
    turn_budget: Duration,
    worker_limits: worker_limits::WorkerLimits,
    app_turn_budgets: BTreeMap<(String, String), Duration>,
    app_gc_heaps: BTreeMap<(String, String), u32>,
    #[cfg(feature = "node-compat")]
    reactor: Option<tokio::runtime::Runtime>,
}

impl Runtime {
    pub fn new(data_root: PathBuf, turn_budget: Duration) -> Result<Self, String> {
        Self::new_with_spaces(StorageSpaces::legacy(&data_root), turn_budget)
    }

    pub fn new_with_spaces(spaces: StorageSpaces, turn_budget: Duration) -> Result<Self, String> {
        if turn_budget.is_zero() {
            return Err("a nonzero execution budget is required".into());
        }
        let acquisition = Instant::now();
        let engine = shared_engine_handle()?;
        let engine_init_us = acquisition.elapsed().as_micros() as u64;
        let version = spidermonkey::version();
        let cache = Arc::new(StencilCache::open(dir_opt(&spaces.system_root), &version)?);
        let cache_stats = Arc::new(Mutex::new(StencilCacheStats {
            engine_init_us,
            ..Default::default()
        }));
        Ok(Self {
            instances: BTreeMap::new(),
            engine,
            cache,
            cache_stats,
            next_instance: 1,
            spaces,
            turn_budget,
            worker_limits: Default::default(),
            app_turn_budgets: BTreeMap::new(),
            app_gc_heaps: BTreeMap::new(),
            #[cfg(feature = "node-compat")]
            reactor: None,
            #[cfg(feature = "node-compat")]
            node_apps: None,
            #[cfg(feature = "node-compat")]
            node_http_evidence: None,
        })
    }

    /// Limit the first and subsequent turns of future generations of this
    /// artifact and installation. Existing workers keep their original limit.
    /// Pass the runtime default to remove the override. This measures elapsed
    /// execution time, excluding debugger waits, not CPU time or process memory.
    ///
    /// # Errors
    /// Rejects a zero limit or one exceeding the runtime's per-turn ceiling.
    pub fn set_app_turn_budget(&mut self, bundle: &Bundle, budget: Duration) -> Result<(), String> {
        if budget.is_zero() || budget > self.turn_budget {
            return Err("app turn budget must be positive and within the runtime limit".into());
        }
        let key = (bundle.artifact_id.clone(), bundle.installation.clone());
        if budget == self.turn_budget {
            self.app_turn_budgets.remove(&key);
        } else {
            self.app_turn_budgets.insert(key, budget);
        }
        Ok(())
    }

    /// Set SpiderMonkey's nominal JS GC heap limit for future main VMs of
    /// this installation. The engine can trigger a last-ditch GC and report
    /// allocation failure. This does not cap RSS, native allocations or child
    /// workers. Pass 128 MiB to restore the default.
    ///
    /// # Errors
    /// Rejects limits outside 16–128 MiB. The lower bound reserves room for
    /// VM bootstrap before application code runs.
    pub fn set_app_gc_heap_bytes(&mut self, bundle: &Bundle, bytes: u32) -> Result<(), String> {
        if !(16 << 20..=spidermonkey::APP_GC_HEAP_BYTES).contains(&bytes) {
            return Err("JS GC heap limit must be between 16 and 128 MiB".into());
        }
        let key = (bundle.artifact_id.clone(), bundle.installation.clone());
        if bytes == spidermonkey::APP_GC_HEAP_BYTES {
            self.app_gc_heaps.remove(&key);
        } else {
            self.app_gc_heaps.insert(key, bytes);
        }
        Ok(())
    }

    /// Effective per-turn limit for the same generation identified by `subject`.
    ///
    /// # Errors
    /// Rejects stale, closed or failed targets.
    pub fn app_turn_budget(&self, target: Target) -> Result<Duration, String> {
        self.lookup(target)?
            .worker
            .as_ref()
            .map(Worker::turn_budget)
            .ok_or_else(|| "failed application requires reload".into())
    }

    /// Read the current worker's phase, effective allowance and completed-turn counters.
    ///
    /// # Errors
    /// Rejects a stale, closed or failed Target.
    pub fn target_lifecycle(&self, target: Target) -> Result<crate::LifecycleSnapshot, String> {
        self.subject(target)?;
        let worker = self
            .lookup(target)?
            .worker
            .as_ref()
            .ok_or("application worker unavailable")?;
        Ok(worker.lifecycle())
    }

    /// Update this live generation between turns. No VM is recreated. The
    /// allowance cannot exceed this generation's original launch limit.
    /// This is an execution-time cap, not CPU quota or timer-frequency throttling.
    ///
    /// # Errors
    /// Rejects retired Targets, stale update sequences, an in-flight turn,
    /// invalid timestamps and allowances outside the original launch limit.
    pub fn update_target_lifecycle(
        &mut self,
        target: Target,
        update: crate::LifecycleUpdate,
    ) -> Result<crate::LifecycleSnapshot, String> {
        self.subject(target)?;
        let worker = self
            .lookup_mut(target)?
            .worker
            .as_mut()
            .ok_or("application worker unavailable")?;
        worker.update_lifecycle(update)
    }

    /// Cumulative CPU time of this generation's main VM thread at the last
    /// completed checkpoint, including startup and synchronous host work.
    /// Excludes helper threads and child workers. Returns None if the Linux
    /// thread clock is unavailable or the platform does not support sampling.
    ///
    /// # Errors
    /// Rejects stale, closed, exited or failed targets.
    pub fn app_thread_cpu_time(&self, target: Target) -> Result<Option<Duration>, String> {
        let app = self.lookup(target)?;
        app.worker.as_ref().ok_or("application worker unavailable")?;
        Ok(app.thread_cpu)
    }

    pub fn app_sandbox_dir(&self, bundle: &Bundle) -> PathBuf {
        let key = format!(
            "{:x}",
            Sha256::digest(format!("{}\0{}", bundle.artifact_id, bundle.installation).as_bytes())
        );
        self.spaces.app_sandbox_dir(&key)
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
        let storage = AppStorage::Standalone(self.app_sandbox_dir(&bundle));
        self.activate_with_storage(bundle, declarations, storage)
    }

    /// Bind the host session for future managed Node generations. Existing
    /// generations keep their evidence destination and immutable HTTP scopes.
    #[cfg(feature = "node-compat")]
    pub fn set_node_http_evidence(&mut self, evidence: HttpEvidence) {
        self.node_http_evidence = Some(evidence);
    }

    /// Install the trusted configuration factory and the owner's nonblocking wake
    /// notification. The factory runs again for each new generation.
    #[cfg(feature = "node-compat")]
    pub fn configure_node_apps(
        &mut self,
        configure: impl Fn(&Bundle) -> Option<NodeConfig> + Send + Sync + 'static,
        wake: impl Fn(Target) + Send + Sync + 'static,
    ) {
        self.configure_node_apps_with_http(
            move |bundle| configure(bundle).map(|config| (config, Vec::new())),
            wake,
        );
    }

    /// A managed HTTP client needs both a declared capability and an explicit
    /// host policy. URL scopes do not grant TCP endpoints or DNS lookups.
    #[cfg(feature = "node-compat")]
    pub fn configure_node_apps_with_http(
        &mut self,
        configure: impl Fn(&Bundle) -> Option<(NodeConfig, Vec<HttpScope>)> + Send + Sync + 'static,
        wake: impl Fn(Target) + Send + Sync + 'static,
    ) {
        self.node_apps = Some(NodeAppHost {
            configure: Box::new(configure),
            wake: Arc::new(wake),
        });
    }

    /// Start a verified application in the installed sandbox chosen by the
    /// trusted host via `Core::app_sandbox_dir`. The VM's temporary grants are
    /// independent of Core's installation lock and durable grant ownership.
    ///
    /// # Errors
    /// Rejects a missing or redirected sandbox, invalid application, or failed
    /// worker initialization. No application-supplied path is accepted.
    pub fn activate_in_sandbox(
        &mut self,
        bundle: Bundle,
        declarations: &[&str],
        sandbox_dir: PathBuf,
    ) -> Result<Target, String> {
        let storage = Self::checked_storage(sandbox_dir)?;
        self.activate_with_storage(bundle, declarations, AppStorage::Installed(storage))
    }

    /// Start a signed application inside the sandbox recorded by its
    /// installation, refusing any bundle that does not match that record.
    ///
    /// # Errors
    /// Rejects a bundle whose identity, installation, version, or source
    /// differs from the installed application, a missing or redirected
    /// sandbox, an invalid storage directory, or failed worker initialization.
    pub fn activate_signed_app(
        &mut self,
        bundle: Bundle,
        app: Arc<cavetto_core::app::InstalledApp>,
    ) -> Result<Target, String> {
        if bundle.artifact_id != app.info.id
            || bundle.installation != app.installation
            || bundle.version != app.info.version
            || bundle.source != app.source
        {
            return Err("bundle does not match the installed application".into());
        }
        let storage = Self::checked_storage(app.sandbox_dir.clone())?;
        let declarations: Vec<&str> = app
            .info
            .capabilities
            .iter()
            .map(String::as_str)
            .collect();
        self.activate_with_storage(
            bundle,
            &declarations,
            AppStorage::Signed(storage, app.clone()),
        )
    }

    fn checked_storage(sandbox_dir: PathBuf) -> Result<PathBuf, String> {
        if !sandbox_dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err("expected an installed application sandbox".into());
        }
        let storage = sandbox_dir.join("storage");
        match storage.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err("invalid application storage directory".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        Ok(storage)
    }

    fn activate_with_storage(
        &mut self,
        bundle: Bundle,
        declarations: &[&str],
        storage: AppStorage,
    ) -> Result<Target, String> {
        let target = Target {
            instance: self.next_instance,
            generation: 1,
        };
        self.next_instance = self
            .next_instance
            .checked_add(1)
            .ok_or("instance id exhausted")?;
        let app = self.prepare(target, bundle, declarations, Some(storage))?;
        Ok(self.install(app))
    }

    /// Prepare the new generation before replacing the old one. Access is
    /// supplied afresh by the host and never inherited from the outgoing VM.
    pub fn reload(
        &mut self,
        old: Target,
        bundle: Bundle,
        declarations: &[&str],
    ) -> Result<Target, String> {
        let app = self.prepare_reload(old, bundle, declarations)?;
        Ok(self.install(app))
    }

    /// Collect the first inspector batch before retiring the current instance.
    ///
    /// # Errors
    /// Identity, startup, inspector or early exit failures discard only the candidate.
    #[cfg(feature = "devtools")]
    pub fn reload_with_inspector(
        &mut self,
        old: Target,
        bundle: Bundle,
        declarations: &[&str],
    ) -> Result<(Target, InspectorUpdates), String> {
        let mut app = self.prepare_reload(old, bundle, declarations)?;
        let updates = app.take_inspector_updates()?;
        if app.worker.is_none() {
            return Err("reload candidate exited during inspection".into());
        }
        Ok((self.install(app), updates))
    }

    fn prepare_reload(
        &mut self,
        old: Target,
        bundle: Bundle,
        declarations: &[&str],
    ) -> Result<Instance, String> {
        let app = self.lookup(old)?;
        #[cfg(feature = "node-compat")]
        if app.node_observer.is_some() && (!bundle.requires_node() || self.node_apps.is_none()) {
            return Err("Node application requires explicit trusted reload configuration".into());
        }
        if app.artifact_id != bundle.artifact_id {
            return Err("reload cannot change application identity".into());
        }
        let sandbox_dir = app.sandbox_dir.clone();
        let generation = old
            .generation
            .checked_add(1)
            .ok_or("generation exhausted")?;
        self.prepare(
            Target { generation, ..old },
            bundle,
            declarations,
            Some(sandbox_dir),
        )
    }

    #[cfg(feature = "node-compat")]
    pub fn activate_node_compat(
        &mut self,
        bundle: Bundle,
        config: NodeConfig,
    ) -> Result<Target, String> {
        self.activate_node_in_sandbox(bundle, config, None)
    }

    /// Bind a Node-compatible application directly to an explicit Three-Space App Sandbox
    /// directory (for example `Core::app_sandbox_dir(app)` from `InstallStore`), keeping
    /// all `node-files` under `<sandbox>/storage/node-files`.
    #[cfg(feature = "node-compat")]
    pub fn activate_node_in_sandbox(
        &mut self,
        bundle: Bundle,
        config: NodeConfig,
        sandbox_dir: Option<PathBuf>,
    ) -> Result<Target, String> {
        self.activate_node_with_contexts(bundle, config, sandbox_dir, Vec::new())
    }

    /// Like `activate_node_in_sandbox`, but also installs host-supplied
    /// additional TLS identities for SNI selection on raw TCP listeners.
    #[cfg(feature = "node-compat")]
    pub fn activate_node_with_contexts(
        &mut self,
        bundle: Bundle,
        config: NodeConfig,
        sandbox_dir: Option<PathBuf>,
        server_contexts: Vec<(String, String)>,
    ) -> Result<Target, String> {
        let target = Target {
            instance: self.next_instance,
            generation: 1,
        };
        self.next_instance = self
            .next_instance
            .checked_add(1)
            .ok_or("instance id exhausted")?;
        let app = self.prepare_inner(
            target,
            bundle,
            &["os.health", "storage.app"],
            sandbox_dir.map(AppStorage::Standalone),
            Some((config, server_contexts, Vec::new())),
        )?;
        Ok(self.install(app))
    }

    #[cfg(feature = "node-compat")]
    pub fn reload_node_compat(
        &mut self,
        old: Target,
        bundle: Bundle,
        config: NodeConfig,
    ) -> Result<Target, String> {
        let app = self.lookup(old)?;
        if app.node_observer.is_none() || app.artifact_id != bundle.artifact_id {
            return Err("reload requires same Node application identity".into());
        }
        let sandbox_dir = app.sandbox_dir.clone();
        let generation = old
            .generation
            .checked_add(1)
            .ok_or("generation exhausted")?;
        let app = self.prepare_inner(
            Target { generation, ..old },
            bundle,
            &["os.health", "storage.app"],
            Some(sandbox_dir),
            Some((config, Vec::new(), Vec::new())),
        )?;
        Ok(self.install(app))
    }

    #[cfg(feature = "node-compat")]
    pub fn node_exit_code(&self, target: Target) -> Result<Option<i32>, String> {
        Ok(self.lookup(target)?.exit_code)
    }

    #[cfg(feature = "node-compat")]
    pub fn node_observer(&self, target: Target) -> Result<NodeObserver, String> {
        Ok(self
            .lookup(target)?
            .node_observer
            .as_ref()
            .ok_or("Node compatibility not installed")?
            .clone())
    }

    #[cfg(feature = "node-compat")]
    pub fn revoke_node_network(&mut self, target: Target) -> Result<(), String> {
        self.revoke_node_capability(target, TCP_CAPABILITY)
    }

    #[cfg(feature = "node-compat")]
    pub fn revoke_node_capability(
        &mut self,
        target: Target,
        capability: &str,
    ) -> Result<(), String> {
        if !matches!(
            capability,
            FS_CAPABILITY
                | CAP_NET_HTTP
                | DNS_CAPABILITY
                | TCP_CAPABILITY
                | LISTEN_CAPABILITY
                | UNIX_LISTEN
                | UDP_CAPABILITY
                | PROCESS_CAPABILITY
        ) {
            return Err("unknown Node capability".into());
        }
        let app = self.lookup(target)?;
        if app.node_observer.is_none() {
            return Err("Node compatibility not installed".into());
        }
        app.generation
            .gateway()
            .revoke(app.generation.subject().generation(), capability)
    }

    /// Headless host waits for real reactor readiness; never call this on a UI thread.
    #[cfg(feature = "node-compat")]
    pub fn node_wait(&mut self, target: Target, timeout: Duration) -> Result<bool, String> {
        self.node_wait_for_io(target, timeout, false)
    }

    /// At standalone exit, wait for reactor completions just as on an active
    /// turn, but do not let an unreferenced timer alone keep the script alive.
    #[cfg(feature = "node-compat")]
    pub fn node_wait_idle(&mut self, target: Target, timeout: Duration) -> Result<bool, String> {
        self.node_wait_for_io(target, timeout, true)
    }

    #[cfg(feature = "node-compat")]
    fn node_wait_for_io(
        &mut self,
        target: Target,
        timeout: Duration,
        idle: bool,
    ) -> Result<bool, String> {
        if self.node_exit_code(target)?.is_some() {
            return Ok(false);
        }
        let observer = self.node_observer(target)?;
        if !observer.wait(timeout) {
            return Ok(false);
        }
        self.pump_node(target, observer, idle)
    }

    /// Called only on the owning thread. Stale wake messages after close/reload
    /// are harmless. Consume readiness before polling so new work re-arms it.
    #[cfg(feature = "node-compat")]
    pub fn pump_node_ready(&mut self, target: Target) -> Result<bool, String> {
        let Some(observer) = self
            .instances
            .get(&target.instance)
            .filter(|app| app.target == target)
            .and_then(|app| app.node_observer.clone())
        else {
            return Ok(false);
        };
        if self.node_exit_code(target)?.is_some() || !observer.wake.take() {
            return Ok(false);
        }
        self.pump_node(target, observer, false)
    }

    #[cfg(feature = "node-compat")]
    fn pump_node(
        &mut self,
        target: Target,
        observer: NodeObserver,
        idle: bool,
    ) -> Result<bool, String> {
        let started = std::time::Instant::now();
        let argument = if idle { "true" } else { "null" };
        let result = self.turn(
            target,
            Input::Call {
                name: c"__cavettoNodePump",
                argument: argument.into(),
            },
        );
        observer
            .metrics
            .pump_calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        observer.metrics.pump_ns.fetch_add(
            started.elapsed().as_nanos().min(u64::MAX as u128) as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        let result = result?;
        if idle && result == "idle" {
            Ok(false)
        } else {
            Ok(true)
        }
    }

    fn prepare(
        &mut self,
        target: Target,
        bundle: Bundle,
        declarations: &[&str],
        sandbox_override: Option<AppStorage>,
    ) -> Result<Instance, String> {
        #[cfg(feature = "node-compat")]
        {
            let config = if bundle.requires_node() {
                let host = self
                    .node_apps
                    .as_ref()
                    .ok_or("Node compatibility disabled by host")?;
                let (config, scopes) =
                    (host.configure)(&bundle).ok_or("Node application denied by host policy")?;
                Some((config, Vec::new(), scopes))
            } else {
                None
            };
            self.prepare_inner(target, bundle, declarations, sandbox_override, config)
        }
        #[cfg(not(feature = "node-compat"))]
        {
            if bundle.requires_node() {
                return Err("Node application requires the node-compat host feature".into());
            }
            self.prepare_inner(target, bundle, declarations, sandbox_override)
        }
    }

    fn prepare_inner(
        &mut self,
        target: Target,
        bundle: Bundle,
        declarations: &[&str],
        sandbox_override: Option<AppStorage>,
        #[cfg(feature = "node-compat")] node_config: Option<NodeStartup>,
    ) -> Result<Instance, String> {
        self.worker_limits.admit(self, &bundle)?;
        let previous = self
            .instances
            .get(&target.instance)
            .map(|old| old.generation.subject());
        let sandbox_dir = sandbox_override.unwrap_or_else(|| AppStorage::Standalone(self.app_sandbox_dir(&bundle)));
        let (generation, endpoint) = match &sandbox_dir {
            AppStorage::Signed(_, app) => {
                if previous.is_some() {
                    Err("signed installation cannot be reloaded".to_owned())
                } else {
                    SourceGeneration::prepare_installed(app).map_err(|error| error.to_string())
                }
            }
            _ => SourceGeneration::prepare(
                &bundle.artifact_id,
                &bundle.installation,
                bundle.version,
                previous,
                sandbox_dir.directory().to_owned(),
                declarations,
            ),
        }?;
        #[cfg(feature = "node-compat")]
        let (node, node_observer) = if let Some((config, server_contexts, scopes)) = node_config {
            if self.reactor.is_none() {
                self.reactor = Some(
                    tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                        .map_err(|e| e.to_string())?,
                );
            }
            let gateway = generation.gateway();
            if bundle.requires_node() {
                let allowed = if declarations.contains(&CAP_NET_HTTP) {
                    scopes
                } else {
                    Vec::new()
                };
                let generation_id = generation.subject().generation();
                if let Some(evidence) = &self.node_http_evidence {
                    gateway.bind_http_evidence(generation_id, evidence.clone())?;
                }
                gateway.grant_http_scopes(generation_id, allowed)?;
            }
            let permissions = gateway.permissions().clone();
            let context = gateway.execution_context().clone();
            permissions.register_capability(
                CapabilityDescriptor {
                    id: TCP_CAPABILITY.into(),
                    category: "network".into(),
                    requires_permission: true,
                    description: "Scoped asynchronous TCP client".into(),
                },
                CapabilitySupport::Supported {
                    backend: "Tokio TCP + rustls".into(),
                },
            );
            let dual_stack = config.dual_stack_loopback
                && config.endpoint == config.listen
                && config.listen == Some(std::net::SocketAddr::from(([127, 0, 0, 1], 0)));
            let tcp_scopes = |endpoint: std::net::SocketAddr| {
                let mut hosts = vec![endpoint.to_string()];
                if dual_stack {
                    hosts.push("[::1]:0".into());
                }
                GrantScope::HostLocked { hosts }
            };
            if let Some(endpoint) = config.endpoint {
                permissions
                    .grant(
                        &context,
                        TCP_CAPABILITY,
                        tcp_scopes(endpoint),
                    )
                    .map_err(|error| error.to_string())?;
            }
            permissions.register_capability(
                CapabilityDescriptor {
                    id: LISTEN_CAPABILITY.into(),
                    category: "network".into(),
                    description: "Operator-scoped loopback listener".into(),
                    requires_permission: true,
                },
                CapabilitySupport::Supported {
                    backend: "Hyper HTTP/1 + Tokio".into(),
                },
            );
            if let Some(endpoint) = config.listen {
                permissions
                    .grant(
                        &context,
                        LISTEN_CAPABILITY,
                        tcp_scopes(endpoint),
                    )
                    .map_err(|error| error.to_string())?;
            }
            for (id, category, description, backend) in [
                (
                    UDP_CAPABILITY,
                    "network",
                    "Single scoped UDP endpoint pair",
                    "Tokio UDP",
                ),
                (
                    FS_CAPABILITY,
                    "storage",
                    "App-private capability directory",
                    "cap-std",
                ),
                (
                    DNS_CAPABILITY,
                    "network",
                    "Host-scoped name resolution",
                    "OS resolver",
                ),
            ] {
                permissions.register_capability(
                    CapabilityDescriptor {
                        id: id.into(),
                        category: category.into(),
                        requires_permission: true,
                        description: description.into(),
                    },
                    CapabilitySupport::Supported {
                        backend: backend.into(),
                    },
                );
            }
            #[cfg(target_os = "linux")]
            if !config.commands.is_empty() || matches!(
                &config.entry,
                Some(super::node_host::NodeEntry::Parent { .. } | super::node_host::NodeEntry::ClusterParent { .. }
                    | super::node_host::NodeEntry::Programs { .. }
                    | super::node_host::NodeEntry::ClusterSupervisor { .. }
                    | super::node_host::NodeEntry::ClusterPrimary { .. } | super::node_host::NodeEntry::IsolatedExec { .. })
            ) {
                permissions.register_capability(
                    CapabilityDescriptor {
                        id: PROCESS_CAPABILITY.into(),
                        category: "process".into(),
                        requires_permission: true,
                        description: "Host-approved fixed commands".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "Tokio process".into(),
                    },
                );
                permissions
                    .grant(&context, PROCESS_CAPABILITY, GrantScope::Session)
                    .map_err(|error| error.to_string())?;
            }
            let paths: Vec<_> = config.unix_listen.iter().chain(config.unix_bindings.iter()).cloned().collect();
            if !paths.is_empty() {
                if !cfg!(target_os = "linux") {return Err("ENOTSUP: Unix listener requires Linux".into());}
                for path in &paths {
                    if let Some(name)=path.strip_prefix('\0') {
                        if name.is_empty() || path.len()>108 {return Err("EINVAL: abstract socket name".into());}
                        continue;
                    }
                    let relative = super::node_tasks::virtual_path(path)?;
                    if !config.app_files || !path.starts_with('/') || path.ends_with('/')
                        || relative.file_name().is_none() || relative != std::path::Path::new(&path[1..])
                    {
                        return Err("EINVAL: expected an absolute app-private socket path".into());
                    }
                }
                permissions.register_capability(
                    CapabilityDescriptor {
                        id: UNIX_LISTEN.into(),
                        category: "network".into(),
                        description: "App-private Unix domain socket listener".into(),
                        requires_permission: true,
                    },
                    CapabilitySupport::Supported { backend: "Tokio Unix".into() },
                );
                permissions.grant(&context, UNIX_LISTEN, GrantScope::HostLocked {
                    hosts: paths,
                }).map_err(|error| error.to_string())?;
            }
            if let Some((local, peer)) = config.udp {
                if !local.ip().is_loopback()
                    || !peer.ip().is_loopback()
                    || (peer.port() == 0 && local != peer)
                    || local.is_ipv4() != peer.is_ipv4()
                {
                    return Err("EINVAL: expected a loopback UDP endpoint pair".into());
                }
                permissions
                    .grant(
                        &context,
                        UDP_CAPABILITY,
                        GrantScope::HostLocked {
                            hosts: std::iter::once(udp_scope(local, peer))
                                .chain(config.udp_v6_pair().map(|(a, b)| udp_scope(a, b)))
                                .collect(),
                        },
                    )
                    .map_err(|error| error.to_string())?;
            }
            if config.app_files {
                permissions
                    .grant(&context, FS_CAPABILITY, GrantScope::Session)
                    .map_err(|error| error.to_string())?;
            }
            if !config.dns_hosts.is_empty() {
                permissions
                    .grant(
                        &context,
                        DNS_CAPABILITY,
                        GrantScope::HostLocked {
                            hosts: config.dns_hosts.clone(),
                        },
                    )
                    .map_err(|error| error.to_string())?;
            }
            let reactor_handle = self.reactor.as_ref().unwrap().handle().clone();
            let io = NodeIo::new(
                reactor_handle.clone(),
                permissions.clone(),
                context.clone(),
                config.endpoint,
                &config.ca_pem,
                #[cfg(target_os = "linux")]
                config.server_identity.as_ref().map(|(cert, _)| cert.as_str()),
                #[cfg(target_os = "linux")]
                config.local_tls_aliases.clone(),
            )?;
            let observer =
                NodeObserver::new(&io, permissions.clone(), context.generation_id.clone());
            // Keep Node FS strictly inside the owning App Sandbox private `storage/` space.
            let tasks = NodeTasks::new(
                config.app_files.then_some(sandbox_dir.sandbox()),
                match &config.entry {
                    Some(super::node_host::NodeEntry::Child { stdout, .. }) => Some(stdout.clone()),
                    #[cfg(target_os = "linux")]
                    Some(super::node_host::NodeEntry::ClusterChild { stdout, .. }
                        | super::node_host::NodeEntry::ClusterPrimary { stdout, .. }
                        | super::node_host::NodeEntry::PipedChild { stdout, .. }) => Some(stdout.clone()),
                    _ => None,
                },
                match &config.entry {
                    #[cfg(target_os = "linux")]
                    Some(super::node_host::NodeEntry::TerminalOutput { stderr }) => {
                        use std::io::IsTerminal;
                        if stderr.is_terminal() {
                            Some(stderr.clone())
                        } else {
                            None
                        }
                    }
                    #[cfg(target_os = "linux")]
                    Some(super::node_host::NodeEntry::PipedChild { stderr, .. }) => Some(stderr.clone()),
                    _ => None,
                },
                permissions.clone(),
                context.clone(),
                reactor_handle.clone(),
                io.wake.clone(),
                io.metrics.clone(),
            )?;
            let server = NodeServer::new(
                reactor_handle,
                permissions,
                context,
                config.listen,
                config.endpoint == config.listen && config.listen.is_some_and(|a| a.port() == 0),
                dual_stack,
                config.server_identity.clone(),
                io.wake.clone(),
                io.metrics.clone(),
            );
            let threads = super::node_threads::Threads::new(
                self.engine.clone(),
                &bundle.source,
                io.wake.clone(),
                io.metrics.clone(),
            )
            .map_err(|error| error.to_string())?;
            let mut node = NodeHost::new(config, io, tasks, server, threads);
            if bundle.requires_node() {
                node.http_gateway = Some(gateway);
            }
            node.server_contexts = server_contexts;
            if node.config.app_files {
                node.cache = Some(self.cache.clone());
                node.artifact_id = bundle.artifact_id.clone();
            }
            (Some(std::cell::RefCell::new(node)), Some(observer))
        } else {
            (None, None)
        };
        let key = (bundle.artifact_id.clone(), bundle.installation.clone());
        let host = Host {
            gc_heap_bytes: self
                .app_gc_heaps
                .get(&key)
                .copied()
                .unwrap_or(spidermonkey::APP_GC_HEAP_BYTES),
            execution: endpoint,
            delivery: Default::default(),
            confirmed_install: matches!(&sandbox_dir, AppStorage::Signed(_, app) if !app.needs_confirmation),
            #[cfg(feature = "node-compat")]
            node,
        };
        let artifact_id = bundle.artifact_id.clone();
        let budget = self
            .app_turn_budgets
            .get(&key)
            .copied()
            .unwrap_or(self.turn_budget);
        let (worker, startup) = Worker::start(
            self.engine.clone(),
            bundle,
            host,
            budget,
            Some(self.cache.clone()),
            Some(self.cache_stats.clone()),
        )?;
        #[cfg(feature = "node-compat")]
        if let (Some(host), Some(observer)) = (&self.node_apps, &node_observer) {
            let wake = host.wake.clone();
            observer.wake.attach(move || wake(target));
        }
        #[cfg_attr(not(feature = "node-compat"), allow(unused_mut))]
        let mut app = Instance {
            target,
            artifact_id,
            generation,
            worker: Some(worker),
            thread_cpu: startup.thread_cpu,
            scene: startup.scene,
            sandbox_dir,
            #[cfg(feature = "node-compat")]
            node_observer,
            #[cfg(feature = "node-compat")]
            exit_code: None,
        };
        #[cfg(feature = "node-compat")]
        if let Some(code) = startup.exit_code {
            app.finish_exit(code);
            // Initial scripts can expose a terminal frame. A reload must
            // produce a bindable worker, even when recovering after an exit.
            if previous.is_some() {
                return Err(format!(
                    "reload candidate exited during startup (code {code})"
                ));
            }
        }
        Ok(app)
    }

    fn install(&mut self, app: Instance) -> Target {
        let target = app.target;
        self.instances.insert(target.instance, app);
        target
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
        #[cfg(feature = "node-compat")]
        if app.exit_code.is_some() {
            return Ok(&app.scene);
        }
        app.worker
            .as_ref()
            .ok_or("failed application requires reload")?;
        Ok(&app.scene)
    }

    /// Synchronous headless entry point. Do not block a UI thread on JS.
    pub fn dispatch(&mut self, target: Target, events: &[HostEvent]) -> Result<(), String> {
        self.dispatch_with_receipt(target, events).map(|_| ())
    }

    /// Dispatch input and report consumption with the Scene revision from its turn.
    ///
    /// # Errors
    /// Rejects stale or closed targets, invalid events and failed worker turns.
    pub fn dispatch_with_receipt(
        &mut self,
        target: Target,
        events: &[HostEvent],
    ) -> Result<InputDispatchReceipt, String> {
        self.scene(target)?;
        self.lookup_mut(target)?.dispatch(events)
    }

    /// Dispatch one native Debug input and take the dependency requests on each
    /// side of the synchronous listener, before the VM runs pending jobs.
    #[cfg(feature = "devtools")]
    pub fn dispatch_with_dependency_calls(
        &mut self,
        target: Target,
        events: &[HostEvent],
    ) -> Result<[String; 2], String> {
        self.dispatch_with_dependency_receipt(target, events)
            .map(|(calls, _)| calls)
    }

    /// Return synchronous dependency calls and the receipt from the same input turn.
    ///
    /// # Errors
    /// Rejects invalid events, failed worker turns and malformed internal replies.
    #[cfg(feature = "devtools")]
    pub fn dispatch_with_dependency_receipt(
        &mut self,
        target: Target,
        events: &[HostEvent],
    ) -> Result<([String; 2], InputDispatchReceipt), String> {
        let payload = encode_events(self.scene(target)?, events)?;
        let result = self.turn(target, Input::DependencyEvents(payload))?;
        let (calls, consumed) =
            serde_json::from_str(&result).map_err(|error| error.to_string())?;
        let receipt = InputDispatchReceipt {
            consumed,
            scene_revision: self.scene(target)?.revision(),
        };
        Ok((calls, receipt))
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

    /// Borrow distinct targets in request order for independent host calls.
    /// Use scoped threads to keep submitting messages to one target while
    /// another is paused. End the borrows before close or reload. Dropping
    /// an idle port leaves the generation running.
    ///
    /// # Errors
    /// Rejects duplicate, stale, retired or closed targets before submitting any work.
    pub fn message_ports<const N: usize>(
        &mut self,
        targets: [Target; N],
    ) -> Result<[MessagePort<'_>; N], String> {
        let mut ports = targets.map(|_| None);
        for app in self.instances.values_mut() {
            if let Some(index) = targets.iter().position(|target| *target == app.target) {
                // Failed instances retain their target for reload only.
                if !app.generation.subject().is_live() {
                    return Err("retired generation".into());
                }
                ports[index] = Some(MessagePort(app));
            }
        }
        // Each instance can fill only the first occurrence of its target.
        if ports.iter().any(Option::is_none) {
            return Err("duplicate, stale or closed application target".into());
        }
        Ok(ports.map(|port| port.expect("all requested targets matched")))
    }

    /// Enqueue independent turns before waiting. A failed peer cannot prevent
    /// another worker from running. Always drain every submitted turn so the
    /// caller can safely handle errors or retire a target after this returns.
    pub fn messages<const N: usize>(
        &mut self,
        inputs: [(Target, &serde_json::Value); N],
    ) -> [Result<serde_json::Value, String>; N] {
        // A VM start, reply or debugger clock change can move a deadline.
        // One shared wake-up is enough because each wake causes a fresh scan.
        let (wake, changes) = (N > 1).then(|| sync_channel(1)).unzip();
        let mut pending = [None; N];
        let mut replies: [_; N] = std::array::from_fn(|i| {
            let (target, data) = inputs[i];
            if inputs[..i].iter().any(|(other, _)| *other == target) {
                return Some(Err("duplicate target in one turn".to_string()));
            }
            match self
                .lookup_mut(target)
                .and_then(|app| app.send_message(data, wake.clone()))
            {
                Ok(queued) => {
                    pending[i] = Some((target, queued));
                    None
                }
                Err(error) => Some(Err(error)),
            }
        });
        drop(wake);
        while let Some(index) = self.next_message(&pending, changes.as_ref()) {
            let (target, queued) = pending[index].take().expect("selected pending turn");
            replies[index] = Some(
                self.lookup_mut(target)
                    .and_then(|app| app.receive_message(queued)),
            );
        }
        replies.map(|reply| reply.expect("all submitted turns drained"))
    }

    fn next_message(
        &self,
        pending: &[Option<(Target, Instant)>],
        mut changes: Option<&Receiver<()>>,
    ) -> Option<usize> {
        let mut active = pending
            .iter()
            .enumerate()
            .filter(|(_, item)| item.is_some());
        let (first, _) = active.next()?;
        if active.next().is_none() {
            return Some(first);
        }
        loop {
            let now = Instant::now();
            let (remaining, index) = pending
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    let (target, queued) = (*item)?;
                    let worker = self
                        .lookup(target)
                        .ok()
                        .and_then(|app| app.worker.as_ref())
                        .expect("submitted worker is still installed");
                    Some((worker.pending_limit(queued, now), i))
                })
                .min()?;
            let Some(rx) = changes.filter(|_| !remaining.is_zero()) else {
                return Some(index);
            };
            if let Err(RecvTimeoutError::Disconnected) = rx.recv_timeout(remaining) {
                // Re-read the last replies before choosing the next owner.
                changes = None;
            }
        }
    }

    /// Trusted host maintenance only; no app-facing capability exposes a GC
    /// request. Run on the generation's owning JS thread.
    #[cfg(feature = "node-compat")]
    pub fn collect_node_garbage(&mut self, target: Target) -> Result<(), String> {
        self.turn(target, Input::CollectGarbage).map(|_| ())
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

    /// Drain the current inspector batch for the selected live instance.
    ///
    /// # Errors
    /// Rejects a stale target, failed worker turn or malformed inspector batch.
    #[cfg(feature = "devtools")]
    pub fn take_inspector_updates(&mut self, target: Target) -> Result<InspectorUpdates, String> {
        self.lookup_mut(target)?.take_inspector_updates()
    }

    fn turn(&mut self, target: Target, payload: Input) -> Result<String, String> {
        let start = self.send(target, payload)?;
        self.receive(target, start)
    }

    fn lookup_mut(&mut self, target: Target) -> Result<&mut Instance, String> {
        self.instances
            .get_mut(&target.instance)
            .filter(|app| app.target == target)
            .ok_or_else(|| "stale or closed application target".into())
    }

    fn send(&mut self, target: Target, payload: Input) -> Result<Instant, String> {
        self.lookup_mut(target)?.send(payload)
    }

    fn receive(&mut self, target: Target, queued: Instant) -> Result<String, String> {
        self.lookup_mut(target)?.receive(queued)
    }

    pub fn close(&mut self, target: Target) -> Result<(), String> {
        self.lookup(target)?;
        self.instances.remove(&target.instance);
        Ok(())
    }
}

impl Instance {
    #[cfg(feature = "devtools")]
    fn take_inspector_updates(&mut self) -> Result<InspectorUpdates, String> {
        let start = self.send(Input::Inspector)?;
        serde_json::from_str(&self.receive(start)?).map_err(|e| e.to_string())
    }

    fn dispatch(&mut self, events: &[HostEvent]) -> Result<InputDispatchReceipt, String> {
        let consumed = if events.is_empty() {
            false
        } else {
            let payload = encode_events(&self.scene, events)?;
            let start = self.send(Input::Events(payload))?;
            self.receive(start)? == "true"
        };
        Ok(InputDispatchReceipt {
            consumed,
            scene_revision: self.scene.revision(),
        })
    }

    fn send_message(
        &mut self,
        data: &serde_json::Value,
        batch: Option<SyncSender<()>>,
    ) -> Result<Instant, String> {
        self.submit(
            Input::Call {
                name: c"__cavettoReceive",
                argument: data.to_string(),
            },
            batch,
        )
    }

    fn receive_message(&mut self, queued: Instant) -> Result<serde_json::Value, String> {
        let reply = self.receive(queued)?;
        #[cfg(feature = "node-compat")]
        if self.exit_code.is_some() {
            return Err("application exited before replying".into());
        }
        serde_json::from_str(&reply).map_err(|e| e.to_string())
    }

    fn send(&mut self, payload: Input) -> Result<Instant, String> {
        self.submit(payload, None)
    }

    fn submit(&mut self, payload: Input, batch: Option<SyncSender<()>>) -> Result<Instant, String> {
        #[cfg(feature = "node-compat")]
        if self.exit_code.is_some() {
            return Err("application exited".into());
        }
        // Transfer ownership for the turn instead of copying an entire Scene.
        let worker = self
            .worker
            .as_ref()
            .ok_or("failed application requires reload")?;
        let result = worker.send(std::mem::take(&mut self.scene), payload, batch);
        if result.is_err() {
            self.generation.retire();
            self.worker.take();
        }
        result
    }

    fn receive(&mut self, queued: Instant) -> Result<String, String> {
        // Each send/receive pair holds exclusive access to this instance.
        let worker = self.worker.as_ref().unwrap();
        match worker.receive(queued) {
            Ok(completed) => {
                self.thread_cpu = completed.thread_cpu;
                self.scene = completed.scene;
                #[cfg(feature = "node-compat")]
                if let Some(code) = completed.exit_code {
                    self.finish_exit(code);
                }
                completed.value
            }
            Err(error) => {
                // A thrown handler may already have changed JS state. Never
                // keep delivering events to a diverged VM and Scene.
                // Retain the identity only, so the host can recover via reload.
                self.generation.retire();
                self.worker.take();
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod storage_response_tests {
    use super::capability_response;
    use serde_json::json;

    #[test]
    fn storage_failures_are_redacted_without_reclassifying_authorization() {
        assert_eq!(capability_response("storage.app", Err("STORAGE_ERROR: synthetic private path or bytes".into())),
            json!({"status":"error","code":"STORAGE_ERROR"}));
        for denial in ["capability not declared by this release", "retired generation", "app permission revoked"] {
            assert_eq!(capability_response("storage.app", Err(denial.into())), json!({"status":"denied","error":denial}));
        }
        assert_eq!(capability_response("clipboard", Err("STORAGE_ERROR: other provider".into()))["status"], "denied");
        assert_eq!(capability_response("storage.app", Ok(json!({"key":"note","value":"saved"}))), json!({"key":"note","value":"saved"}));
    }
}
