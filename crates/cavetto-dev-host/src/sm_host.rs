//! Connect the regular GPUI and Dev Runtime control paths to an actual Core instance.
use super::{mobile_bundles::*, BundleSource, JsCmd, RuntimeBundle, SharedHostState};
use cavetto_core::{Bundle, Core, HostAccess, Target};
use cavetto_dev_runtime::InspectorRegistry;
use cavetto_foundation::{Sources, Workspace};
use cavetto_scene_mutation::Scene;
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
                return Sources::installed(session.sources()?, feed).map(RuntimeBundle::Foundation);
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
    core: Core,
    target: Target,
    workspace: Option<Workspace>,
    root: PathBuf,
    generation: u64,
    shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    wake: async_channel::Sender<()>,
    inspector: Inspector,
}

impl App {
    fn scene(&self) -> Result<&Scene, String> {
        match &self.workspace {
            Some(app) => Ok(app.scene()),
            None => self.core.scene(self.target),
        }
    }

    fn next_command(&mut self, rx: &mpsc::Receiver<JsCmd>) -> Option<JsCmd> {
        while let Some(workspace) = self.workspace.as_mut().filter(|w| w.saving()) {
            match workspace.poll(&mut self.core) {
                Ok(true) => {
                    if let Err(error) = self.publish(None) {
                        eprintln!("Task publication: {error}");
                    }
                    // Progress can arrive before the terminal receipt. Keep
                    // polling without waiting for another user command.
                    if !self.workspace.as_ref().is_some_and(Workspace::saving) {
                        break;
                    }
                }
                Err(error) => {
                    eprintln!("Save completion: {error}");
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
        let updates = self
            .core
            .dev_call(target, c"__cavettoTakeInspectorUpdates", Value::Null)?;
        serde_json::from_str(&updates).map_err(|e| e.to_string())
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
        let (lock, signal) = &*self.shared;
        let mut g = lock.lock();
        if self.generation != g.generation {
            g.generation = self.generation;
            g.bounds_by_node.clear();
            g.local_bounds_by_node.clear();
            g.transforms_by_node.clear();
            g.focused_node = None;
            g.painted_scene = None;
            g.painted_bounds.clear();
            g.painted_focused = None;
            g.painted_scene_rev = 0;
            g.painted_generation = 0;
            g.last_timing_rev = 0;
            g.pending_render_at = None;
        }
        g.scene = scene.clone();
        if let Some((start, us)) = timing {
            g.js_dispatch_seq += 1;
            g.last_t0_to_t1_us = us;
            g.pending_render_at = Some((start, us, scene.revision()));
        }
        signal.notify_all();
        drop(g);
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
                // Core::reload owns the entire single-instance replacement.
                authorize()?;
                self.target = self
                    .core
                    .reload(self.target, bundle, HostAccess::default())?;
                self.generation = generation;
                self.publish(None)?;
                Ok(self.scene()?.revision())
            }
            RuntimeBundle::Foundation(sources) if self.workspace.is_some() => {
                if self.workspace.as_ref().is_some_and(|w| w.saving()) {
                    return Err("save in progress".into());
                }
                let next = Workspace::start(&mut self.core, sources, self.root.clone())?;
                // Finish fallible JS work while the old workspace still owns
                // the scene. Do not expose candidate inspector handles yet.
                let updates = self.inspector_updates(next.shell()).and_then(|updates| {
                    authorize()?;
                    Ok(updates)
                });
                let updates = match updates {
                    Ok(updates) => updates,
                    Err(error) => {
                        next.close(&mut self.core);
                        return Err(error);
                    }
                };
                self.target = next.shell();
                self.generation = generation;
                let rev = next.scene().revision();
                self.publish_scene(next.scene(), updates, None);
                if let Some(old) = self.workspace.replace(next) {
                    old.close(&mut self.core);
                }
                Ok(rev)
            }
            _ => Err("reload cannot replace the host role".into()),
        }
    }

    fn handle(&mut self, command: JsCmd) {
        match command {
            JsCmd::DispatchEvents {
                generation,
                events,
                reply,
            } => {
                let started = Instant::now();
                let out = if generation != self.generation {
                    Err("stale input generation".into())
                } else {
                    let result = match &mut self.workspace {
                        Some(workspace) => workspace.dispatch(&mut self.core, &events),
                        None => self.core.dispatch(self.target, &events),
                    };
                    result.and_then(|_| self.publish(Some(started)))
                };
                if let Some(reply) = reply {
                    let _ = reply.send(out);
                } else if let Err(error) = out {
                    eprintln!("Cavetto input failed: {error}");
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
                let _ = reply.send(Ok(false));
            }
            JsCmd::RunMatchedStep { reply, .. } => {
                let _ = reply.send(Err("matched workload unavailable".into()));
            }
            JsCmd::SetBreakpoint { reply, .. } => {
                let _ = reply.send(Err("SpiderMonkey debugger is not attached".into()));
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
) -> Result<mpsc::Sender<JsCmd>, String> {
    let (tx, rx) = mpsc::channel();
    let (ready, startup) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("cavetto-core".into())
        .spawn(move || {
            let start = || -> Result<App, String> {
                let root = data_root.join("foundation");
                let mut core = Core::new(data_root, Duration::from_secs(3))?;
                let (workspace, target) = match bundle {
                    RuntimeBundle::App(bundle) => {
                        (None, core.activate(bundle, HostAccess::default())?)
                    }
                    RuntimeBundle::Foundation(sources) => {
                        let app = Workspace::start(&mut core, sources, root.clone())?;
                        let target = app.shell();
                        (Some(app), target)
                    }
                };
                let mut app = App {
                    core,
                    target,
                    workspace,
                    root,
                    generation: 1,
                    shared,
                    wake,
                    inspector,
                };
                app.publish(None)?;
                Ok(app)
            };
            match start() {
                Ok(mut app) => {
                    let _ = ready.send(Ok(()));
                    while let Some(command) = app.next_command(&rx) {
                        app.handle(command);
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
    startup
        .recv()
        .map_err(|_| "SpiderMonkey startup failed")??;
    Ok(tx)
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
