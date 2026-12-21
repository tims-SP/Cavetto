//! Connect the regular GPUI and Dev Runtime control paths to an actual Runtime instance.
use super::{
    js_queue, mobile_bundles::*, BundleSource, JsCmd, JsQueue, RuntimeBundle, SharedHostState,
};
use cavetto_spidermonkey::{Bundle, Runtime, Target};
use cavetto_runtime::InspectorRegistry;
use cavetto_foundation::{Sources, Workspace};
use cavetto_scene_mutation::{
    contract::{EventPhase, HostEvent},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Value};
use std::{
    ffi::CStr,
    fs,
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

impl BundleSource {
    pub fn load_bundle(&self) -> Result<RuntimeBundle, String> {
        let (manifest, source) = match self {
            Self::Installed { session, feed } => {
                let extra = session
                    .skin("shell-deck")?
                    .map(|(s, m)| vec![("shell-deck", s, m)])
                    .unwrap_or_default();
                return Sources::installed_with_skins(session.sources()?, extra, feed)
                    .map(RuntimeBundle::Foundation);
            }
            Self::Foundation {
                dist,
                profile,
                feed,
            } => {
                return Sources::load(dist, profile, feed).map(RuntimeBundle::Foundation);
            }
            Self::FilePath { path, .. } => {
                let mut manifest = path.as_os_str().to_owned();
                manifest.push(".manifest.json");
                let source =
                    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
                let manifest = fs::read_to_string(manifest)
                    .map_err(|e| format!("{} manifest: {e}", path.display()))?;
                (manifest, source)
            }
            Self::EmbeddedFramework { framework } => {
                if framework == "foundation" {
                    return Sources::from_embedded(
                        [
                            (SHELL_MANIFEST, SHELL_JS),
                            (READER_MANIFEST, READER_JS),
                            (BOARD_MANIFEST, BOARD_JS),
                            (FILES_MANIFEST, FILES_JS),
                            (HOME_MANIFEST, HOME_JS),
                            (IMAGES_MANIFEST, IMAGES_JS),
                            (BOOKS_MANIFEST, BOOKS_JS),
                            (VIDEO_MANIFEST, VIDEO_JS),
                        ],
                        FEED_XML,
                    )
                    .map(RuntimeBundle::Foundation);
                }
                let (manifest, source) = match framework.as_str() {
                    "solid" => (SOLID_MANIFEST, SOLID_JS),
                    "uikit" => (UIKIT_MANIFEST, UIKIT_JS),
                    _ => return Err(format!("unknown embedded framework {framework}")),
                };
                if manifest.is_empty() || source.is_empty() {
                    return Err(format!("missing embedded {framework} source or manifest"));
                }
                (
                    String::from_utf8(manifest.to_vec()).map_err(|e| e.to_string())?,
                    String::from_utf8(source.to_vec()).map_err(|e| e.to_string())?,
                )
            }
        };
        Bundle::from_trusted_manifest(&manifest, source).map(RuntimeBundle::App)
    }
}

// The worker must rendezvous with the waiting Host before changing targets.
// Dropping the receiver on timeout makes a late send fail, even when the
// candidate was already being prepared. From commit onward, DevRuntime must
// receive the worker's actual decision before advancing its session generation.
pub(super) fn wait_for_reload(
    prepared: mpsc::Receiver<()>,
    result: mpsc::Receiver<Result<u64, String>>,
    timeout: Duration,
) -> Result<u64, String> {
    match prepared.recv_timeout(timeout) {
        Err(mpsc::RecvTimeoutError::Timeout) => Err("hot reload timed out before commit".into()),
        Err(mpsc::RecvTimeoutError::Disconnected) => result
            .recv()
            .map_err(|_| "JS worker exited before reload commit")?,
        Ok(()) => result
            .recv()
            .map_err(|_| "JS worker exited during reload commit, outcome unknown")?,
    }
}

type Inspector = Arc<Mutex<Option<Arc<InspectorRegistry>>>>;
type InspectorUpdates = Vec<(String, Value)>;

struct App {
    core: Runtime,
    target: Target,
    workspace: Option<Workspace>,
    data_root: PathBuf,
    generation: u64,
    shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    wake: async_channel::Sender<()>,
    inspector: Inspector,
    debug_ctrl: Option<Arc<Mutex<Option<cavetto_spidermonkey::DebugControl>>>>,
}

fn inspector_updates_for(core: &mut Runtime, target: Target) -> Result<InspectorUpdates, String> {
    let updates = core.dev_call(target, c"__cavettoTakeInspectorUpdates", Value::Null)?;
    serde_json::from_str(&updates).map_err(|e| e.to_string())
}

impl App {
    fn scene(&self) -> Result<&Scene, String> {
        match &self.workspace {
            Some(app) => Ok(app.scene()),
            None => self.core.scene(self.target),
        }
    }

    /// Record worker-side publication failures through the shared host telemetry instead of stderr.
    fn record_publish_error(&self, error: String) {
        let mut state = self.shared.0.lock();
        state.failed_publishes = state.failed_publishes.saturating_add(1);
        state.last_publish_error = Some(error);
    }

    fn next_command(&mut self, rx: &js_queue::Commands) -> Option<JsCmd> {
        while let Some(workspace) = self.workspace.as_mut().filter(|w| w.saving()) {
            match workspace.poll(&mut self.core) {
                Ok(true) => {
                    if let Err(error) = self.publish(None) {
                        self.record_publish_error(error);
                    }
                    // Progress can arrive before the terminal receipt. Keep
                    // polling without waiting for another user command.
                    if !self.workspace.as_ref().is_some_and(Workspace::saving) {
                        break;
                    }
                }
                Err(error) => {
                    self.record_publish_error(error);
                    if !self.workspace.as_ref().is_some_and(Workspace::saving) {
                        break;
                    }
                }
                Ok(false) => {}
            }
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(command) => return Some(command),
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
            }
        }
        rx.recv().ok()
    }

    fn inspector_updates(&mut self, target: Target) -> Result<InspectorUpdates, String> {
        if self.inspector.lock().is_none() {
            return Ok(Vec::new());
        }
        inspector_updates_for(&mut self.core, target)
    }

    fn publish(&mut self, start: Option<Instant>) -> Result<(), String> {
        let timing = start.map(|t| (t, t.elapsed().as_micros() as u64));
        let updates = self.inspector_updates(self.target)?;
        self.publish_scene(self.scene()?, updates, timing);
        Ok(())
    }

    fn publish_scene(
        &self,
        scene: &Scene,
        updates: InspectorUpdates,
        timing: Option<(Instant, u64)>,
    ) {
        let inspector = self.inspector.lock().clone();
        if let Some(registry) = inspector {
            for (module, value) in updates {
                registry.register_module(
                    module,
                    "application_provider",
                    &format!("gen-{}", self.generation),
                    value,
                    "live SpiderMonkey inspector",
                );
            }
        }
        super::publish(&self.shared, scene, self.generation, |state| {
            if let Some((start, us)) = timing {
                state.time_dispatch(start, us);
            }
        });
        let _ = self.wake.try_send(());
    }

    fn call(&mut self, name: &'static CStr, input: Value) -> Result<Value, String> {
        let start = Instant::now();
        let response = self.core.dev_call(self.target, name, input)?;
        self.publish(Some(start))?;
        serde_json::from_str(&response).map_err(|e| e.to_string())
    }

    fn reload(
        &mut self,
        bundle: RuntimeBundle,
        generation: u64,
        commit: &mpsc::SyncSender<()>,
    ) -> Result<u64, String> {
        if generation != self.generation + 1 {
            return Err("stale reload generation".into());
        }
        let authorize = || commit.send(()).map_err(|_| "hot reload cancelled");
        match bundle {
            RuntimeBundle::App(bundle) if self.workspace.is_none() => {
                // Runtime::reload owns the entire single-instance replacement.
                authorize()?;
                self.target = self
                    .core
                    .reload(self.target, bundle, &[])?;
                if let Some(ref holder) = self.debug_ctrl {
                    *holder.lock() = self.core.debug_control(self.target).ok();
                }
                self.generation = generation;
                self.publish(None)?;
                Ok(self.scene()?.revision())
            }
            RuntimeBundle::Foundation(sources) if self.workspace.is_some() => {
                let App {
                    ref mut core,
                    ref mut workspace,
                    ref inspector,
                    ..
                } = *self;
                let ws = workspace.as_mut().unwrap();
                let has_inspector = inspector.lock().is_some();
                let updates = ws.reload_with(core, sources, |rt, shell_target| {
                    let updates = if has_inspector {
                        inspector_updates_for(rt, shell_target)?
                    } else {
                        Vec::new()
                    };
                    authorize()?;
                    Ok(updates)
                })?;
                self.target = ws.shell();
                if let Some(ref holder) = self.debug_ctrl {
                    *holder.lock() = self.core.debug_control(self.target).ok();
                }
                self.generation = generation;
                let rev = ws.scene().revision();
                let scene_clone = ws.scene().clone();
                self.publish_scene(&scene_clone, updates, None);
                Ok(rev)
            }
            _ => Err("reload cannot replace the host role".into()),
        }
    }

    fn handle(&mut self, command: JsCmd) {
        match command {
            #[cfg(feature = "node-compat")]
            JsCmd::NodeReady(target) => {
                let previous = self.core.scene(target).ok().map(Scene::revision);
                let pumped = self.core.pump_node_ready(target).and_then(|ready| {
                    if !ready || previous == Some(self.core.scene(target)?.revision()) {
                        return Ok(());
                    }
                    if let Some(workspace) = &mut self.workspace {
                        workspace.sync_node_scene(&self.core, target)?;
                    }
                    self.publish(None)
                });
                if let Err(error) = pumped {
                    self.record_publish_error(error);
                }
            }
            JsCmd::DispatchEvents {
                generation,
                events,
                reply,
            } => {
                let started = Instant::now();
                let out = if generation != self.generation {
                    self.shared.0.lock().stale_dispatches += 1;
                    Err("stale input generation".into())
                } else {
                    let result = match &mut self.workspace {
                        Some(workspace) => workspace.dispatch(&mut self.core, &events),
                        None => self.core.dispatch(self.target, &events),
                    };
                    let result = result.and_then(|_| self.publish(Some(started)));
                    if result.is_err() {
                        self.shared.0.lock().failed_dispatches += 1;
                    }
                    result
                };
                if let Some(reply) = reply {
                    let _ = reply.send(out);
                }
            }
            JsCmd::HotReload {
                bundle,
                new_gen,
                commit,
                reply,
            } => {
                let _ = reply.send(self.reload(bundle, new_gen, &commit));
            }
            JsCmd::EvalSource {
                source,
                source_url,
                reply,
            } => {
                let start = Instant::now();
                let out = self.core.dev_eval(self.target, source, &source_url);
                let _ = reply.send(self.publish(Some(start)).and(out));
            }
            JsCmd::ReadProviders { provider_id, reply } => {
                let _ = reply.send(self.call(c"__cavettoReadProviders", json!(provider_id)));
            }
            JsCmd::EditProvider {
                provider_id,
                field,
                value,
                reply,
            } => {
                let _ = reply.send(self.call(
                    c"__cavettoEditProvider",
                    json!({"providerId":provider_id, "field":field, "value":value}),
                ));
            }
            JsCmd::DispatchStoreAction {
                store_id,
                action,
                reply,
            } => {
                let _ = reply.send(self.call(
                    c"__cavettoDispatchStoreAction",
                    json!({"storeId":store_id, "action":action}),
                ));
            }
            JsCmd::InstallHostOverride {
                kind,
                mut config,
                reply,
            } => {
                if let Some(map) = config.as_object_mut() {
                    map.entry("kind").or_insert(json!(kind));
                }
                let _ = reply.send(self.call(c"__cavettoInstallHostOverride", config));
            }
            JsCmd::RemoveHostOverride { id, reply } => {
                let _ = reply.send(
                    self.call(c"__cavettoRemoveHostOverride", json!({"id":id}))
                        .map(|_| ()),
                );
            }
            JsCmd::RunMatchedInit { reply } => {
                let res = (|| -> Result<bool, String> {
                    let scene = self.scene()?;
                    if scene.find_by_public_id("event-button").is_none() {
                        return Ok(false);
                    }
                    let ev = HostEvent {
                        event_id: 950_000,
                        event_type: "__cavetto_matched_init".to_string(),
                        target_node_id: 0,
                        public_id: None,
                        window_id: "main".to_string(),
                        scene_revision: scene.revision(),
                        frame_id: None,
                        phase: EventPhase::Target,
                        point: None,
                        key: None,
                        modifiers: None,
                        text: None,
                        value: None,
                        checked: None,
                        input_epoch: Some(1),
                        scroll_delta: None,
                        scroll_offset: None,
                        pointer_capture: false,
                        sequence: 0,
                        timestamp_monotonic_ns: 0,
                    };
                    self.core.dispatch_bench_step(self.target, &ev)?;
                    self.publish(None)?;
                    Ok(true)
                })();
                let _ = reply.send(res);
            }
            JsCmd::RunMatchedStep { step_index, reply } => {
                let res = (|| -> Result<(usize, u64), String> {
                    let scene = self.scene()?;
                    let before_ops = scene.operations();
                    let ev = HostEvent {
                        event_id: 950_000 + step_index as u64,
                        event_type: "__cavetto_matched_step".to_string(),
                        target_node_id: 0,
                        public_id: None,
                        window_id: "main".to_string(),
                        scene_revision: scene.revision(),
                        frame_id: None,
                        phase: EventPhase::Target,
                        point: None,
                        key: None,
                        modifiers: None,
                        text: None,
                        value: Some(json!(step_index)),
                        checked: None,
                        input_epoch: Some(1),
                        scroll_delta: None,
                        scroll_offset: None,
                        pointer_capture: false,
                        sequence: step_index as u64,
                        timestamp_monotonic_ns: (step_index as u64) * 1_000,
                    };
                    let start = Instant::now();
                    self.core.dispatch_bench_step(self.target, &ev)?;
                    let t0_to_t1 = start.elapsed().as_micros() as u64;
                    let after_ops = self.scene()?.operations();
                    self.publish(Some(start))?;
                    Ok((after_ops.saturating_sub(before_ops), t0_to_t1))
                })();
                let _ = reply.send(res);
            }
            JsCmd::SetBreakpoint { file, line, reply } => {
                let res = self
                    .core
                    .debug_control(self.target)
                    .and_then(|ctrl| ctrl.set_breakpoint(&file, line))
                    .and_then(|()| self.core.debug_sync(self.target));
                let _ = reply.send(res);
            }
            JsCmd::DebugSync => {
                let _ = self.core.debug_sync(self.target);
            }
            JsCmd::StorageUsage { reply } => {
                let res = match &self.workspace {
                    Some(ws) => ws.storage_usage(),
                    None => {
                        let base = self.data_root.parent().unwrap_or(&self.data_root);
                        let sys = base.join("system");
                        let sbx = base.join("sandboxes");
                        let home = base.join("home");
                        Ok(json!({
                            "spaces": [
                                format!("system:{}", sys.display()),
                                format!("app_sandbox:{}", sbx.display()),
                                format!("cavetto_home:{}", home.display()),
                            ],
                            "system": { "root": sys, "metadata_bytes": 0, "cache_bytes": 0, "total_bytes": 0 },
                            "app_sandboxes": [],
                            "cavetto_home": { "root": home, "total_bytes": 0, "file_count": 0, "entries": [] },
                            "host_directory_sync_supported": false,
                            "host_directory_sync_note": "UNSUPPORTED_CAPABILITY: host-directory sync is deferred to avoid duplicate copies and stale references"
                        }))
                    }
                };
                let _ = reply.send(res);
            }
            JsCmd::StorageCleanup { scope, app, reply } => {
                let res = match &mut self.workspace {
                    Some(ws) => {
                        let out = ws.cleanup_storage(&scope, app.as_deref());
                        if out.is_ok() {
                            let _ = self.publish(None);
                        }
                        out
                    }
                    None => Err("storage.cleanup requires an active foundation workspace".into()),
                };
                let _ = reply.send(res);
            }
            JsCmd::StorageExportHome {
                dest_dir,
                paths,
                reply,
            } => {
                let res = match &self.workspace {
                    Some(ws) => ws.export_home(&dest_dir, paths.as_deref()),
                    None => Err("storage.export requires an active foundation workspace".into()),
                };
                let _ = reply.send(res);
            }
            JsCmd::StorageUninstall { app, level, reply } => {
                let res = match &mut self.workspace {
                    Some(ws) => {
                        let out = ws.uninstall_app(&app, &level);
                        if out.is_ok() {
                            let _ = self.publish(None);
                        }
                        out
                    }
                    None => Err("storage.uninstall requires an active foundation workspace".into()),
                };
                let _ = reply.send(res);
            }
        }
    }
}

pub(super) fn spawn(
    bundle: RuntimeBundle,
    data_root: PathBuf,
    shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    wake: async_channel::Sender<()>,
    inspector: Inspector,
    debug_ctrl: Option<Arc<Mutex<Option<cavetto_spidermonkey::DebugControl>>>>,
) -> Result<(JsQueue, String, std::thread::JoinHandle<()>), String> {
    let (tx, rx) = js_queue::channel();
    #[cfg(feature = "node-compat")]
    let notify = tx.node_waker();
    let (ready, startup) = mpsc::sync_channel(1);
    let owner = std::thread::Builder::new()
        .name("cavetto-core".into())
        .spawn(move || {
            let start = || -> Result<App, String> {
                let system_root = data_root.parent().unwrap_or(&data_root).join("system");
                let root = data_root.join("foundation");
                let mut core = Runtime::new(system_root.clone(), Duration::from_secs(3))?;
                #[cfg(feature = "node-compat")]
                core.configure_node_apps(
                    |_| {
                        Some(cavetto_spidermonkey::NodeConfig::sandboxed(include_str!(
                            "../../../tools/node-compat/dist/bootstrap.js"
                        )))
                    },
                    notify,
                );
                let (workspace, target) = match bundle {
                    RuntimeBundle::App(bundle) => {
                        (None, core.activate(bundle, &[])?)
                    }
                    RuntimeBundle::Foundation(sources) => {
                        let app = Workspace::start_with_system(&mut core, sources, root, system_root)?;
                        let target = app.shell();
                        (Some(app), target)
                    }
                };
                if let Some(ref holder) = debug_ctrl {
                    *holder.lock() = core.debug_control(target).ok();
                }
                let mut app = App {
                    core,
                    target,
                    workspace,
                    data_root,
                    generation: 1,
                    shared,
                    wake,
                    inspector,
                    debug_ctrl,
                };
                app.publish(None)?;
                Ok(app)
            };
            match start() {
                Ok(mut app) => {
                    let _ = ready.send(Ok(app.core.engine_version()));
                    while let Some(command) = app.next_command(&rx) {
                        app.handle(command);
                    }
                    if let Some(ref holder) = app.debug_ctrl {
                        holder.lock().take();
                    }
                    if let Some(workspace) = app.workspace.take() {
                        workspace.close(&mut app.core);
                    }
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            }
        })
        .map_err(|e| e.to_string())?;
    match startup.recv() {
        Ok(Ok(version)) => Ok((tx, version, owner)),
        Ok(Err(message)) => {
            let _ = owner.join();
            Err(message)
        }
        Err(_) => {
            let _ = owner.join();
            Err("SpiderMonkey startup failed".into())
        }
    }
}

#[cfg(test)]
mod reload_tests {
    use super::{mpsc, wait_for_reload, Duration};

    #[test]
    fn late_candidate_cannot_obtain_commit_permission() {
        let (commit, prepared) = mpsc::sync_channel(0);
        let (_reply, result) = mpsc::channel();
        assert_eq!(
            wait_for_reload(prepared, result, Duration::ZERO),
            Err("hot reload timed out before commit".into())
        );
        assert!(commit.send(()).is_err());
    }

    #[test]
    fn rejection_preserves_the_preparation_error() {
        let (commit, prepared) = mpsc::sync_channel(0);
        let (reply, result) = mpsc::channel();
        reply.send(Err("save in progress".into())).unwrap();
        drop(commit);
        assert_eq!(
            wait_for_reload(prepared, result, Duration::from_secs(1)),
            Err("save in progress".into())
        );
    }

    #[test]
    fn authorized_reload_uses_the_actual_worker_result() {
        for decision in [Some(Ok(17)), Some(Err("invalid bundle".to_owned())), None] {
            let (commit, prepared) = mpsc::sync_channel(0);
            let (reply, result) = mpsc::channel();
            let expected = decision.clone().unwrap_or_else(|| {
                Err("JS worker exited during reload commit, outcome unknown".into())
            });
            let worker = std::thread::spawn(move || {
                commit.send(()).unwrap();
                if let Some(value) = decision {
                    reply.send(value).unwrap();
                }
            });
            assert_eq!(
                wait_for_reload(prepared, result, Duration::from_secs(5)),
                expected
            );
            worker.join().unwrap();
        }
    }
}

#[cfg(all(
    test,
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
mod responsiveness {
    use super::*;
    use sha2::{Digest, Sha256};

    fn bundle() -> RuntimeBundle {
        let source = r#"
            globalThis.received = [];
            globalThis.__cavettoDispatchEvent = ([{value}]) => {
                if (value.phase === 'cancel') throw Error('IR dispatch failed');
                received.push([value.phase, value.position[0]]);
            };
            cavettoEmit(JSON.stringify([
                ["create", 1, "fragment", "", ""],
                ["create", 2, "element", "box", ""],
                ["event", 2, "drag", true],
                ["insert", 1, 2, null],
                ["create", 3, "element", "label", ""],
                ["insert", 2, 3, null]
            ]));
        "#;
        let manifest = json!({
            "artifact_id": "responsiveness",
            "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
        });
        RuntimeBundle::App(
            Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap(),
        )
    }

    #[cfg(feature = "node-compat")]
    #[test]
    fn idle_node_callback_publishes_without_input() {
        let source = r#"
            cavettoEmit(JSON.stringify([
                ["create",1,"fragment","",""], ["create",2,"text","","pending"], ["insert",1,2,null]
            ]));
            setImmediate(async () => {
                const fs = require("node:fs/promises");
                await fs.writeFile("answer", "ready");
                cavettoEmit(JSON.stringify([["text",2,await fs.readFile("answer", "utf8")]]));
            });
        "#;
        let manifest = json!({
            "artifact_id": "idle-node",
            "node_compat": true,
            "artifact_digest": format!("{:x}", Sha256::digest(source)),
        });
        let bundle = Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap();
        let root = std::env::temp_dir().join(format!("cavetto-node-{}", uuid::Uuid::new_v4()));
        let shared = Arc::new((Mutex::new(SharedHostState::default()), Condvar::new()));
        let (wake, _rx) = async_channel::bounded(1);
        let (tx, _, owner) = spawn(
            RuntimeBundle::App(bundle),
            root.join("app"),
            shared.clone(),
            wake,
            Arc::new(Mutex::new(None)),
            None,
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut state = shared.0.lock();
        while state.scene.text_content(1) != "ready" {
            assert!(
                !shared.1.wait_until(&mut state, deadline).timed_out(),
                "idle Node publication failed: {:?}",
                state.last_publish_error
            );
        }
        drop(state);
        tx.close();
        owner.join().unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    // A process owns a single Runtime. Exercise the real owner, including fault
    // recovery, in one test. Unlike Hermes, a throwing event retires this VM.
    #[test]
    fn inspector_stall_preserves_motion_order_jobs_and_atomic_publication() {
        let root = std::env::temp_dir().join(format!("cavetto-ir-{}", uuid::Uuid::new_v4()));
        let shared = Arc::new((Mutex::new(SharedHostState::default()), Condvar::new()));
        let (wake, rx) = async_channel::bounded(1);
        let inspector = Arc::new(Mutex::new(None));
        let (tx, _, owner) = spawn(
            bundle(),
            root.clone(),
            shared.clone(),
            wake,
            inspector.clone(),
            None,
        )
        .unwrap();
        let timeout = Duration::from_secs(3);
        let eval = |source: &str| {
            let (reply, result) = mpsc::channel();
            tx.send(JsCmd::EvalSource {
                source: source.into(),
                source_url: "ir-turn.js".into(),
                reply,
            })
            .unwrap();
            result
        };
        let initial = shared.0.lock().scene.clone();
        let mut event_seq = 0u64;
        let start_t = Instant::now();
        let mut send = |phase: &str, position: u64, reply| {
            let events = cavetto_scene_mutation::ui_backend::build_dispatch_chain(
                &initial,
                2,
                "drag",
                "test",
                None,
                None,
                None,
                Some(json!({"phase":phase,"position":[position,0]})),
                None,
                0,
                &mut event_seq,
                None,
                true,
                start_t.elapsed().as_nanos() as u64,
            );
            tx.send(JsCmd::DispatchEvents {
                generation: 1,
                events,
                reply,
            })
            .unwrap();
        };
        let guard = inspector.lock();
        send("start", 0, None);
        for x in 1..=4096 {
            send("move", x, None);
        }
        send("end", 4097, None);
        assert_eq!(tx.telemetry()["coalesced_observations"], 4095);
        assert!(tx.telemetry()["peak"].as_u64().unwrap() <= 3);
        drop(guard);
        let read = "JSON.stringify(received)";
        assert_eq!(
            eval(read).recv_timeout(timeout).unwrap().unwrap(),
            r#"[["start",0],["move",4096],["end",4097]]"#
        );

        // The owner blocks on inspector publication, outside the paint lock.
        // SpiderMonkey has no timer API. A nested job must complete before
        // the next control turn, even with 16 queued behind the inspector.
        let guard = inspector.lock();
        let first = eval(
            r#"
            globalThis.fired = 0;
            Promise.resolve().then(() => queueMicrotask(() => {
                ++fired;
                cavettoEmit(JSON.stringify([
                    ["attr",2,"label","ready"], ["attr",3,"label","ready"]
                ]));
            }));
            "scheduled"
        "#,
        );
        let controls: Vec<_> = (0..16).map(|_| eval("JSON.stringify(fired)")).collect();
        assert!(matches!(
            first.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        assert!(shared
            .0
            .try_lock_for(Duration::from_millis(100))
            .unwrap()
            .scene
            .same_snapshot(&initial));
        drop(guard);
        first.recv_timeout(timeout).unwrap().unwrap();
        for result in controls {
            assert_eq!(result.recv_timeout(timeout).unwrap().unwrap(), "1");
        }
        let committed = shared.0.lock().scene.clone();
        assert_eq!(committed.node(2).unwrap().attrs["label"], "ready");
        assert_eq!(committed.node(3).unwrap().attrs["label"], "ready");
        assert_eq!(committed.revision(), initial.revision() + 1);
        assert_eq!(rx.len(), 1);

        // Use the current published revision, so the failure comes from the
        // JS handler rather than the Runtime's stale-scene admission check.
        let events = cavetto_scene_mutation::ui_backend::build_dispatch_chain(
            &committed,
            2,
            "drag",
            "test",
            None,
            None,
            None,
            Some(json!({"phase":"cancel","position":[4098,0]})),
            None,
            0,
            &mut event_seq,
            None,
            true,
            start_t.elapsed().as_nanos() as u64,
        );
        let (reply, result) = mpsc::channel();
        tx.send(JsCmd::DispatchEvents {
            generation: 1,
            events,
            reply: Some(reply),
        })
        .unwrap();
        let error = result.recv_timeout(timeout).unwrap().unwrap_err();
        assert!(error.contains("IR dispatch failed"), "{error}");
        assert_eq!(shared.0.lock().failed_dispatches, 1);
        assert!(eval(read).recv_timeout(timeout).unwrap().is_err());

        let (reply, result) = mpsc::channel();
        let (commit, prepared) = mpsc::sync_channel(0);
        tx.send(JsCmd::HotReload {
            bundle: bundle(),
            new_gen: 2,
            commit,
            reply,
        })
        .unwrap();
        wait_for_reload(prepared, result, timeout).unwrap();
        assert_eq!(eval(read).recv_timeout(timeout).unwrap().unwrap(), "[]");
        assert_eq!(shared.0.lock().generation, 2);
        assert_eq!(tx.telemetry()["pending"], 0);
        drop(tx);
        owner.join().unwrap();
        assert_eq!(Arc::strong_count(&shared), 1);
        if root.exists() {
            fs::remove_dir_all(root).unwrap();
        }
    }
}
