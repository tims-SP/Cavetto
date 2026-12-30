//! Connect the regular Rune and Dev Runtime control paths to an actual Runtime instance.
mod desktop;
mod picker;
mod media_tick;
mod lifecycle;
#[cfg(feature = "devtools")]
mod paused;
use desktop::Desktop;
use super::{
    js_queue, mobile_bundles::*, BundleSource, JsCmd, JsQueue, RuntimeBundle, SharedHostState,
    SignedLaunch,
};
use cavetto_spidermonkey::{Bundle, Runtime, Target};
#[cfg(feature = "devtools")]
use cavetto_runtime::InspectorRegistry;
use cavetto_foundation::{Sources, Workspace};
use cavetto_scene_mutation::{
    contract::{EventPhase, HostEvent},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use serde_json::json;
#[cfg(feature = "devtools")]
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

impl BundleSource {
    /// Prepare an application with the authority of the selected host mode.
    ///
    /// # Errors
    /// Rejects an invalid bundle, identity, digest or installation.
    pub fn load_bundle(&self) -> Result<RuntimeBundle, String> {
        self.load_for_reload(None)
    }

    pub(super) fn load_for_reload(&self, supplied: Option<(&str, &str)>) -> Result<RuntimeBundle, String> {
        if let Self::FilePath { path, profile } = self {
            if crate::project::is_project(path) {
                let app = crate::project::load(path, profile).map_err(|e| format!("{e:#}"))?;
                if supplied.is_some_and(|(source, id)| source != app.source || id != app.info.id) {
                    return Err("Reload does not match the selected SDK build".into());
                }
                return Ok(RuntimeBundle::App(Box::new(super::AppBundle {
                    script: Bundle::from_trusted_manifest(&app.manifest, app.source.clone())?,
                    declarations: app.info.capabilities.clone(),
                    installed: None,
                    metadata: super::BuildMetadata {
                        generation: 0,
                        artifact: Some(serde_json::from_str(&app.manifest).map_err(|e| e.to_string())?),
                        recording_source: Some(app.source.into_bytes()),
                        declarations: app.info.capabilities,
                        map: app.source_map,
                    },
                })));
            }
        }
        if supplied.is_some() {
            return Err("UNSUPPORTED_CAPABILITY: source reload requires a local SDK project".into());
        }
        let (manifest, source) = match self {
            Self::SignedApp(app) => {
                return Ok(RuntimeBundle::App(Box::new(super::AppBundle {
                    script: Bundle::from_trusted_manifest(&app.manifest_json(), app.source.clone())?,
                    declarations: app.info.capabilities.clone(),
                    installed: Some(app.clone()),
                    metadata: super::BuildMetadata::default(),
                })));
            }
            #[cfg(feature = "bundled-desktop")]
            Self::Bundled { feed } => {
                return crate::bundled::sources(feed.as_deref()).map(RuntimeBundle::Foundation);
            }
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
                crate::project::example(path).map_err(|e| format!("{e:#}"))?
            }
            Self::EmbeddedFramework { framework } => {
                if framework == "foundation" {
                    let packages = [
                        (SHELL_MANIFEST, SHELL_JS),
                        (READER_MANIFEST, READER_JS),
                        (BOARD_MANIFEST, BOARD_JS),
                        (FILES_MANIFEST, FILES_JS),
                        (HOME_MANIFEST, HOME_JS),
                        (IMAGES_MANIFEST, IMAGES_JS),
                        (BOOKS_MANIFEST, BOOKS_JS),
                        (VIDEO_MANIFEST, VIDEO_JS),
                    ];
                    #[cfg(target_os = "android")]
                    if ANDROID_DEFAULT_FEED {
                        return Sources::from_android_default_feed(packages)
                            .map(RuntimeBundle::Foundation);
                    }
                    return Sources::from_embedded(packages, FEED_XML)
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
        Bundle::from_trusted_manifest(&manifest, source).map(RuntimeBundle::from)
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

#[cfg(feature = "devtools")]
use cavetto_spidermonkey::InspectorUpdates;

/// The bridge and VM owner share only the current target's debugger. A
/// packaged runtime neither allocates these handles nor polls JS for updates.
#[cfg(feature = "devtools")]
#[derive(Clone, Default)]
pub(super) struct DevTools {
    pub inspector: Arc<Mutex<Option<Arc<InspectorRegistry>>>>,
    pub control: Arc<Mutex<Option<cavetto_spidermonkey::DebugControl>>>,
}

#[cfg(feature = "devtools")]
impl DevTools {
    fn collect(&self, core: &mut Runtime, target: Target) -> Result<InspectorUpdates, String> {
        if self.inspector.lock().is_none() {
            return Ok(Vec::new());
        }
        core.take_inspector_updates(target)
    }

    fn publish(&self, generation: u64, updates: InspectorUpdates) {
        let inspector = self.inspector.lock().clone();
        if let Some(registry) = inspector {
            for (module, value) in updates {
                registry.register_module(
                    module,
                    "application_provider",
                    &format!("gen-{generation}"),
                    value,
                    "live SpiderMonkey inspector",
                );
            }
        }
    }
}

/// A ready command gets one turn ahead of a due poll. Keep its deadline
/// across turns so sustained queue activity cannot starve the task worker.
#[derive(Default)]
struct WorkspacePoll {
    started: Option<Instant>,
    painted_since: Option<Instant>,
    yielded: bool,
}

impl WorkspacePoll {
    const SAVE_INTERVAL: Duration = Duration::from_millis(10);
    const MEDIA_INTERVAL: Duration = Duration::from_millis(150);
    // Even a hidden/minimized window must eventually reap its playback worker.
    const MAX_MEDIA_DELAY: Duration = Duration::from_millis(1500);

    fn wait(&mut self, now: Instant, saving: bool, painted: bool) -> Option<Duration> {
        let elapsed = now.duration_since(*self.started.get_or_insert(now));
        let wait = if saving {
            Self::SAVE_INTERVAL.saturating_sub(elapsed)
        } else {
            // Repeatedly outrunning paint invalidates inputs for the frame
            // still on screen. Allow one sampling interval of coherent layout
            // before another position update. Never delay a save receipt.
            let visible = if painted {
                now.duration_since(*self.painted_since.get_or_insert(now))
            } else {
                self.painted_since = None;
                Duration::ZERO
            };
            Self::MEDIA_INTERVAL
                .saturating_sub(visible)
                .min(Self::MAX_MEDIA_DELAY.saturating_sub(elapsed))
        };
        if !wait.is_zero() {
            return Some(wait);
        }
        // A zero timeout consumes a pending input without waiting. If no
        // command is ready, or after one more turn, the poll must run.
        if std::mem::replace(&mut self.yielded, true) {
            None
        } else {
            Some(Duration::ZERO)
        }
    }
}

#[cfg(feature = "devtools")]
pub(super) type DependencyConsumer = Arc<
    dyn Fn(u64, &str, Option<&cavetto_evidence_store::ExecutionContext>) -> Result<Option<Value>, String>
        + Send + Sync,
>;
#[cfg(feature = "devtools")]
pub(super) type DependencySlot = Arc<Mutex<Option<DependencyConsumer>>>;

#[derive(Default)]
pub(super) struct HostServices {
    pub limits: Option<crate::LaunchLimits>,
    #[cfg(feature = "bundled-desktop")]
    pub mounts: Option<crate::desktop::save_mounts::DesktopSaveMounts>,
    #[cfg(feature = "node-compat")]
    pub node_artifacts: Vec<String>,
    #[cfg(feature = "node-compat")]
    pub node_http_evidence: Option<cavetto_capability_gateway::network::HttpEvidence>,
    #[cfg(feature = "devtools")]
    pub tools: DevTools,
    #[cfg(feature = "devtools")]
    pub dependency: DependencySlot,
    pub input_observer: Option<cavetto_runtime::HostInputObserver>,
    pub source: Option<BundleSource>,
    #[cfg(all(target_os = "ios", feature = "bundled-desktop", not(feature = "control-server")))]
    pub reader_backend: Option<Arc<dyn crate::UiBackendHost>>,
}

struct App {
    core: Runtime,
    target: Target,
    focus_budget: Option<lifecycle::FocusBudget>,
    workspace: Option<Workspace>,
    desktop: Desktop,
    picker: picker::Picker,
    poll: WorkspacePoll,
    media_tick: Option<media_tick::PaintedVideo>,
    #[cfg(feature = "devtools")]
    dependency: DependencySlot,
    input_observer: Option<cavetto_runtime::HostInputObserver>,
    data_root: PathBuf,
    generation: u64,
    shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    wake: async_channel::Sender<()>,
    #[cfg(feature = "devtools")]
    tools: DevTools,
}

impl App {
    // The workspace can replace just its shell VM during an input turn.
    // Debugger, evaluation and inspector must follow that VM without
    // advancing the host generation or disturbing mounted providers.
    fn bind_target(&mut self, target: Target) -> Result<(), String> {
        if self.target != target {
            self.picker.cancel();
            self.target = target;
            #[cfg(feature = "devtools")]
            {
                let mut current = self.tools.control.lock();
                *current = None;
                *current = Some(self.core.debug_control(target)?);
            }
        }
        Ok(())
    }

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
        loop {
            let Some(workspace) = self.workspace.as_mut() else {
                if self.picker.pending() {
                    let result = self.picker.tick(&mut self.core, self.target, rx);
                    if let Err(error) = result.and_then(|changed| {
                        if changed { self.publish(None) } else { Ok(()) }
                    }) {
                        self.record_publish_error(error);
                    }
                }
                if !self.picker.pending() {
                    return rx.recv().ok();
                }
                match rx.recv_timeout(picker::POLL_INTERVAL) {
                    Ok(command) => return Some(command),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                }
            };
            let revision = workspace.scene().revision();
            let wait = self.desktop.tick(workspace, &mut self.core);
            if workspace.scene().revision() != revision {
                if let Err(error) = self.publish(None) {
                    self.record_publish_error(error);
                }
            }
            let wait = match wait {
                Ok(wait) => wait,
                Err(error) => {
                    self.record_publish_error(format!("application catalog: {error}"));
                    Some(Duration::from_secs(2))
                }
            };
            let Some(wait) = self.poll_workspace(wait) else { return rx.recv().ok() };
            match rx.recv_timeout(wait) {
                Ok(command) => return Some(command),
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    // One owner drives the workspace, desktop scans and child exits. A
    // nested receive loop used to starve the latter two throughout playback,
    // and could sleep forever when a pending save finished without an input.
    fn poll_workspace(&mut self, desktop: Option<Duration>) -> Option<Duration> {
        let Some(workspace) = self.workspace.as_mut().filter(|w| w.needs_poll()) else {
            self.poll = WorkspacePoll::default();
            self.media_tick = None;
            return desktop;
        };
        let saving = workspace.saving();
        let painted = !saving && {
            let state = self.shared.0.lock();
            state.painted_generation == self.generation
                && state.painted_scene_rev == state.scene.revision()
        };
        if let Some(wait) = self.poll.wait(Instant::now(), saving, painted) {
            return Some(desktop.map_or(wait, |other| other.min(wait)));
        }
        self.poll = WorkspacePoll::default();
        let painted_video = media_tick::PaintedVideo::capture(&self.shared.0.lock(), workspace.scene());
        match workspace.poll(&mut self.core) {
            Ok(true) => {
                self.media_tick = painted_video;
                if let Err(error) = self.publish(None) {
                    self.record_publish_error(error);
                }
            }
            Err(error) => self.record_publish_error(error),
            Ok(false) => {}
        }
        // Give a queued input its turn, then recalculate both deadlines.
        Some(Duration::ZERO)
    }

    #[cfg(feature = "devtools")]
    fn drain_dependencies(&mut self) -> Result<(), String> {
        if self.workspace.is_some() { return Ok(()); }
        let Some(consume) = self.dependency.lock().clone() else { return Ok(()); };
        self.core.dev_call(self.target, c"__cavettoSetDependencyBridge", json!({"enabled":true}))?;
        let requests = self.core.dev_call(self.target, c"__cavettoTakeDependencyCalls", json!({}))?;
        self.resolve_dependencies(&consume, &requests, || None)
    }

    #[cfg(feature = "devtools")]
    fn resolve_dependencies<'a>(
        &mut self,
        consume: &DependencyConsumer,
        raw_requests: &str,
        parent: impl Fn() -> Option<&'a cavetto_evidence_store::ExecutionContext>,
    ) -> Result<(), String> {
        let requests: Vec<Value> = serde_json::from_str(raw_requests).map_err(|error| error.to_string())?;
        if requests.len() > 16 { return Err("too many dependency requests".into()); }
        for request in requests {
            let id = request["id"].as_u64().ok_or("invalid dependency request")?;
            let port = request["port"].as_str().filter(|port| *port == "settings.storage").ok_or("dependency port denied")?;
            let result = consume(self.generation, port, parent());
            let response = match result { Ok(value)=>json!({"id":id,"value":value}),Err(error)=>json!({"id":id,"error":error}) };
            self.core.dev_call(self.target, c"__cavettoResolveDependencyCall", response)?;
        }
        Ok(())
    }

    #[cfg(feature = "devtools")]
    fn reject_dependencies(&mut self) {
        if self.workspace.is_none() && self.dependency.lock().is_some() {
            let _ = self.core.dev_call(self.target, c"__cavettoRejectDependencyCalls", json!({}));
        }
    }

    #[cfg(feature = "devtools")]
    fn record_owner_turn(
        &self,
        recording: &crate::OwnerRecording,
        operation: Option<&cavetto_evidence_store::ExecutionContext>,
        action: &str,
        target: Option<&str>,
        events: Vec<HostEvent>,
        turn: cavetto_spidermonkey::InputDispatchReceipt,
    ) {
        let turn = cavetto_runtime::protocol::RecordedHostInput {
            events,
            consumed: turn.consumed,
            scene_revision: turn.scene_revision,
        };
        if recording.lease.append_host_turn(
            &recording.id, self.generation, &recording.artifact_digest, operation, turn, action, target,
        ).is_err() {
            self.record_publish_error("recording: could not persist owner input turn".into());
        }
    }

    fn publish(&mut self, start: Option<Instant>) -> Result<(), String> {
        #[cfg(feature = "devtools")]
        self.drain_dependencies()?;
        let timing = start.map(|t| (t, t.elapsed().as_micros() as u64));
        #[cfg(feature = "devtools")]
        let updates = self.tools.collect(&mut self.core, self.target)?;
        self.publish_scene(
            self.scene()?,
            #[cfg(feature = "devtools")]
            updates,
            timing,
        );
        Ok(())
    }

    fn publish_scene(
        &self,
        scene: &Scene,
        #[cfg(feature = "devtools")] updates: InspectorUpdates,
        timing: Option<(Instant, u64)>,
    ) {
        #[cfg(feature = "devtools")]
        self.tools.publish(self.generation, updates);
        super::publish(&self.shared, scene, self.generation, |state| {
            if let Some(workspace) = &self.workspace {
                workspace.bind_video(state);
            }
            if let Some((start, us)) = timing {
                state.time_dispatch(start, us);
            }
        });
        let _ = self.wake.try_send(());
    }

    #[cfg(feature = "devtools")]
    fn call(&mut self, name: &'static std::ffi::CStr, input: Value) -> Result<Value, String> {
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
        #[cfg(feature = "devtools")]
        self.reject_dependencies();
        let authorize = || commit.send(()).map_err(|_| "hot reload cancelled");
        match bundle {
            RuntimeBundle::App(bundle) if self.workspace.is_none() => {
                if bundle.installed.is_some() {
                    return Err("Installed releases require a verified update".into());
                }
                let declarations: Vec<_> = bundle.declarations.iter().map(String::as_str).collect();
                // Runtime::reload owns the entire single-instance replacement.
                authorize()?;
                #[cfg(feature = "devtools")]
                let (target, updates) = if self.tools.inspector.lock().is_some() {
                    self.core
                        .reload_with_inspector(self.target, bundle.script, &declarations)?
                } else {
                    (
                        self.core
                            .reload(self.target, bundle.script, &declarations)?,
                        Vec::new(),
                    )
                };
                #[cfg(not(feature = "devtools"))]
                let target = self
                    .core
                    .reload(self.target, bundle.script, &declarations)?;
                self.bind_target(target)?;
                self.generation = generation;
                let scene = self.scene()?;
                self.publish_scene(
                    scene,
                    #[cfg(feature = "devtools")]
                    updates,
                    None,
                );
                Ok(scene.revision())
            }
            RuntimeBundle::Foundation(sources) if self.workspace.is_some() => {
                let ws = self.workspace.as_mut().unwrap();
                #[cfg(feature = "devtools")]
                let updates = ws.reload_with(&mut self.core, sources, |rt, shell_target| {
                    let updates = self.tools.collect(rt, shell_target)?;
                    authorize()?;
                    Ok(updates)
                })?;
                #[cfg(not(feature = "devtools"))]
                ws.reload_with(&mut self.core, sources, |_, _| authorize().map_err(String::from))?;
                let target = ws.shell();
                let scene_clone = ws.scene().clone();
                self.bind_target(target)?;
                self.generation = generation;
                self.publish_scene(
                    &scene_clone,
                    #[cfg(feature = "devtools")]
                    updates,
                    None,
                );
                Ok(scene_clone.revision())
            }
            _ => Err("reload cannot replace the host role".into()),
        }
    }

    fn handle(&mut self, command: JsCmd) {
        self.handle_inner(command, #[cfg(feature = "devtools")] None);
    }

    fn handle_inner(&mut self, command: JsCmd, #[cfg(feature = "devtools")] pump: Option<&mut paused::Pump<'_>>) {
        if let JsCmd::EditProvider { permit, .. }
        | JsCmd::DispatchStoreAction { permit, .. }
        | JsCmd::InstallHostOverride { permit, .. }
        | JsCmd::RemoveHostOverride { permit, .. }
        | JsCmd::StorageCleanup { permit, .. }
        | JsCmd::StorageExportHome { permit, .. }
        | JsCmd::StorageUninstall { permit, .. } = &command
        {
            if !permit.try_begin() {
                js_queue::cancel(command, super::UiInputPermit::EXPIRED);
                return;
            }
        }
        match command {
            JsCmd::WindowFocus { generation, focused, requested_at } => {
                if let Err(error) = self.window_focus_changed(generation, focused, requested_at) {
                    eprintln!("Cavetto window focus update rejected: {error}");
                }
            }
            JsCmd::UpdateLifecycle { generation, target, update, reply } => {
                let result = self.update_lifecycle(generation, target, update);
                // The owner has finished; a departed observer cannot undo the update.
                drop(reply.send(result));
            }
            JsCmd::ReadLifecycle { generation, reply } => {
                let result = self.read_lifecycle(generation);
                drop(reply.send(result));
            }
            JsCmd::ControlAttached(attached) => {
                if let Some(workspace) = &mut self.workspace {
                    let result = self.desktop.control(attached, workspace, &mut self.core);
                    if let Err(error) = result.and_then(|()| self.publish(None)) {
                        self.record_publish_error(error);
                    }
                }
            }
            JsCmd::WindowFind { generation, origin } => {
                let Some(workspace) = &mut self.workspace else { return };
                // A second publication or Shell replacement can happen while the
                // command waits in the FIFO, including within one generation.
                if self.generation != generation || !workspace.scene().same_snapshot(&origin)
                    || !self.shared.0.lock().painted_input_scene(generation, true)
                        .is_ok_and(|scene| scene.same_snapshot(&origin))
                {
                    self.shared.0.lock().stale_dispatches += 1;
                    return;
                }
                // No event chain, no activation token, no desktop request.
                let started = Instant::now();
                let result = workspace.show_find(&mut self.core);
                if let Err(error) = result.and_then(|changed| {
                    if changed { self.publish(Some(started)) } else { Ok(()) }
                }) {
                    self.record_publish_error(error);
                }
            }
            JsCmd::RangeObservation { generation, origin, events, on_stale } => {
                if generation != self.generation {
                    self.shared.0.lock().stale_dispatches += 1;
                    return;
                }
                let Ok(scene) = self.scene() else {
                    self.shared.0.lock().stale_dispatches += 1;
                    return;
                };
                if !scene.same_snapshot(&origin) {
                    self.shared.0.lock().stale_dispatches += 1;
                    on_stale();
                    return;
                }
                self.handle(JsCmd::DispatchEvents {
                    #[cfg(feature = "devtools")]
                    recording: None,
                    generation,
                    events,
                    reply: None,
                    native: false,
                });
            }
            JsCmd::NativeEdit { generation, origin, mut events } => {
                if generation != self.generation
                    || !self.scene().is_ok_and(|scene| scene.accept_native_input(&origin, &mut events))
                {
                    self.shared.0.lock().stale_dispatches += 1;
                    return;
                }
                self.handle(JsCmd::DispatchEvents {
                    #[cfg(feature = "devtools")]
                    recording: None,
                    generation,
                    events,
                    reply: None,
                    native: true,
                });
            }
            // The next owner turn calls poll_workspace before waiting again.
            JsCmd::StorageChanged => {}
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
            JsCmd::FrameworkInvoke(request) => {
                if request.generation != self.generation {
                    self.shared.0.lock().stale_dispatches += 1;
                    request.reject("stale input generation");
                } else {
                    request.dispatch(|command| self.handle(command));
                }
            }
            #[cfg(feature = "devtools")]
            JsCmd::TracedInput {
                generation,
                events,
                reply,
                permit,
                retired,
                context,
                receipt,
                recording,
            } => {
                if self.workspace.is_none() {
                    let consume = context.as_ref().and_then(|context| {
                        self.dependency.lock().clone().map(|consume| (context, consume))
                    });
                    let out = if generation != self.generation {
                        self.shared.0.lock().stale_dispatches += 1;
                        Err("stale input generation".into())
                    } else {
                        let started = Instant::now();
                        let result = (|| {
                            let completed = if let Some((context, consume)) = consume {
                                let ([before, during], completed) =
                                    self.core.dispatch_with_dependency_receipt(self.target, &events)?;
                                self.resolve_dependencies(&consume, &before, || None)?;
                                self.resolve_dependencies(&consume, &during, || {
                                    (!permit.expired()
                                        && !retired.load(std::sync::atomic::Ordering::Acquire))
                                        .then_some(context)
                                })?;
                                completed
                            } else {
                                self.core.dispatch_with_receipt(self.target, &events)?
                            };
                            self.publish(Some(started))?;
                            if let Some(recording) = recording.filter(|_| {
                                !permit.expired() && !retired.load(std::sync::atomic::Ordering::Acquire)
                            }) {
                                self.record_owner_turn(
                                    &recording.recording,
                                    Some(&recording.context),
                                    &recording.action,
                                    recording.target.as_deref(),
                                    events,
                                    completed,
                                );
                            }
                            *receipt.lock() = Some(completed);
                            Ok(())
                        })();
                        if result.is_err() {
                            self.shared.0.lock().failed_dispatches += 1;
                        }
                        result
                    };
                    let _ = reply.send(out);
                } else {
                    self.handle(JsCmd::DispatchEvents {
                        recording: None,
                        generation,
                        events,
                        reply: Some(reply),
                        native: false,
                    });
                }
            }
            JsCmd::DispatchEvents {
                generation,
                mut events,
                reply,
                native,
                #[cfg(feature = "devtools")]
                recording,
            } => {
                let started = Instant::now();
                let out = if generation != self.generation {
                    self.shared.0.lock().stale_dispatches += 1;
                    Err("stale input generation".into())
                } else {
                    let mut changed_on_error = false;
                    let result = match &mut self.workspace {
                        Some(workspace) => {
                            let before = workspace.scene().revision();
                            let trusted = native && reply.is_none()
                                && events.first().is_some_and(|e| e.event_type == "click")
                                && crate::desktop::matches_visible_click(&self.shared.0.lock(), workspace.scene(), generation, &events);
                            // A decoder clock update can be queued between the painted
                            // button and this turn. Never transfer gesture authority.
                            let transport = if native && reply.is_none() && !trusted {
                                self.media_tick.as_ref().and_then(|tick| {
                                    tick.transport(&self.shared.0.lock(), workspace.scene(), &events)
                                })
                            } else {
                                None
                            };
                            if let Some(event) = transport {
                                // The input observer must record the revision actually dispatched.
                                events[0] = event;
                                self.media_tick = None;
                            }
                            #[cfg(feature = "devtools")]
                            let paused = pump.filter(|_| trusted && workspace.can_pause_shell(&events))
                                .and_then(|pump| self.core.debug_control(self.target).ok()
                                    .filter(|d| d.has_breakpoints() || self.desktop.control_attached())
                                    .map(|debug| (pump, debug)));
                            #[cfg(feature = "devtools")]
                            let result = if let Some((pump, debug)) = paused {
                                let result = workspace.dispatch_shell(&mut self.core, &events, |ws, port, done| {
                                    pump.run(ws, port, done, debug, generation, &self.shared, &self.wake, self.input_observer.as_ref());
                                });
                                self.desktop.finish_dispatch(workspace, &mut self.core, result, trusted)
                            } else {
                                self.desktop.dispatch(workspace, &mut self.core, &events, trusted)
                            };
                            #[cfg(not(feature = "devtools"))]
                            let result = self.desktop.dispatch(workspace, &mut self.core, &events, trusted);
                            changed_on_error = result.is_err() && workspace.scene().revision() != before;
                            let target = workspace.shell();
                            self.bind_target(target).and(result).map(|()| None)
                        }
                        None => {
                            let trusted = native && reply.is_none()
                                && events.first().is_some_and(|e| e.event_type == "click")
                                && self.core.scene(self.target).is_ok_and(|scene|
                                    crate::desktop::matches_visible_click(&self.shared.0.lock(), scene, generation, &events));
                            self.picker.dispatch(&mut self.core, self.target, &events, trusted)
                        }
                    };
                    // Record accepted user dispatch only after coalescing and
                    // generation checks. RPC input has its own operation trace.
                    if native && result.is_ok() {
                        if let Some(observer) = &self.input_observer {
                            for event in &events {
                                if let Err(error) = observer.dispatched(generation, event) {
                                    self.record_publish_error(format!("input evidence: {error}"));
                                }
                            }
                        }
                    }
                    // A provider may show a user-facing failure without accepting
                    // the operation. Keep both that scene and the original error.
                    let result = match result {
                        Ok(turn) => self.publish(Some(started)).map(|()| turn),
                        Err(error) => {
                            if changed_on_error {
                                if let Err(publish_error) = self.publish(Some(started)) {
                                    self.record_publish_error(publish_error);
                                }
                            }
                            Err(error)
                        }
                    };
                    result
                        .map(|_turn| {
                            #[cfg(feature = "devtools")]
                            if let (Some(recording), Some(turn), true) =
                                (recording, _turn, native && reply.is_none())
                            {
                                if let Some(target) = crate::native_public_click(&events).map(str::to_owned) {
                                    self.record_owner_turn(&recording, None, "click", Some(&target), events, turn);
                                }
                            }
                        })
                        .inspect_err(|_| self.shared.0.lock().failed_dispatches += 1)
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
            #[cfg(feature = "devtools")]
            JsCmd::EvalSource {
                source,
                source_url,
                reply,
            } => {
                let start = Instant::now();
                let out = self.core.dev_eval(self.target, source, &source_url);
                let _ = reply.send(self.publish(Some(start)).and(out));
            }
            #[cfg(feature = "devtools")]
            JsCmd::ReadProviders { provider_id, reply } => {
                let _ = reply.send(self.call(c"__cavettoReadProviders", json!(provider_id)));
            }
            #[cfg(feature = "devtools")]
            JsCmd::EditProvider {
                provider_id,
                field,
                value,
                reply,
                ..
            } => {
                let _ = reply.send(self.call(
                    c"__cavettoEditProvider",
                    json!({"providerId":provider_id, "field":field, "value":value}),
                ));
            }
            #[cfg(feature = "devtools")]
            JsCmd::DispatchStoreAction {
                store_id,
                action,
                reply,
                ..
            } => {
                let _ = reply.send(self.call(
                    c"__cavettoDispatchStoreAction",
                    json!({"storeId":store_id, "action":action}),
                ));
            }
            #[cfg(feature = "devtools")]
            JsCmd::InstallHostOverride {
                kind,
                mut config,
                reply,
                ..
            } => {
                if let Some(map) = config.as_object_mut() {
                    map.entry("kind").or_insert(json!(kind));
                }
                let _ = reply.send(self.call(c"__cavettoInstallHostOverride", config));
            }
            #[cfg(feature = "devtools")]
            JsCmd::RemoveHostOverride { id, reply, .. } => {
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
                        origin_node_id: None,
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
                        origin_node_id: None,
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
            #[cfg(feature = "devtools")]
            JsCmd::SetBreakpoint { file, line, reply } => {
                let res = self
                    .core
                    .debug_control(self.target)
                    .and_then(|ctrl| ctrl.set_breakpoint(&file, line))
                    .and_then(|()| self.core.debug_sync(self.target));
                let _ = reply.send(res);
            }
            #[cfg(feature = "devtools")]
            JsCmd::DebugSync => {
                if pump.and_then(|pump| self.pump_pause(pump)).is_none() {
                    let _ = self.core.debug_sync(self.target);
                }
            }
            #[cfg(not(feature = "devtools"))]
            command @ (JsCmd::EvalSource { .. }
            | JsCmd::ReadProviders { .. }
            | JsCmd::EditProvider { .. }
            | JsCmd::DispatchStoreAction { .. }
            | JsCmd::InstallHostOverride { .. }
            | JsCmd::RemoveHostOverride { .. }
            | JsCmd::SetBreakpoint { .. }
            | JsCmd::DebugSync) => {
                js_queue::cancel(command, "UNSUPPORTED_CAPABILITY: built without developer tools");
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
            JsCmd::StorageCleanup { scope, app, reply, .. } => {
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
                ..
            } => {
                let res = match &self.workspace {
                    Some(ws) => ws.export_home(&dest_dir, paths.as_deref()),
                    None => Err("storage.export requires an active foundation workspace".into()),
                };
                let _ = reply.send(res);
            }
            JsCmd::StorageUninstall { app, level, reply, .. } => {
                let res = match &mut self.workspace {
                    Some(ws) => {
                        let before = ws.scene().revision();
                        let out = ws.uninstall_app(&mut self.core, &app, &level);
                        if ws.scene().revision() != before {
                            self.publish(None).and(out)
                        } else {
                            out
                        }
                    }
                    None => Err("storage.uninstall requires an active foundation workspace".into()),
                };
                let _ = reply.send(res);
            }
        }
    }
}

pub(super) struct Startup {
    pub engine_version: String,
    pub signed_launch: Option<SignedLaunch>,
}

pub(super) fn spawn(
    bundle: RuntimeBundle,
    data_root: PathBuf,
    shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    wake: async_channel::Sender<()>,
    services: HostServices,
) -> Result<(JsQueue, Startup, std::thread::JoinHandle<()>), String> {
    let (mut tx, rx) = js_queue::channel();
    tx.workspace_find = matches!(&bundle, RuntimeBundle::Foundation(_));
    let unfocused = services.limits.as_ref().and_then(crate::LaunchLimits::unfocused_turn_budget);
    tx.window_focus = unfocused.is_some()
        && matches!(&bundle, RuntimeBundle::App(app) if app.installed.is_some());
    #[cfg(feature = "node-compat")]
    let notify = tx.node_waker();
    let storage_wake = tx.storage_waker();
    #[cfg(all(target_os = "ios", feature = "bundled-desktop", not(feature = "control-server")))]
    let (owner_live, reader_wake) = (Arc::new(tx.owner_live()), Arc::new(tx.storage_waker()));
    let (ready, startup) = mpsc::sync_channel(1);
    let owner = std::thread::Builder::new()
        .name("cavetto-core".into())
        .spawn(move || {
            let start = || -> Result<(App, Option<SignedLaunch>), String> {
                let system_root = data_root.parent().unwrap_or(&data_root).join("system");
                let root = data_root.join("foundation");
                let desktop = Desktop::new(services.source.as_ref(), data_root.parent().unwrap_or(&data_root));
                let picker = picker::Picker::new(services.source.as_ref(), data_root.parent().unwrap_or(&data_root));
                drop(services.source);
                let spaces = Workspace::native_spaces(root, system_root)?;
                let mut core = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(3))?;
                #[cfg(feature = "node-compat")]
                if let Some(evidence) = services.node_http_evidence {
                    core.set_node_http_evidence(evidence);
                }
                #[cfg(feature = "node-compat")]
                let selected = services.node_artifacts;
                #[cfg(feature = "node-compat")]
                core.configure_node_apps(
                    move |candidate| {
                        if !selected.iter().any(|id| id == candidate.artifact_id()) {
                            return None;
                        }
                        Some(cavetto_spidermonkey::NodeConfig::sandboxed(include_str!(
                            "../../../tools/node-compat/dist/bootstrap.js"
                        )))
                    },
                    notify,
                );
                let (workspace, target, signed_launch) = match bundle {
                    RuntimeBundle::App(bundle) => {
                        let (target, signed_launch) = if let Some(app) = bundle.installed {
                            let target = crate::launch_limits::activate(
                                &mut core,
                                bundle.script,
                                app.clone(),
                                services.limits.as_ref(),
                            )?;
                            let launch = SignedLaunch::bind(core.subject(target)?, &app)?;
                            (target, Some(launch))
                        } else {
                            let declarations: Vec<_> =
                                bundle.declarations.iter().map(String::as_str).collect();
                            (core.activate(bundle.script, &declarations)?, None)
                        };
                        (None, target, signed_launch)
                    }
                    RuntimeBundle::Foundation(sources) => {
                        #[cfg(feature = "bundled-desktop")]
                        let mut app = match services.mounts {
                            Some(mounts) => {
                                let mut workspace = Workspace::start_with_save_mount_inputs(
                                    &mut core, sources, spaces, mounts.verified()?,
                                )?;
                                #[cfg(unix)]
                                mounts.bind_owner(&mut workspace, &mut core)?;
                                workspace
                            }
                            None => Workspace::start_with_spaces(&mut core, sources, spaces)?,
                        };
                        #[cfg(not(feature = "bundled-desktop"))]
                        let mut app = Workspace::start_with_spaces(&mut core, sources, spaces)?;
                        app.set_storage_waker(storage_wake);
                        desktop.project(&mut app, &mut core)?;
                        #[cfg(all(target_os = "ios", feature = "bundled-desktop", not(feature = "control-server")))]
                        if let Some(backend) = services.reader_backend {
                            let window = Arc::downgrade(&shared);
                            app.bind_ios_reader(&mut core, move |core, subject, revision| {
                                use cavetto_core::file_import::{feed_limit, LibraryError};
                                let window = window.clone();
                                let generation = {
                                    let state = window.upgrade().ok_or(LibraryError::Denied)?;
                                    let state = state.0.lock();
                                    if state.painted_generation != state.generation
                                        || state.painted_scene_rev != revision
                                    {
                                        return Err(LibraryError::Denied);
                                    }
                                    state.generation
                                };
                                let owner = owner_live.clone();
                                let live = Arc::new(move || owner() && window.upgrade()
                                    .is_some_and(|state| state.0.lock().generation == generation));
                                let mut request = crate::ios_document::BoundIosDocumentRequest::begin(
                                    core, subject, backend.as_ref(), generation, revision, live,
                                    feed_limit, Some(picker::validate_feed), reader_wake.clone(),
                                )?;
                                Ok(Box::new(move |core| request.poll(core)))
                            })?;
                        }
                        let target = app.shell();
                        (Some(app), target, None)
                    }
                };
                #[cfg(feature = "devtools")]
                {
                    *services.tools.control.lock() = core.debug_control(target).ok();
                }
                let mut app = App {
                    core,
                    target,
                    focus_budget: unfocused.filter(|_| signed_launch.is_some())
                        .map(|limit| lifecycle::FocusBudget::new(target, limit)),
                    workspace,
                    desktop,
                    picker,
                    poll: WorkspacePoll::default(),
                    media_tick: None,
                    #[cfg(feature = "devtools")]
                    dependency: services.dependency,
                    input_observer: services.input_observer,
                    data_root,
                    generation: 1,
                    shared,
                    wake,
                    #[cfg(feature = "devtools")]
                    tools: services.tools,
                };
                app.publish(None)?;
                Ok((app, signed_launch))
            };
            match start() {
                Ok((mut app, signed_launch)) => {
                    let _ = ready.send(Ok(Startup {
                        engine_version: app.core.engine_version(),
                        signed_launch,
                    }));
                    while let Some(command) = app.next_command(&rx) {
                        if rx.is_closed() {
                            app.picker.retire();
                        }
                        #[cfg(feature = "devtools")]
                        {
                            let origin = (app.generation, app.target);
                            let mut pump = paused::Pump { rx: &rx, next: Ok(None), sync: false };
                            app.handle_inner(command, Some(&mut pump));
                            if pump.sync && !rx.is_closed() && origin == (app.generation, app.target) {
                                app.handle(JsCmd::DebugSync);
                            }
                            match pump.next {
                                Err(()) => break,
                                Ok(Some(next)) => {
                                    if rx.is_closed() { app.picker.retire(); }
                                    app.handle(next);
                                }
                                Ok(None) => {}
                            }
                        }
                        #[cfg(not(feature = "devtools"))]
                        app.handle(command);
                    }
                    #[cfg(feature = "devtools")]
                    { app.reject_dependencies(); app.tools.control.lock().take(); }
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
        Ok(Ok(startup)) => Ok((tx, startup, owner)),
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
mod poll_tests {
    use super::{js_queue, Duration, Instant, JsCmd, WorkspacePoll};

    #[test]
    fn management_disconnect_distinguishes_admission_without_retry() {
        for admitted in [false, true] {
            let (queue, owner) = js_queue::channel();
            let caller = queue.clone();
            let request = std::thread::spawn(move || {
                caller.management(Duration::from_secs(5), |permit, reply| {
                    JsCmd::StorageCleanup {
                        permit,
                        scope: "synthetic".into(),
                        app: None,
                        reply,
                    }
                })
            });
            let JsCmd::StorageCleanup { permit, reply, .. } =
                owner.recv_timeout(Duration::from_secs(5)).unwrap()
            else {
                panic!("expected cleanup");
            };
            if admitted {
                assert!(permit.try_begin());
            }
            drop(reply);
            let error = request.join().unwrap().unwrap_err();
            let expected = if admitted {
                crate::UiInputPermit::UNKNOWN
            } else {
                crate::UiInputPermit::EXPIRED
            };
            assert_eq!(error, expected);
            assert!(!permit.try_begin());
            assert_eq!(queue.telemetry()["pending"], 0);
        }
    }

    #[test]
    fn ready_input_gets_one_turn_before_a_due_save_poll() {
        let (sender, rx) = js_queue::channel();
        let mut poll = WorkspacePoll::default();
        let start = Instant::now();
        let interval = WorkspacePoll::SAVE_INTERVAL;
        assert_eq!(poll.wait(start, true, false), Some(interval));
        for generation in 1..=2 {
            sender
                .send(JsCmd::DispatchEvents {
                    #[cfg(feature = "devtools")]
                    recording: None,
                    native: false,
                    generation,
                    events: vec![],
                    reply: None,
                })
                .unwrap();
        }
        let due = start + interval;
        let wait = poll.wait(due, true, false).unwrap();
        assert!(wait.is_zero());
        assert!(matches!(
            rx.recv_timeout(wait),
            Ok(JsCmd::DispatchEvents { generation: 1, .. })
        ));
        assert_eq!(poll.wait(due, true, false), None);
        assert!(matches!(
            rx.recv(),
            Ok(JsCmd::DispatchEvents { generation: 2, .. })
        ));
    }

    #[test]
    fn video_waits_for_paint_but_not_forever_or_in_place_of_a_receipt() {
        let mut poll = WorkspacePoll::default();
        let start = Instant::now();
        let frame = WorkspacePoll::MEDIA_INTERVAL;
        assert_eq!(poll.wait(start, false, false), Some(frame));
        assert_eq!(poll.wait(start + frame, false, false), Some(frame));
        assert_eq!(poll.wait(start + frame * 2, false, true), Some(frame));
        assert_eq!(
            poll.wait(start + frame * 3, false, true),
            Some(Duration::ZERO)
        );
        assert_eq!(poll.wait(start + frame * 3, false, true), None);

        for saving in [true, false] {
            let mut poll = WorkspacePoll::default();
            assert_eq!(poll.wait(start, false, false), Some(frame));
            let due = start
                + if saving {
                    WorkspacePoll::SAVE_INTERVAL
                } else {
                    WorkspacePoll::MAX_MEDIA_DELAY
                };
            assert_eq!(poll.wait(due, saving, false), Some(Duration::ZERO));
            assert_eq!(poll.wait(due, saving, false), None);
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
    feature = "devtools",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
mod responsiveness {
    use super::*;
    use cavetto_scene_mutation::ui_backend::UiEventSink;
    use sha2::{Digest, Sha256};

    fn bundle() -> RuntimeBundle {
        let source = r#"
            globalThis.writes = 0;
            globalThis.__cavettoDispatchStoreAction = () => JSON.stringify(++writes);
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
        RuntimeBundle::from(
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
            RuntimeBundle::from(bundle),
            root.join("app"),
            shared.clone(),
            wake,
            super::HostServices {
                node_artifacts: vec!["idle-node".into()],
                ..Default::default()
            },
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
        std::fs::remove_dir_all(root).unwrap();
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
            root.join("apps"),
            shared.clone(),
            wake,
            super::HostServices {
                tools: DevTools { inspector: inspector.clone(), ..Default::default() },
                ..Default::default()
            },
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
        // Stall publication after the first mutation. The second request
        // expires in the real JS queue and must not execute on recovery.
        let write = |wait| {
            tx.management(wait, |permit, reply| JsCmd::DispatchStoreAction {
                permit,
                store_id: "synthetic".into(),
                action: json!({}),
                reply,
            })
        };
        let guard = inspector.lock();
        let started = write(Duration::from_millis(500));
        let queued = write(Duration::from_millis(30));
        drop(guard);
        let count = eval("JSON.stringify(writes)").recv_timeout(timeout);
        let next = write(timeout);
        // Exercise owner-side deadline checks even with a live reply channel.
        let (reply, replies) = mpsc::channel();
        let expired = || crate::UiInputPermit::until(Instant::now());
        let mut rejected = Vec::new();
        for command in [
            JsCmd::EditProvider {
                permit: expired(),
                provider_id: "synthetic".into(),
                field: "count".into(),
                value: json!(1),
                reply: reply.clone(),
            },
            JsCmd::InstallHostOverride {
                permit: expired(),
                kind: "synthetic".into(),
                config: json!({}),
                reply: reply.clone(),
            },
            JsCmd::StorageCleanup {
                permit: expired(),
                scope: "synthetic".into(),
                app: None,
                reply: reply.clone(),
            },
            JsCmd::StorageExportHome {
                permit: expired(),
                dest_dir: root.display().to_string(),
                paths: Some(vec!["synthetic".into()]),
                reply: reply.clone(),
            },
            JsCmd::StorageUninstall {
                permit: expired(),
                app: "synthetic".into(),
                level: "synthetic".into(),
                reply,
            },
        ] {
            tx.send(command).unwrap();
            rejected.push(replies.recv_timeout(timeout).unwrap());
        }
        let (reply, result) = mpsc::channel();
        tx.send(JsCmd::RemoveHostOverride {
            permit: expired(),
            id: "synthetic".into(),
            reply,
        })
        .unwrap();
        let removal = result.recv_timeout(timeout).unwrap();
        let initial = shared.0.lock().scene.clone();
        let mut event_seq = 0u64;
        let start_t = Instant::now();
        let mut send = |phase: &str, position: u64| {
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
            // Exercise the same ingress as a captured drag in the window.
            // Control/replay observations must remain individually visible.
            tx.dispatch_native_events(1, &initial, events).unwrap();
        };
        let guard = inspector.lock();
        send("start", 0);
        for x in 1..=4096 {
            send("move", x);
        }
        send("end", 4097);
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
        tx.dispatch_events(1, events, Some(reply)).unwrap();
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
            std::fs::remove_dir_all(root).unwrap();
        }
        assert_eq!(started.unwrap_err(), crate::UiInputPermit::UNKNOWN);
        assert_eq!(queued.unwrap_err(), crate::UiInputPermit::EXPIRED);
        assert_eq!(count.unwrap().unwrap(), "1");
        assert_eq!(next.unwrap(), json!(2));
        assert_eq!(rejected, vec![Err(crate::UiInputPermit::EXPIRED.into()); 5]);
        assert_eq!(removal.unwrap_err(), crate::UiInputPermit::EXPIRED);
    }
}
