#[cfg(feature = "node-compat")]
use super::node_server::{NodeServer, LISTEN_CAPABILITY};
#[cfg(feature = "node-compat")]
use super::node_tasks::{NodeTasks, DNS_CAPABILITY, FS_CAPABILITY};
use super::spidermonkey::{self, Input, Worker};
use super::{encode_events, Bundle};
#[cfg(feature = "node-compat")]
use super::{
    node_host::{NodeConfig, NodeHost, NodeObserver},
    node_io::{NodeIo, TCP_CAPABILITY},
};
use cavetto_capability_gateway::{
    default_host_backend, CapabilityBackend, DynamicPermissionEngine,
};
#[cfg(feature = "node-compat")]
use cavetto_capability_gateway::{CapabilityDescriptor, CapabilitySupport, GrantScope};
use cavetto_evidence_store::ExecutionContext;
use cavetto_scene_mutation::{contract::HostEvent, Scene};
use mozjs::rust::JSEngine;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Duration};

/// Identity is assigned by the host. JS never supplies an instance or generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    instance: u64,
    generation: u64,
}

#[derive(Clone, Copy, Default)]
pub struct HostAccess {
    /// Expose only the read-only os.health probe to this generation.
    pub os_health: bool,
}

pub(super) struct Host {
    context: ExecutionContext,
    backend: Arc<dyn CapabilityBackend>,
    access: HostAccess,
    #[cfg(feature = "node-compat")]
    pub(super) node: Option<std::cell::RefCell<NodeHost>>,
}

impl Host {
    pub(super) fn invoke(
        &self,
        capability: &str,
        action: &str,
    ) -> Result<serde_json::Value, String> {
        // No caller-supplied paths, credentials, grants or identity fields.
        if !self.access.os_health || (capability, action) != ("os.health", "probe") {
            return Err("capability denied".into());
        }
        self.backend
            .invoke(&self.context, capability, action, &serde_json::json!({}))
    }
}

struct Instance {
    target: Target,
    artifact_id: String,
    worker: Option<Worker>,
    scene: Scene,
    #[cfg(feature = "node-compat")]
    node: Option<NodeControl>,
}

#[cfg(feature = "node-compat")]
struct NodeControl {
    permissions: Arc<DynamicPermissionEngine>,
    context: ExecutionContext,
    observer: NodeObserver,
}

pub struct Core {
    // Workers must join before dropping the process-wide engine.
    instances: BTreeMap<u64, Instance>,
    engine: JSEngine,
    next_instance: u64,
    data_root: PathBuf,
    turn_budget: Duration,
    #[cfg(feature = "node-compat")]
    reactor: Option<tokio::runtime::Runtime>,
}

impl Core {
    pub fn new(data_root: PathBuf, turn_budget: Duration) -> Result<Self, String> {
        if turn_budget.is_zero() {
            return Err("a nonzero execution budget is required".into());
        }
        let engine = JSEngine::init().map_err(|e| format!("SpiderMonkey init failed: {e:?}"))?;
        Ok(Self {
            instances: BTreeMap::new(),
            engine,
            next_instance: 1,
            data_root,
            turn_budget,
            #[cfg(feature = "node-compat")]
            reactor: None,
        })
    }

    pub fn engine_version(&self) -> String {
        spidermonkey::version()
    }

    pub fn activate(&mut self, bundle: Bundle, access: HostAccess) -> Result<Target, String> {
        let target = Target {
            instance: self.next_instance,
            generation: 1,
        };
        self.next_instance = self
            .next_instance
            .checked_add(1)
            .ok_or("instance id exhausted")?;
        self.start(target, bundle, access)
    }

    /// Prepare the new generation before replacing the old one. Access is
    /// supplied afresh by the host and never inherited from the outgoing VM.
    pub fn reload(
        &mut self,
        old: Target,
        bundle: Bundle,
        access: HostAccess,
    ) -> Result<Target, String> {
        #[cfg(feature = "node-compat")]
        if self.lookup(old)?.node.is_some() {
            return Err("Node application requires explicit trusted reload configuration".into());
        }
        if self.lookup(old)?.artifact_id != bundle.artifact_id {
            return Err("reload cannot change application identity".into());
        }
        let generation = old
            .generation
            .checked_add(1)
            .ok_or("generation exhausted")?;
        self.start(Target { generation, ..old }, bundle, access)
    }

    #[cfg(feature = "node-compat")]
    pub fn activate_node_compat(
        &mut self,
        bundle: Bundle,
        config: NodeConfig,
    ) -> Result<Target, String> {
        let target = Target {
            instance: self.next_instance,
            generation: 1,
        };
        self.next_instance = self
            .next_instance
            .checked_add(1)
            .ok_or("instance id exhausted")?;
        self.start_inner(target, bundle, HostAccess::default(), Some(config))
    }
    #[cfg(feature = "node-compat")]
    pub fn reload_node_compat(
        &mut self,
        old: Target,
        bundle: Bundle,
        config: NodeConfig,
    ) -> Result<Target, String> {
        let app = self.lookup(old)?;
        if app.node.is_none() || app.artifact_id != bundle.artifact_id {
            return Err("reload requires same Node application identity".into());
        }
        let generation = old
            .generation
            .checked_add(1)
            .ok_or("generation exhausted")?;
        self.start_inner(
            Target { generation, ..old },
            bundle,
            HostAccess::default(),
            Some(config),
        )
    }
    #[cfg(feature = "node-compat")]
    pub fn node_observer(&self, target: Target) -> Result<NodeObserver, String> {
        Ok(self
            .lookup(target)?
            .node
            .as_ref()
            .ok_or("Node compatibility not installed")?
            .observer
            .clone())
    }
    #[cfg(feature = "node-compat")]
    pub fn revoke_node_network(&mut self, target: Target) -> Result<(), String> {
        let n = self
            .lookup(target)?
            .node
            .as_ref()
            .ok_or("Node compatibility not installed")?;
        n.permissions.deny_or_revoke(
            &n.context,
            TCP_CAPABILITY,
            true,
            "trusted host revoked TCP grant",
        )
    }
    #[cfg(feature = "node-compat")]
    pub fn revoke_node_capability(
        &mut self,
        target: Target,
        capability: &str,
    ) -> Result<(), String> {
        if !matches!(
            capability,
            FS_CAPABILITY | DNS_CAPABILITY | TCP_CAPABILITY | LISTEN_CAPABILITY
        ) {
            return Err("unknown Node capability".into());
        }
        let n = self
            .lookup(target)?
            .node
            .as_ref()
            .ok_or("Node compatibility not installed")?;
        n.permissions.deny_or_revoke(
            &n.context,
            capability,
            true,
            "trusted host revoked Node grant",
        )
    }
    /// Headless host waits for real reactor readiness; never call this on a UI thread.
    #[cfg(feature = "node-compat")]
    pub fn node_wait(&mut self, target: Target, timeout: Duration) -> Result<bool, String> {
        let observer = self.node_observer(target)?;
        if !observer.wait(timeout) {
            return Ok(false);
        }
        let started = std::time::Instant::now();
        let result = self.turn(
            target,
            Input::Call {
                name: c"__cavettoNodePump",
                argument: "null".into(),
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
        result?;
        Ok(true)
    }
    fn start(
        &mut self,
        target: Target,
        bundle: Bundle,
        access: HostAccess,
    ) -> Result<Target, String> {
        #[cfg(feature = "node-compat")]
        {
            self.start_inner(target, bundle, access, None)
        }
        #[cfg(not(feature = "node-compat"))]
        {
            self.start_inner(target, bundle, access)
        }
    }
    fn start_inner(
        &mut self,
        target: Target,
        bundle: Bundle,
        access: HostAccess,
        #[cfg(feature = "node-compat")] node_config: Option<NodeConfig>,
    ) -> Result<Target, String> {
        let app_dir = self.data_root.join(format!(
            "{:x}",
            Sha256::digest(bundle.artifact_id.as_bytes())
        ));
        let permissions = Arc::new(DynamicPermissionEngine::new(None, None)?);
        let context = ExecutionContext {
            runtime_process_instance_id: format!("core-{}", std::process::id()),
            session_id: format!("{}-{}", bundle.artifact_id, target.instance),
            generation_id: format!("{}-{}", target.instance, target.generation),
            operation_id: None,
            scenario_run_id: None,
            trace_id: format!("activation-{}-{}", target.instance, target.generation),
            current_span_id: None,
        };
        #[cfg(feature = "node-compat")]
        let (node, node_control) = if let Some(config) = node_config {
            if self.reactor.is_none() {
                self.reactor = Some(
                    tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                        .map_err(|e| e.to_string())?,
                );
            }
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
            if let Some(endpoint) = config.endpoint {
                permissions.grant(
                    &context,
                    TCP_CAPABILITY,
                    GrantScope::HostLocked {
                        hosts: vec![endpoint.to_string()],
                    },
                )?;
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
                permissions.grant(
                    &context,
                    LISTEN_CAPABILITY,
                    GrantScope::HostLocked {
                        hosts: vec![endpoint.to_string()],
                    },
                )?;
            }
            for (id, category, description, backend) in [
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
            if config.app_files {
                permissions.grant(&context, FS_CAPABILITY, GrantScope::Session)?;
            }
            if !config.dns_hosts.is_empty() {
                permissions.grant(
                    &context,
                    DNS_CAPABILITY,
                    GrantScope::HostLocked {
                        hosts: config.dns_hosts.clone(),
                    },
                )?;
            }
            let io = NodeIo::new(
                self.reactor.as_ref().unwrap().handle().clone(),
                permissions.clone(),
                context.clone(),
                config.endpoint,
                &config.ca_pem,
            )?;
            let observer =
                NodeObserver::new(&io, permissions.clone(), context.generation_id.clone());
            let root = app_dir.join("node-files");
            let tasks = NodeTasks::new(
                config.app_files.then_some(root.as_path()),
                permissions.clone(),
                context.clone(),
                self.reactor.as_ref().unwrap().handle().clone(),
                io.wake.clone(),
                io.metrics.clone(),
            )?;
            let server = NodeServer::new(
                self.reactor.as_ref().unwrap().handle().clone(),
                permissions.clone(),
                context.clone(),
                config.listen,
                config.server_identity.clone(),
                io.wake.clone(),
                io.metrics.clone(),
            );
            let node = NodeHost::new(config, io, tasks, server);
            (
                Some(std::cell::RefCell::new(node)),
                Some(NodeControl {
                    permissions: permissions.clone(),
                    context: context.clone(),
                    observer,
                }),
            )
        } else {
            (None, None)
        };
        let host = Host {
            access,
            backend: default_host_backend(app_dir, permissions)?,
            context,
            #[cfg(feature = "node-compat")]
            node,
        };
        let artifact_id = bundle.artifact_id.clone();
        let (worker, scene) = Worker::start(self.engine.handle(), bundle, host, self.turn_budget)?;
        self.instances.insert(
            target.instance,
            Instance {
                target,
                artifact_id,
                worker: Some(worker),
                scene,
                #[cfg(feature = "node-compat")]
                node: node_control,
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

    /// Deliver a JSON message to the installed provider's fixed entry point.
    /// The provider cannot take this route to address a peer or select a grant.
    pub fn message(
        &mut self,
        target: Target,
        data: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let reply = self.turn(
            target,
            Input::Call {
                name: c"__cavettoReceive",
                argument: data.to_string(),
            },
        )?;
        serde_json::from_str(&reply).map_err(|e| e.to_string())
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
        match worker.dispatch(std::mem::take(&mut app.scene), payload) {
            Ok(completed) => {
                app.scene = completed.scene;
                completed.value
            }
            Err(error) => {
                // A thrown handler may already have changed JS state. Never
                // keep delivering events to a diverged VM and Scene.
                // Retain the identity only, so the host can recover via reload.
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
