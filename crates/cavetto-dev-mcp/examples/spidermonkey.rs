//! Linux-only headless acceptance target for the real dev CLI and HTTP Runtime.
//! See tools/e2e/run-spidermonkey-cli.py. No UI, debugger or GPU emulation.
use cavetto_capability_gateway::{DynamicPermissionEngine, LinuxHostBackend, NetworkGateway};
use cavetto_dev_mcp::{spawn_http_server, RemoteEndpointConfig};
use cavetto_dev_runtime::{
    write_ready_descriptor, DebugTargetDescriptor, DevRuntimeCore, EngineIdentity, HostDriver,
    RuntimeReadyDescriptor, SessionState,
};
use cavetto_evidence_store::SqliteEvidenceStore;
use cavetto_scene_mutation::{contract::BoundsRect, Scene};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

struct Application {
    worker: Child,
    replies: BufReader<ChildStdout>,
    version: String,
    source: String,
    url: String,
    scene: Scene,
    generation: u64,
}

impl Drop for Application {
    fn drop(&mut self) {
        let _ = self.worker.kill();
        let _ = self.worker.wait();
    }
}

impl Application {
    fn load(path: &Path, generation: u64, source: &str, url: &str) -> Result<Self, String> {
        let mut worker = Command::new(path)
            .env_clear()
            .envs(std::env::vars_os().filter(|(k, _)| k == "LD_LIBRARY_PATH"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let replies = BufReader::new(worker.stdout.take().unwrap());
        let mut app = Self {
            worker,
            replies,
            version: String::new(),
            source: source.into(),
            url: url.into(),
            scene: Scene::default(),
            generation,
        };
        app.version = app.read_line()?.trim().into();
        app.eval(source, url)?;
        Ok(app)
    }

    fn read_line(&mut self) -> Result<String, String> {
        let mut line = String::new();
        if self
            .replies
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            return Err("SpiderMonkey worker exited or exceeded its time budget".into());
        }
        Ok(line)
    }

    fn eval(&mut self, source: &str, url: &str) -> Result<String, String> {
        let input = self.worker.stdin.as_mut().unwrap();
        write!(input, "{} {}\n{url}{source}", url.len(), source.len())
            .and_then(|_| input.flush())
            .map_err(|e| e.to_string())?;
        let mut reply: Value =
            serde_json::from_str(&self.read_line()?).map_err(|e| e.to_string())?;
        if reply["ok"] != true {
            return Err(format!("{url}: {}", reply["error"]));
        }
        let batches = reply
            .as_object_mut()
            .unwrap()
            .remove("batches")
            .ok_or("missing batches")?;
        for batch in batches.as_array().ok_or("invalid batches")? {
            self.scene
                .apply_batch(batch.as_array().ok_or("invalid batch")?)
                .map_err(|e| e.to_string())?;
        }
        Ok(reply.to_string())
    }
}

struct Host {
    path: PathBuf,
    session: SessionState,
    active: Mutex<Application>,
}

impl HostDriver for Host {
    fn live_capabilities(&self) -> cavetto_dev_runtime::LiveHostCapabilities {
        cavetto_dev_runtime::LiveHostCapabilities {
            eval: true,
            source_reload: true,
            ..Default::default()
        }
    }
    fn snapshot_scene(&self) -> Scene {
        self.active.lock().unwrap().scene.clone()
    }
    fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
        BTreeMap::new()
    }
    fn focused_node(&self) -> Option<u64> {
        None
    }
    fn frame_id(&self) -> Option<String> {
        None
    }
    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        Err("UNSUPPORTED_CAPABILITY: headless target".into())
    }
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        Ok(None)
    }
    fn step_or_continue_debugger(&self, _: &str) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: no paused-frame debugger".into())
    }
    fn target_descriptor(&self) -> DebugTargetDescriptor {
        let app = self.active.lock().unwrap();
        DebugTargetDescriptor {
            session_id: self.session.session_id.clone(),
            generation_id: format!("gen-{}", app.generation),
            process_instance_id: self.session.runtime_process_instance_id.clone(),
            framework: self.session.framework.clone(),
            engine: EngineIdentity::SpiderMonkey {
                engine_version: app.version.clone(),
                execution_mode: "native-headless".into(),
            },
            build_profile: self.session.build_profile.clone(),
            scope_debug_supported: false,
            source_breakpoints_supported: false,
        }
    }
    fn host_telemetry(&self) -> Value {
        json!({"headless": true, "worker_pid": self.active.lock().unwrap().worker.id()})
    }
    fn eval_source_in_scene(&self, source: &str, url: &str) -> Result<String, String> {
        self.active.lock().unwrap().eval(source, url)
    }
    fn reload_source(&self, source: &str, url: &str) -> Result<u64, String> {
        let mut active = self.active.lock().unwrap();
        let candidate = Application::load(&self.path, active.generation + 1, source, url)?;
        let revision = candidate.scene.revision();
        *active = candidate;
        Ok(revision)
    }
    fn trigger_hot_reload(&self) -> Result<u64, String> {
        let (source, url) = {
            let app = self.active.lock().unwrap();
            (app.source.clone(), app.url.clone())
        };
        self.reload_source(&source, &url)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("missing worker executable")?,
    );
    let session = SessionState::new("dev-cli", "linux-headless", "demo", "solid", "debug");
    let host = Host {
        active: Mutex::new(Application::load(&path, 1, "void 0", "bootstrap.js")?),
        path,
        session: session.clone(),
    };
    let dir = tempfile::tempdir()?;
    let store = Arc::new(SqliteEvidenceStore::open(
        dir.path().join("ev.sqlite"),
        dir.path().join("arts"),
    )?);
    let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone()))?);
    let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone()))?);
    let cap = Arc::new(LinuxHostBackend::new(
        dir.path().join("app"),
        perms.clone(),
    )?);
    let rt = DevRuntimeCore::new(session.clone(), store, perms, net, cap, Arc::new(host));
    let token = std::env::var("CAVETTO_DEV_RUNTIME_TOKEN")?;
    if token.is_empty() {
        return Err("a nonempty development token is required".into());
    }
    let config = RemoteEndpointConfig::loopback_dev(token, uuid::Uuid::new_v4().to_string());
    let executor = tokio::runtime::Runtime::new()?;
    let engine = rt.engine_name();
    let server = executor.block_on(spawn_http_server(rt, Arc::new(config), "127.0.0.1:0", None))?;
    let endpoint = format!("http://{}", server.addr);
    let ready = RuntimeReadyDescriptor::from_session(&session, engine, &endpoint, None, false);
    let paths = write_ready_descriptor(&ready, None)?;
    println!("{endpoint}");
    // The test runner closes stdin to stop the server and reap the JS worker.
    std::io::stdin().read_line(&mut String::new())?;
    for path in paths {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}
