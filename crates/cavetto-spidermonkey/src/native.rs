use super::spidermonkey::{self, Input, Worker};
use super::{encode_events, Bundle};
use cavetto_capability_gateway::{
    default_host_backend, CapabilityBackend, DynamicPermissionEngine,
};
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
}

pub struct Core {
    // Workers must join before dropping the process-wide engine.
    instances: BTreeMap<u64, Instance>,
    engine: JSEngine,
    next_instance: u64,
    data_root: PathBuf,
    turn_budget: Duration,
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
        if self.lookup(old)?.artifact_id != bundle.artifact_id {
            return Err("reload cannot change application identity".into());
        }
        let generation = old
            .generation
            .checked_add(1)
            .ok_or("generation exhausted")?;
        self.start(Target { generation, ..old }, bundle, access)
    }

    fn start(
        &mut self,
        target: Target,
        bundle: Bundle,
        access: HostAccess,
    ) -> Result<Target, String> {
        let app_dir = self.data_root.join(format!(
            "{:x}",
            Sha256::digest(bundle.artifact_id.as_bytes())
        ));
        let permissions = Arc::new(DynamicPermissionEngine::new(None, None)?);
        let host = Host {
            access,
            backend: default_host_backend(app_dir, permissions)?,
            context: ExecutionContext {
                runtime_process_instance_id: format!("core-{}", std::process::id()),
                session_id: format!("{}-{}", bundle.artifact_id, target.instance),
                generation_id: format!("{}-{}", target.instance, target.generation),
                operation_id: None,
                scenario_run_id: None,
                trace_id: format!("activation-{}-{}", target.instance, target.generation),
                current_span_id: None,
            },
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
