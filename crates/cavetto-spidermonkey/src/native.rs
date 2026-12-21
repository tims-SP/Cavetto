#[cfg(feature = "node-compat")]
use super::node_server::{NodeServer, LISTEN_CAPABILITY, UNIX_LISTEN};
#[cfg(feature = "node-compat")]
use super::node_tasks::{NodeTasks, DNS_CAPABILITY, FS_CAPABILITY};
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
    network::HttpScope, CapabilityDescriptor, CapabilitySupport, GrantScope, CAP_NET_HTTP,
};
use cavetto_core::{
    execution::{Execution, SourceGeneration},
    storage::StorageSpaces,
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

pub(super) struct Host {
    execution: Execution,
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
        self.execution.invoke(capability, action, &args)
    }
}

struct Instance {
    target: Target,
    artifact_id: String,
    generation: SourceGeneration,
    worker: Option<Worker>,
    scene: Scene,
    sandbox_dir: PathBuf,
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

// SAFETY: Registered as the global SpiderMonkey build-id callback; it matches
// the C ABI, never touches the output pointer, and always reports success so
// SpiderMonkey accepts its built-in build id.
unsafe extern "C" fn cavetto_build_id_op(_build_id: *mut mozjs::jsapi::BuildIdCharVector) -> bool {
    true
}

fn shared_engine_handle() -> Result<JSEngineHandle, String> {
    let mut guard = SHARED_ENGINE
        .lock()
        .map_err(|_| "SpiderMonkey engine lock poisoned".to_string())?;
    if let Some(holder) = guard.as_ref() {
        return Ok(holder.0.handle());
    }
    // SAFETY: The shared engine mutex guarantees this process-global callback is
    // installed once before `JSEngine::init`, and `cavetto_build_id_op` matches
    // the C ABI without dereferencing its output parameter.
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
    // Workers must join before releasing their JSEngineHandle clones.
    instances: BTreeMap<u64, Instance>,
    engine: JSEngineHandle,
    cache: Arc<StencilCache>,
    cache_stats: Arc<Mutex<StencilCacheStats>>,
    next_instance: u64,
    spaces: StorageSpaces,
    turn_budget: Duration,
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
        let engine = shared_engine_handle()?;
        let version = spidermonkey::version();
        let cache = Arc::new(StencilCache::open(dir_opt(&spaces.system_root), &version)?);
        let cache_stats = Arc::new(Mutex::new(StencilCacheStats::default()));
        Ok(Self {
            instances: BTreeMap::new(),
            engine,
            cache,
            cache_stats,
            next_instance: 1,
            spaces,
            turn_budget,
            #[cfg(feature = "node-compat")]
            reactor: None,
            #[cfg(feature = "node-compat")]
            node_apps: None,
        })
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
        self.activate_in_sandbox(bundle, declarations, None)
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

    pub fn activate_in_sandbox(
        &mut self,
        bundle: Bundle,
        declarations: &[&str],
        sandbox: Option<PathBuf>,
    ) -> Result<Target, String> {
        let target = Target {
            instance: self.next_instance,
            generation: 1,
        };
        self.next_instance = self
            .next_instance
            .checked_add(1)
            .ok_or("instance id exhausted")?;
        self.start(target, bundle, declarations, sandbox)
    }

    /// Prepare the new generation before replacing the old one. Access is
    /// supplied afresh by the host and never inherited from the outgoing VM.
    pub fn reload(
        &mut self,
        old: Target,
        bundle: Bundle,
        declarations: &[&str],
    ) -> Result<Target, String> {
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
        self.start(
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
        self.start_inner(
            target,
            bundle,
            &["os.health", "storage.app"],
            sandbox_dir,
            Some((config, server_contexts, Vec::new())),
        )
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
        self.start_inner(
            Target { generation, ..old },
            bundle,
            &["os.health", "storage.app"],
            Some(sandbox_dir),
            Some((config, Vec::new(), Vec::new())),
        )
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

    fn start(
        &mut self,
        target: Target,
        bundle: Bundle,
        declarations: &[&str],
        sandbox_override: Option<PathBuf>,
    ) -> Result<Target, String> {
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
            self.start_inner(target, bundle, declarations, sandbox_override, config)
        }
        #[cfg(not(feature = "node-compat"))]
        {
            if bundle.requires_node() {
                return Err("Node application requires the node-compat host feature".into());
            }
            self.start_inner(target, bundle, declarations, sandbox_override)
        }
    }

    fn start_inner(
        &mut self,
        target: Target,
        bundle: Bundle,
        declarations: &[&str],
        sandbox_override: Option<PathBuf>,
        #[cfg(feature = "node-compat")] node_config: Option<NodeStartup>,
    ) -> Result<Target, String> {
        let previous = self
            .instances
            .get(&target.instance)
            .map(|old| old.generation.subject());
        let sandbox_dir = sandbox_override.unwrap_or_else(|| self.app_sandbox_dir(&bundle));
        let (generation, endpoint) = SourceGeneration::prepare(
            &bundle.artifact_id,
            &bundle.installation,
            bundle.version,
            previous,
            sandbox_dir.clone(),
            declarations,
        )?;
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
                gateway.grant_http_scopes(generation.subject().generation(), allowed)?;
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
            let node_files_root = sandbox_dir.join("storage").join("node-files");
            let tasks = NodeTasks::new(
                config.app_files.then_some(node_files_root.as_path()),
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
        let host = Host {
            execution: endpoint,
            #[cfg(feature = "node-compat")]
            node,
        };
        let artifact_id = bundle.artifact_id.clone();
        let (worker, startup) = Worker::start(
            self.engine.clone(),
            bundle,
            host,
            self.turn_budget,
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
        }
        self.instances.insert(target.instance, app);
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
            #[cfg(feature = "node-compat")]
            if self.node_exit_code(target)?.is_some() {
                return Err("application exited before replying".into());
            }
            serde_json::from_str(&reply).map_err(|e| e.to_string())
        })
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
        #[cfg(feature = "node-compat")]
        if app.exit_code.is_some() {
            return Err("application exited".into());
        }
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
                #[cfg(feature = "node-compat")]
                if let Some(code) = completed.exit_code {
                    app.finish_exit(code);
                }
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
