//! Spec: docs/specs/dev-runtime-control-plane.md, docs/specs/scene-and-host.md (CON-DEV-RUNTIME, CON-HOST-EVENT-BRIDGE, CTR-HOST-CONTRACT-0.1, CTR-DEV-RUNTIME-DESIGN)
//! Shared Cavetto host used by desktop (`cavetto-dev-host`),
//! iOS Simulator (`cavetto-dev-host-ios`), and Android (`cavetto-dev-host-android`).
//! The shared host dispatches via the public scene backend interfaces.

use cavetto_runtime::protocol::{HostInputOutcome, HostInputRequest, InputAnchor, RecordedHostInput};
use cavetto_runtime::{
    CavettoRuntime, DebugTargetDescriptor, HostDriver, RuntimeServices, SessionState,
};
use cavetto_capability_gateway::default_host_backend;
use cavetto_core::{app::InstalledApp, Subject};
use cavetto_scene_mutation::contract::{BoundsRect, HostEvent};
use cavetto_scene_mutation::ui_backend::UiInputPermit;
pub use cavetto_scene_mutation::ui_backend::{
    publish_ui_host_state as publish, usable_reader, usable_workspace, UiBackendHost,
    UiDispatchResult as HostDispatchResult, UiEventSink, UiHostState as SharedHostState,
    UiInputJob as HostInputJob, UiMotionCommand as MotionHostCmd,
};
use cavetto_evidence_store::ExecutionContext;
use cavetto_scene_mutation::Scene;
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
#[cfg(feature = "devtools")]
use cavetto_spidermonkey::InputDispatchReceipt;
#[cfg(feature = "devtools")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(feature = "control-server")]
pub mod control;
#[cfg(feature = "bundled-desktop")]
mod bundled;
pub mod desktop;
pub mod framework_events;
mod invoke;
mod js_queue;
mod reload;
pub use js_queue::JsQueue;

impl UiEventSink for JsQueue {
    fn window_focus_handler(
        &self,
        generation: u64,
    ) -> Option<cavetto_scene_mutation::ui_backend::WindowFocusHandler> {
        if !self.window_focus {
            return None;
        }
        let owner = self.clone();
        Some(Box::new(move |focused, requested_at| {
            // Native observations remain admissible until the owner closes.
            drop(owner.send(JsCmd::WindowFocus { generation, focused, requested_at }));
        }))
    }

    fn request_find(&self, generation: u64, origin: &Scene) -> bool {
        self.workspace_find
            && self.send(JsCmd::WindowFind { generation, origin: origin.clone() }).is_ok()
    }

    fn dispatch_range_change_with_retry(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
        on_stale: Box<dyn FnOnce() + Send + Sync>,
        on_capacity: Option<&std::sync::Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<(), String> {
        let command = JsCmd::RangeObservation {
            generation,
            origin: origin.clone(),
            events,
            on_stale,
        };
        self.send_range(command, on_capacity)
    }

    fn dispatch_native_events(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        if events.first().is_some_and(|event| {
            (event.event_type == "input" && event.text.is_some())
                || (event.event_type == "drag" && event.pointer_capture)
        }) {
            self.send(JsCmd::NativeEdit { generation, origin: origin.clone(), events })
        } else {
            self.send(JsCmd::DispatchEvents {
                native: true,
                generation,
                #[cfg(feature = "devtools")]
                recording: {
                    let stamp = self.owner_recording.lock().clone();
                    stamp.filter(|capture| {
                        native_public_click(&events).is_some() && capture.lease.is_current()
                    })
                },
                events,
                reply: None,
            })
        }
    }

    fn dispatch_events(
        &self,
        generation: u64,
        events: Vec<cavetto_scene_mutation::contract::HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.send(JsCmd::DispatchEvents {
            #[cfg(feature = "devtools")]
            recording: None,
            native: false,
            generation,
            events,
            reply,
        })
    }
}

#[cfg(feature = "devtools")]
fn native_public_click(events: &[HostEvent]) -> Option<&str> {
    use cavetto_scene_mutation::contract::EventPhase;

    if events.iter().any(|event| {
        event.event_type != "click" || event.point.is_none() || event.pointer_capture
            || event.key.is_some() || event.text.is_some() || event.value.is_some()
            || event.checked.is_some() || event.scroll_delta.is_some() || event.scroll_offset.is_some()
    }) {
        return None;
    }
    events.iter().find(|event| event.phase == EventPhase::Target)?
        .public_id.as_deref().filter(|id| !id.is_empty())
}

#[cfg(feature = "devtools")]
/// Native owner capture stamp assigned before a batch is queued.
#[doc(hidden)]
pub struct OwnerRecording {
    id: String,
    artifact_digest: String,
    lease: cavetto_runtime::protocol::RecordingLease,
}

#[cfg(feature = "devtools")]
/// Native owner capture stamp with the original CLI operation identity.
#[doc(hidden)]
pub struct ControlRecording {
    recording: Arc<OwnerRecording>,
    context: ExecutionContext,
    action: String,
    target: Option<String>,
}

#[cfg(feature = "node-compat")]
mod node_selection;
pub mod project;
#[cfg(feature = "devtools")]
pub mod replay_target;
mod launch_limits;
mod sm_host;
pub use launch_limits::LaunchLimits;

#[derive(Default)]
struct BuildMetadata {
    // Zero until this build is bound to an active runtime generation.
    generation: u64,
    declarations: Vec<String>,
    artifact: Option<cavetto_runtime::update::ArtifactManifest>,
    // Exact verified SDK bytes of this committed generation; never a path reread.
    recording_source: Option<Vec<u8>>,
    map: Option<cavetto_runtime::sourcemap::ParsedSourceMap>,
}

/// A script and the authority assigned to it by this host, never by JS.
pub struct AppBundle {
    script: cavetto_spidermonkey::Bundle,
    declarations: Vec<String>,
    /// Holds the signed app lease for the lifetime of this bundle.
    installed: Option<Arc<cavetto_core::app::InstalledApp>>,
    metadata: BuildMetadata,
}

/// Verified input for one activation or reload.
pub enum RuntimeBundle {
    App(Box<AppBundle>),
    Foundation(cavetto_foundation::Sources),
}

impl From<cavetto_spidermonkey::Bundle> for RuntimeBundle {
    fn from(script: cavetto_spidermonkey::Bundle) -> Self {
        Self::App(Box::new(AppBundle {
            script,
            declarations: Vec::new(),
            installed: None,
            metadata: BuildMetadata::default(),
        }))
    }
}

impl RuntimeBundle {
    fn take_metadata(&mut self) -> BuildMetadata {
        match self {
            Self::App(bundle) => std::mem::take(&mut bundle.metadata),
            Self::Foundation(_) => BuildMetadata::default(),
        }
    }
}

fn scope_debug_supported() -> bool {
    cfg!(feature = "devtools") && cavetto_spidermonkey::devtools_supported()
}

pub mod mobile_bundles {
    include!(concat!(env!("OUT_DIR"), "/mobile_bundles.rs"));
}

#[derive(Clone)]
pub enum BundleSource {
    /// The lease remains alive in LiveBridge while its VM can access the sandbox.
    SignedApp(Arc<cavetto_core::app::InstalledApp>),
    #[cfg(feature = "bundled-desktop")]
    Bundled { feed: Option<PathBuf> },
    Installed { session: Arc<cavetto_install::foundation::Session>, feed: PathBuf },
    Foundation { dist: PathBuf, profile: String, feed: PathBuf },
    FilePath { path: PathBuf, profile: String },
    EmbeddedFramework { framework: String },
}

impl BundleSource {
    pub fn label(&self) -> String {
        match self {
            BundleSource::SignedApp(app) => format!("cavetto://{}/{}", app.info.id, app.info.version),
            #[cfg(feature = "bundled-desktop")]
            BundleSource::Bundled { .. } => "cavetto://shell".into(),
            BundleSource::Foundation { .. } => "cavetto://shell".into(),
            BundleSource::Installed { session, .. } => format!("cavetto://{}/shell/{}", session.id(), session.version()),
            BundleSource::FilePath { path, .. } => path.to_string_lossy().into_owned(),
            BundleSource::EmbeddedFramework { framework } => format!("embedded://{framework}.js"),
        }
    }
}


fn current_process_rss_kib() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    if let Some(val) = rest.split_whitespace().next() {
                        if let Ok(kib) = val.parse::<u64>() {
                            return Some(kib);
                        }
                    }
                }
            }
        }
    }
    None
}

fn percentile_us(sorted: &[u64], pct: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = (((sorted.len() - 1) as f64) * pct).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Marks a trusted dispatch retired on every return path, including timeouts.
#[cfg(feature = "devtools")]
#[derive(Default)]
struct InputTraceLifetime(Arc<AtomicBool>);

#[cfg(feature = "devtools")]
impl Drop for InputTraceLifetime {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Per-command receipt sink for HostInputJob. Native window callbacks remain
/// registered on the long-lived JsQueue passed to UiBackendHost::run_window.
#[cfg(feature = "devtools")]
struct TracedInputSink {
    queue: JsQueue,
    permit: UiInputPermit,
    retired: Arc<AtomicBool>,
    context: Option<ExecutionContext>,
    receipt: Arc<Mutex<Option<InputDispatchReceipt>>>,
    recording: Option<Arc<ControlRecording>>,
}

#[cfg(feature = "devtools")]
impl UiEventSink for TracedInputSink {
    fn dispatch_events(
        &self,
        generation: u64,
        events: Vec<HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        let reply = reply.ok_or("traced input requires a dispatch receipt")?;
        self.queue.send(JsCmd::TracedInput {
            generation,
            events,
            reply,
            permit: self.permit.clone(),
            retired: self.retired.clone(),
            context: self.context.clone(),
            receipt: Arc::clone(&self.receipt),
            recording: self.recording.clone(),
        })
    }
}

pub enum JsCmd {
    /// Native focus observation only. The owner supplies the target and limits.
    WindowFocus {
        generation: u64,
        focused: bool,
        requested_at: Instant,
    },
    /// Trusted host lifecycle notification. Serialized with all other owner commands.
    UpdateLifecycle {
        generation: u64,
        target: cavetto_spidermonkey::Target,
        update: cavetto_spidermonkey::LifecycleUpdate,
        reply: Sender<Result<cavetto_spidermonkey::LifecycleSnapshot, String>>,
    },
    /// Read the current single-application handle and lifecycle checkpoint.
    ReadLifecycle {
        generation: u64,
        reply: Sender<
            Result<
                (
                    cavetto_spidermonkey::Target,
                    cavetto_spidermonkey::LifecycleSnapshot,
                ),
                String,
            >,
        >,
    },

    #[cfg(feature = "devtools")]
    TracedInput {
        generation: u64,
        events: Vec<HostEvent>,
        reply: Sender<Result<(), String>>,
        permit: UiInputPermit,
        retired: Arc<AtomicBool>,
        context: Option<ExecutionContext>,
        receipt: Arc<Mutex<Option<InputDispatchReceipt>>>,
        recording: Option<Arc<ControlRecording>>,
    },
    /// Reflect a real control transport attachment in the desktop dashboard.
    ControlAttached(bool),
    /// A desktop window command, never a HostEvent or a trusted activation.
    WindowFind { generation: u64, origin: Scene },
    /// Layout observation with no native input or activation authority.
    RangeObservation {
        generation: u64,
        origin: Scene,
        events: Vec<HostEvent>,
        on_stale: Box<dyn FnOnce() + Send + Sync>,
    },
    /// Captured native input with its original Scene, never RPC or replay.
    NativeEdit {
        generation: u64,
        origin: Scene,
        events: Vec<HostEvent>,
    },
    #[cfg(feature = "node-compat")]
    NodeReady(cavetto_spidermonkey::Target),
    StorageChanged,
    FrameworkInvoke(invoke::Request),
    DispatchEvents {
        #[cfg(feature = "devtools")]
        recording: Option<Arc<OwnerRecording>>,
        // RPC and replay can omit replies too, so origin is explicit.
        native: bool,
        generation: u64,
        events: Vec<HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    },
    RunMatchedInit {
        reply: Sender<Result<bool, String>>,
    },
    RunMatchedStep {
        step_index: usize,
        reply: Sender<Result<(usize, u64), String>>,
    },
    HotReload {
        bundle: RuntimeBundle,
        new_gen: u64,
        commit: mpsc::SyncSender<()>,
        reply: Sender<Result<u64, String>>,
    },
    ReadProviders {
        provider_id: Option<String>,
        reply: Sender<Result<Value, String>>,
    },
    EditProvider {
        permit: UiInputPermit,
        provider_id: String,
        field: String,
        value: Value,
        reply: Sender<Result<Value, String>>,
    },
    DispatchStoreAction {
        permit: UiInputPermit,
        store_id: String,
        action: Value,
        reply: Sender<Result<Value, String>>,
    },
    InstallHostOverride {
        permit: UiInputPermit,
        kind: String,
        config: Value,
        reply: Sender<Result<Value, String>>,
    },
    RemoveHostOverride {
        permit: UiInputPermit,
        id: String,
        reply: Sender<Result<(), String>>,
    },
    EvalSource {
        source: String,
        source_url: String,
        reply: Sender<Result<String, String>>,
    },
    SetBreakpoint {
        file: String,
        line: u32,
        reply: Sender<Result<(), String>>,
    },
    DebugSync,
    StorageUsage {
        reply: Sender<Result<Value, String>>,
    },
    StorageCleanup {
        permit: UiInputPermit,
        scope: String,
        app: Option<String>,
        reply: Sender<Result<Value, String>>,
    },
    StorageExportHome {
        permit: UiInputPermit,
        dest_dir: String,
        paths: Option<Vec<String>>,
        reply: Sender<Result<Value, String>>,
    },
    StorageUninstall {
        permit: UiInputPermit,
        app: String,
        level: String,
        reply: Sender<Result<Value, String>>,
    },
}

impl JsQueue {
    // The caller and owner race for one admission. Never resubmit an
    // unconfirmed mutation: the owner may already have committed it.
    fn management<T>(
        &self,
        timeout: Duration,
        command: impl FnOnce(UiInputPermit, Sender<Result<T, String>>) -> JsCmd,
    ) -> Result<T, String> {
        let deadline = Instant::now() + timeout;
        let permit = UiInputPermit::until(deadline);
        let (reply, result) = mpsc::channel();
        self.send(command(permit.clone(), reply))?;
        result
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| {
                if permit.cancel() {
                    UiInputPermit::EXPIRED
                } else {
                    UiInputPermit::UNKNOWN
                }
            })?
    }
}

pub struct LiveBridge {
    pub shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    pub js_tx: JsQueue,
    pub motion_tx: async_channel::Sender<MotionHostCmd>,
    pub host_input_tx: async_channel::Sender<HostInputJob>,
    pub ui_backend: Arc<dyn UiBackendHost>,
    ui_identity: cavetto_scene_mutation::ui_backend::UiBackendIdentity,
    #[cfg(feature = "devtools")]
    sm_debug_ctrl: Arc<Mutex<Option<cavetto_spidermonkey::DebugControl>>>,
    metadata: Mutex<BuildMetadata>,
    recording_input: Mutex<Option<(u64, Vec<cavetto_scene_mutation::contract::HostEvent>)>>,
    recording_lease: Mutex<Option<cavetto_runtime::protocol::RecordingLease>>,
    watch: Option<project::watch::Watch>,
    pub bundle_source: BundleSource,
    pub profile: String,
    pub framework: String,
    pub session_id: String,
    pub process_id: String,
    pub engine_version: String,
}

impl LiveBridge {
    fn dispatch_live_input(
        &self,
        req: &HostInputRequest,
        context: Option<&ExecutionContext>,
        explicit_recording: bool,
        recording_id: Option<&str>,
    ) -> Result<(HostInputOutcome, Option<RecordedHostInput>), String> {
        // Wait for named hitboxes to catch up without blocking the UI. Pointer
        // input uses the visible snapshot. Neither may cross a generation.
        let (frame_before, rev_before, generation) = {
            let (lock, painted) = &*self.shared;
            let mut g = lock.lock();
            let generation = g.generation;
            let deadline = Instant::now() + Duration::from_secs(2);
            while g.painted_input_scene(generation, req.target_id.is_some()).is_err() {
                if g.generation != generation {
                    return Err("stale input generation".into());
                }
                if painted.wait_until(&mut g, deadline).timed_out() {
                    return Err(UiInputPermit::EXPIRED.into());
                }
            }
            (g.frame_seq, g.scene.revision(), generation)
        };

        let (reply_tx, reply_rx) = mpsc::channel();
        let deadline = Instant::now() + Duration::from_secs(5);
        let permit = UiInputPermit::until(deadline);
        #[cfg(feature = "devtools")]
        let lifetime = InputTraceLifetime::default();
        #[cfg(feature = "devtools")]
        let receipt = Arc::new(Mutex::new(None));
        #[cfg(feature = "devtools")]
        let owner_recording = recording_id.and_then(|id| {
            self.js_tx.owner_recording.lock().clone().filter(|recording| recording.id == id)
        });
        #[cfg(feature = "devtools")]
        let owner_records = owner_recording.is_some();
        #[cfg(not(feature = "devtools"))]
        let owner_records = {
            let _ = recording_id;
            false
        };
        #[cfg(feature = "devtools")]
        let sink = context.map(|context| {
            Arc::new(TracedInputSink {
                queue: self.js_tx.clone(),
                permit: permit.clone(),
                retired: Arc::clone(&lifetime.0),
                context: (self.framework == "redux" && self.profile == "debug")
                    .then(|| context.clone()),
                receipt: Arc::clone(&receipt),
                recording: owner_recording.clone().map(|recording| Arc::new(ControlRecording {
                    recording,
                    context: context.clone(),
                    action: req.action.clone(),
                    target: req.target_id.clone(),
                })),
            }) as Arc<dyn UiEventSink>
        });
        #[cfg(not(feature = "devtools"))]
        let sink = {
            let _ = context;
            None
        };
        self.host_input_tx
            .try_send(HostInputJob {
                permit: permit.clone(),
                req: req.clone(),
                generation,
                sink,
                reply: reply_tx,
            })
            .map_err(|_| "host window unavailable for host.input".to_string())?;

        let dispatch = reply_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| {
                if permit.cancel() {
                    UiInputPermit::EXPIRED
                } else {
                    UiInputPermit::UNKNOWN
                }
            })??;

        let mut framework_flushed = false;
        for js_rx in dispatch.js_replies {
            js_rx
                .recv_timeout(Duration::from_secs(3))
                .map_err(|_| UiInputPermit::UNKNOWN)?
                .map_err(|error| format!("host.input listener failed: {error}"))?;
            framework_flushed = true;
        }

        #[cfg(feature = "devtools")]
        let receipt = receipt.lock().take();
        #[cfg(not(feature = "devtools"))]
        let receipt: Option<cavetto_spidermonkey::InputDispatchReceipt> = None;
        let (target_rev, target_gen, scene_committed) = {
            let g = self.shared.0.lock();
            let rev = receipt.map_or_else(|| g.scene.revision(), |result| result.scene_revision);
            (rev, g.generation, rev > rev_before)
        };

        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        if scene_committed {
            let deadline = Instant::now() + Duration::from_millis(800);
            while (g.frame_seq == frame_before
                || g.painted_generation < target_gen
                || (g.painted_generation == target_gen && g.painted_scene_rev < target_rev))
                && Instant::now() < deadline
            {
                if cv.wait_until(&mut g, deadline).timed_out() {
                    break;
                }
            }
        }
        if g.generation != generation {
            return Err("input generation retired during dispatch".into());
        }
        g.host_input_seq += 1;
        let seq = g.host_input_seq;
        let recorded = if owner_records {
            // The serial owner already handled this turn in dispatch order.
            None
        } else if explicit_recording {
            // Pass the batch and its turn receipt together to this requester.
            // A subsequent dispatcher cannot replace either in the legacy slot.
            receipt.map(|turn| RecordedHostInput {
                consumed: turn.consumed,
                scene_revision: turn.scene_revision,
                events: dispatch.delivered_events,
            })
        } else {
            *self.recording_input.lock() = Some((seq, dispatch.delivered_events));
            None
        };
        let rev_after = receipt.map_or_else(|| g.scene.revision(), |result| result.scene_revision);
        let frame_after = g.frame_seq;
        // None is an explicit loss of focus. Never restore an older frame's focus here.
        let focus_after = dispatch.focus_node_id;
        let monotonic_ns = g
            .started_at
            .map(|s| s.elapsed().as_nanos() as u64)
            .unwrap_or_else(|| seq.saturating_mul(1_000_000));

        Ok((HostInputOutcome {
            route: "host_input".to_string(),
            requested_target: req.target_id.clone(),
            resolved_point: dispatch.resolved_point,
            routed_node_id: dispatch.routed_node_id,
            routed_public_id: dispatch.routed_public_id,
            event_dispatched: true,
            listener_invoked: receipt.map_or(dispatch.listener_invoked, |result| result.consumed),
            focus_node_id: focus_after,
            framework_flushed,
            scene_committed,
            scene_revision: rev_after,
            frame_id: g.painted_scene.as_ref().map(|_| format!("frame-{frame_after}")),
            frame_changed: g.has_frame(frame_before, generation, rev_after),
            monotonic_ns,
            sequence: seq,
        }, recorded))
    }

    fn reload_build(&self, supplied: Option<(&str, &str)>) -> Result<u64, String> {
        if matches!(self.bundle_source, BundleSource::SignedApp(_)) {
            return Err("An installed release can only change through a verified update".into());
        }
        let mut bundle = self.bundle_source.load_for_reload(supplied)?;
        let mut metadata = bundle.take_metadata();
        let (next_gen, frame_before) = {
            let g = self.shared.0.lock();
            (g.generation + 1, g.frame_seq)
        };
        let (reply_tx, reply_rx) = mpsc::channel();
        let (commit, prepared) = mpsc::sync_channel(0);
        let started = Instant::now();
        self.js_tx
            .send(JsCmd::HotReload {
                bundle,
                new_gen: next_gen,
                commit,
                reply: reply_tx,
            })?;
        let revision = sm_host::wait_for_reload(prepared, reply_rx, reload::TRANSACTION_BUDGET);
        // The worker can commit and subsequently fail to paint. The runtime
        // advances to that generation even when no frame was acknowledged.
        if self.shared.0.lock().generation == next_gen {
            metadata.generation = next_gen;
            *self.metadata.lock() = metadata;
        }
        let rev = revision?;
        reload::wait_for_draw(&self.shared, started, frame_before, next_gen, rev)?;
        Ok(rev)
    }
}

impl HostDriver for LiveBridge {
    fn ui_backend_name(&self) -> &str {
        &self.ui_identity.backend_id
    }

    fn active_project_capabilities(
        &self,
    ) -> Option<cavetto_runtime::protocol::ProjectCapabilities> {
        let metadata = self.metadata.lock();
        let artifact = metadata.artifact.as_ref()?;
        Some(cavetto_runtime::protocol::ProjectCapabilities {
            app_id: artifact.artifact_id.clone(),
            code_revision: artifact.code_revision.clone(),
            declared: metadata.declarations.clone(),
        })
    }

    fn active_artifact(&self) -> Option<cavetto_runtime::update::ArtifactManifest> {
        self.metadata.lock().artifact.clone()
    }

    fn active_recording_bundle(&self) -> Option<(cavetto_runtime::update::ArtifactManifest, Vec<u8>)> {
        let metadata=self.metadata.lock();
        Some((metadata.artifact.clone()?,metadata.recording_source.clone()?))
    }

    fn start_recording_input_capture_with_lease(
        &self,
        recording_id: &str,
        artifact_digest: &str,
        lease: &cavetto_runtime::protocol::RecordingLease,
    ) -> Result<cavetto_runtime::protocol::RecordingInputMode, String> {
        if self.metadata.lock().artifact.as_ref().is_none_or(|artifact| artifact.artifact_digest != artifact_digest) {
            return Err("recording source changed before capture".into());
        }
        #[cfg(feature = "devtools")]
        if self.ui_identity.supports_window_loop
            && matches!(self.ui_identity.platform_os.as_str(), "linux" | "macos" | "windows")
            && !self.js_tx.workspace_find
        {
            *self.js_tx.owner_recording.lock() = Some(Arc::new(OwnerRecording {
                id: recording_id.to_owned(),
                artifact_digest: artifact_digest.to_owned(),
                lease: lease.clone(),
            }));
        }
        #[cfg(not(feature = "devtools"))]
        let _ = recording_id;
        *self.recording_lease.lock() = Some(lease.clone());
        Ok(cavetto_runtime::protocol::RecordingInputMode::Legacy)
    }

    fn clear_recording_input_capture(&self) {
        #[cfg(feature = "devtools")]
        { *self.js_tx.owner_recording.lock() = None; }
        *self.recording_lease.lock() = None;
        *self.recording_input.lock() = None;
    }

    fn take_recording_input(&self, sequence: u64) -> Option<serde_json::Value> {
        let (actual, events) = self.recording_input.lock().take()?;
        let lease = self.recording_lease.lock().clone();
        (actual == sequence && !events.is_empty()
            && lease.as_ref().is_none_or(|lease| lease.is_current()))
        .then(|| serde_json::json!({"events": events}))
    }

    fn take_source_map(&self) -> Option<cavetto_runtime::sourcemap::ParsedSourceMap> {
        self.metadata.lock().map.take()
    }

    fn snapshot_scene(&self) -> Scene {
        self.shared.0.lock().scene.clone()
    }

    fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
        self.shared.0.lock().bounds_by_node.clone()
    }

    fn focused_node(&self) -> Option<u64> {
        self.shared.0.lock().focused_node
    }

    fn frame_id(&self) -> Option<String> {
        Some(format!("frame-{}", self.shared.0.lock().frame_seq))
    }

    fn coherent_observation(&self) -> cavetto_runtime::CoherentHostSnapshot {
        let g = self.shared.0.lock();
        let logical_scene = g.scene.clone();
        let logical_rev = logical_scene.revision();
        let has_painted = g.painted_scene.is_some();
        let rendered_scene = g
            .painted_scene
            .clone()
            .unwrap_or_else(|| logical_scene.clone());
        let rendered_rev = if has_painted {
            g.painted_scene_rev
        } else {
            logical_rev
        };
        let mut bounds = if has_painted {
            g.painted_bounds.clone()
        } else {
            g.bounds_by_node.clone()
        };
        for (id, rect) in g.collapsed_layout() {
            bounds.insert(id, rect.clone());
        }
        let focused_node = if has_painted {
            g.painted_focused
        } else {
            g.focused_node
        };
        let bounds_consistent =
            has_painted && g.painted_generation == g.generation
                && rendered_scene.same_snapshot(&logical_scene)
                && (logical_rev == 0 || !g.painted_bounds.is_empty());
        cavetto_runtime::CoherentHostSnapshot {
            logical_scene,
            rendered_scene,
            bounds,
            focused_node,
            window_id: "main-window".to_string(),
            logical_scene_revision: logical_rev,
            rendered_scene_revision: rendered_rev,
            frame_seq: g.frame_seq,
            frame_id: Some(format!("frame-{}", g.frame_seq)),
            bounds_consistent,
        }
    }

    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        self.ui_backend.capture_frame_png()
    }

    fn capture_render_png(
        &self,
        width: Option<u32>,
        height: Option<u32>,
        scale_factor: Option<f32>,
    ) -> Result<Vec<u8>, String> {
        let g = self.shared.0.lock();
        let scene = g.painted_scene.clone().unwrap_or_else(|| g.scene.clone());
        drop(g);
        let w = width.unwrap_or(960);
        let h = height.unwrap_or(640);
        let scale = scale_factor.unwrap_or(1.0);
        self.ui_backend.capture_render_png(&scene, w, h, scale)
    }

    fn gpu_renderer_name(&self) -> String {
        self.ui_backend.gpu_renderer_name()
    }

    fn render_capture_renderer_name(&self) -> String {
        self.ui_backend.render_capture_renderer_name()
    }

    fn dispatch_host_input(&self, req: &HostInputRequest) -> Result<HostInputOutcome, String> {
        self.dispatch_traced_host_input(req, None)
    }

    fn dispatch_traced_host_input(
        &self,
        req: &HostInputRequest,
        context: Option<&ExecutionContext>,
    ) -> Result<HostInputOutcome, String> {
        self.dispatch_live_input(req, context, false, None).map(|(outcome, _)| outcome)
    }

    fn dispatch_host_input_for_recording(
        &self,
        req: &HostInputRequest,
        context: &ExecutionContext,
    ) -> Result<(HostInputOutcome, Option<RecordedHostInput>), String> {
        self.dispatch_live_input(req, Some(context), true, None)
    }

    fn dispatch_host_input_for_recording_id(
        &self,
        req: &HostInputRequest,
        context: &ExecutionContext,
        recording_id: &str,
    ) -> Result<(HostInputOutcome, Option<RecordedHostInput>), String> {
        self.dispatch_live_input(req, Some(context), true, Some(recording_id))
    }

    fn invoke_framework_action(
        &self,
        target_id: &str,
        action: &str,
        value: Option<&Value>,
    ) -> Result<HostInputOutcome, String> {
        let (scene, generation, frame_before, rev_before, seq, monotonic_ns) = {
            let mut g = self.shared.0.lock();
            g.host_input_seq += 1;
            let seq = g.host_input_seq;
            let mono = g
                .started_at
                .map(|s| s.elapsed().as_nanos() as u64)
                .unwrap_or_else(|| seq.saturating_mul(1_000_000));
            (g.scene.clone(), g.generation, g.frame_seq, g.scene.revision(), seq, mono)
        };

        let (nid, chain) = framework_events::resolve(
            &scene,
            target_id,
            action,
            value,
            framework_events::Stamp {
                window: "main",
                frame: frame_before,
                sequence: seq,
                monotonic_ns,
            },
        )?;

        invoke::submit(&self.js_tx, generation, chain, Duration::from_secs(3))?;

        let target_rev = {
            let g = self.shared.0.lock();
            g.scene.revision()
        };
        let scene_committed = target_rev > rev_before;

        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        if scene_committed {
            let deadline = Instant::now() + Duration::from_millis(500);
            while g.generation == generation && !g.has_frame(frame_before, generation, target_rev)
                && Instant::now() < deadline {
                cv.wait_until(&mut g, deadline);
            }
        }
        if g.generation != generation {
            return Err("framework input generation retired during dispatch".into());
        }
        let rev_after = g.scene.revision();
        let frame_after = g.frame_seq;
        Ok(HostInputOutcome {
            route: "framework_invoke".to_string(),
            requested_target: Some(target_id.to_string()),
            resolved_point: None,
            routed_node_id: Some(nid),
            routed_public_id: Some(target_id.to_string()),
            event_dispatched: false,
            listener_invoked: true,
            focus_node_id: g.focused_node,
            framework_flushed: true,
            scene_committed,
            scene_revision: rev_after,
            frame_id: g.painted_scene.as_ref().map(|_| format!("frame-{frame_after}")),
            frame_changed: g.has_frame(frame_before, generation, rev_after),
            monotonic_ns,
            sequence: seq,
        })
    }

    fn wait_for_host_change(
        &self,
        previous: &cavetto_runtime::CoherentHostSnapshot,
        max_wait: Duration,
    ) -> bool {
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        let frame_before = previous.frame_seq;
        let rev_before = previous.logical_scene_revision;
        if !g.scene.same_snapshot(&previous.logical_scene) {
            return true;
        }
        let js_before = g.js_dispatch_seq;
        let deadline = Instant::now() + max_wait;
        while g.frame_seq == frame_before
            && g.scene.same_snapshot(&previous.logical_scene)
            && g.js_dispatch_seq == js_before
            && Instant::now() < deadline
        {
            if cv.wait_until(&mut g, deadline).timed_out() {
                break;
            }
        }
        g.frame_seq != frame_before
            || g.scene.revision() != rev_before
            || !g.scene.same_snapshot(&previous.logical_scene)
            || g.js_dispatch_seq != js_before
    }

    fn trigger_hot_reload(&self) -> Result<u64, String> {
        self.reload_build(None)
    }

    fn reload_source(&self, source: &str, artifact_id: &str) -> Result<u64, String> {
        self.reload_build(Some((source, artifact_id)))
    }

    fn target_descriptor(&self) -> DebugTargetDescriptor {
        let gen = self.shared.0.lock().generation;
        DebugTargetDescriptor {
            session_id: self.session_id.clone(),
            generation_id: format!("gen-{gen}"),
            process_instance_id: self.process_id.clone(),
            framework: self.framework.clone(),
            engine: cavetto_runtime::EngineIdentity::SpiderMonkey {
                engine_version: self.engine_version.clone(),
                execution_mode: if self.ui_identity.supports_window_loop {
                    "native-window"
                } else {
                    "native-headless"
                }.into(),
            },
            build_profile: self.profile.clone(),
            scope_debug_supported: scope_debug_supported(),
            source_breakpoints_supported: scope_debug_supported(),
        }
    }

    #[cfg(feature = "devtools")]
    fn set_debugger_lease(&self, remaining: Duration) {
        if let Some(ctrl) = self.sm_debug_ctrl.lock().as_ref() {
            ctrl.set_lease(remaining);
        }
    }

    #[cfg(feature = "devtools")]
    fn take_debugger_expiry(&self) -> bool {
        self.sm_debug_ctrl.lock().as_ref().is_some_and(|ctrl| ctrl.take_expired_pause())
    }

    #[cfg(feature = "devtools")]
    fn disconnect_debugger(&self, closing: bool) -> bool {
        if let Some(ctrl) = self.sm_debug_ctrl.lock().as_ref() {
            if closing {
                ctrl.shutdown();
            } else {
                ctrl.disconnect();
            }
        }
        true
    }

    #[cfg(feature = "devtools")]
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        let Some(ctrl) = self.sm_debug_ctrl.lock().clone() else {
            return Ok(None);
        };
        if ctrl.arm_pause()? {
            return Ok(ctrl.take_pause_frames(Duration::ZERO));
        }
        let _ = self.js_tx.send(JsCmd::DebugSync);
        Ok(ctrl.take_pause_frames(Duration::from_millis(600)))
    }

    #[cfg(feature = "devtools")]
    fn set_breakpoint(&self, file: &str, line: u32) -> Result<(), String> {
        let ctrl = self
            .sm_debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active SpiderMonkey debug handle".to_string())?;
        ctrl.set_breakpoint(file, line)?;
        if !ctrl.is_paused() {
            let _ = self.js_tx.send(JsCmd::DebugSync);
        }
        Ok(())
    }

    #[cfg(feature = "devtools")]
    fn poll_active_pause_frames(&self) -> Option<(String, Vec<Value>)> {
        self.sm_debug_ctrl
            .lock()
            .as_ref()
            .and_then(|c| c.take_pending_pause())
    }

    #[cfg(feature = "devtools")]
    fn step_or_continue_debugger(&self, action: &str) -> Result<(), String> {
        let ctrl = self
            .sm_debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active SpiderMonkey debug handle".to_string())?;
        ctrl.step_or_continue(action, Duration::from_secs(10))
    }

    #[cfg(not(feature = "devtools"))]
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        Err("UNSUPPORTED_CAPABILITY: this host has no debugger".into())
    }

    #[cfg(not(feature = "devtools"))]
    fn step_or_continue_debugger(&self, _action: &str) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: this host has no debugger".into())
    }

    fn host_telemetry(&self) -> Value {
        let rss = current_process_rss_kib();
        // The watch handle exists only for a control-server debug SDK project.
        // Copy its committed identity before sampling the UI, without nesting locks.
        let build = self.watch.as_ref().and_then(|_| {
            let metadata = self.metadata.lock();
            let artifact = metadata.artifact.as_ref().filter(|build| build.build_profile == "debug")?;
            Some((metadata.generation, artifact.code_revision.clone()))
        });
        let project_watch = self.watch.as_ref().and_then(|watch| {
            watch.snapshot(build.as_ref().map(|(_, revision)| revision.as_str()))
        });
        let g = self.shared.0.lock();
        let mut telemetry = json!({
            "project_watch": project_watch,
            "first_frame_ms": g.first_frame_ms,
            "generation_frame": reload::timing(&g),
            "last_paint_gap_us": g.last_paint_gap_us,
            "last_publish_wait_ns": g.last_publish_wait_ns,
            "last_publish_hold_ns": g.last_publish_hold_ns,
            "superseded_timings": g.superseded_timings,
            "stale_dispatches": g.stale_dispatches,
            "failed_dispatches": g.failed_dispatches,
            "failed_publishes": g.failed_publishes,
            "last_publish_error": g.last_publish_error,
            "failed_timer_polls": g.failed_timer_polls,
            "frame_seq": g.frame_seq,
            "js_dispatch_seq": g.js_dispatch_seq,
            "js_queue": self.js_tx.telemetry(),
            "last_t0_to_t1_js_scene_us": g.last_t0_to_t1_us,
            "last_t1_to_t2_queue_wait_us": g.last_t1_to_t2_us,
            "last_t2_to_t3_render_body_us": g.last_t2_to_t3_us,
            "last_t0_to_t3_action_total_us": g.last_t0_to_t3_us,
            "process_rss_kib": rss,
            "t4_gpu_present_latency_ms": Value::Null
        });
        if cfg!(target_os = "linux") && self.watch.is_some() {
            telemetry["generation"] = json!(g.generation);
            telemetry["project_frame"] = build
                .and_then(|(generation, revision)| reload::linux_project_frame(&g, generation, &revision))
                .unwrap_or(Value::Null);
        }
        telemetry
    }

    fn run_matched_benchmark(&self, steps: usize) -> Result<Value, String> {
        if steps == 0 {
            return Err("benchmark needs at least one action".into());
        }
        let (init_tx, init_rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::RunMatchedInit { reply: init_tx })?;
        let has_matched = init_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "matched init timeout".to_string())??;

        let mut t0_t1_samples = Vec::with_capacity(steps);
        let mut t1_t2_samples = Vec::with_capacity(steps);
        let mut t2_t3_samples = Vec::with_capacity(steps);
        let mut t0_t3_samples = Vec::with_capacity(steps);
        let mut total_ops: usize = 0;

        let interactive_target = if !has_matched {
            let scene = self.snapshot_scene();
            if scene.find_by_public_id("theme-toggle-btn").is_some() {
                Some("theme-toggle-btn")
            } else if scene.find_by_public_id("uk-btn").is_some() {
                Some("uk-btn")
            } else if scene.find_by_public_id("tab-overlays-btn").is_some() {
                Some("tab-overlays-btn")
            } else {
                None
            }
        } else {
            None
        };

        let suite_start = Instant::now();
        for step in 1..=steps {
            let (frame_before, generation, dispatch_before) = {
                let state = self.shared.0.lock();
                (state.frame_seq, state.generation, state.js_dispatch_seq)
            };
            if has_matched {
                let (st_tx, st_rx) = mpsc::channel();
                self.js_tx
                    .send(JsCmd::RunMatchedStep {
                        step_index: step,
                        reply: st_tx,
                    })?;
                let (op_delta, _) = st_rx
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(|_| format!("matched step {step} JS timeout"))??;
                total_ops += op_delta;

                let (lock, cv) = &*self.shared;
                let mut g = lock.lock();
                let step_target_rev = g.scene.revision();
                let deadline = Instant::now() + Duration::from_millis(500);
                while (!g.has_frame(frame_before, generation, step_target_rev)
                    || g.last_timing_dispatch <= dispatch_before)
                    && Instant::now() < deadline
                {
                    cv.wait_until(&mut g, deadline);
                }
                if g.has_frame(frame_before, generation, step_target_rev)
                    && g.has_action_timing(dispatch_before)
                {
                    t0_t1_samples.push(g.last_t0_to_t1_us);
                    t1_t2_samples.push(g.last_t1_to_t2_us);
                    t2_t3_samples.push(g.last_t2_to_t3_us);
                    t0_t3_samples.push(g.last_t0_to_t3_us);
                }
            } else {
                let tid = interactive_target.ok_or_else(|| {
                    "neither __cavettoMatchedStep nor a standard interactive button (theme-toggle-btn / tab-overlays-btn) is present".to_string()
                })?;
                let rev_before = self.snapshot_scene().operations();
                let outcome = self.dispatch_host_input(&HostInputRequest {
                    target_id: Some(tid.to_string()),
                    point: None,
                    anchor: InputAnchor::Center,
                    offset: None,
                    action: "click".to_string(),
                    value: None,
                    click_count: Some(1),
                    modifiers: None,
                    scroll_delta: None,
                    allow_ambiguous: false,
                })?;
                let rev_after = self.snapshot_scene().operations();
                total_ops += rev_after.saturating_sub(rev_before);
                let g = self.shared.0.lock();
                if g.has_frame(frame_before, generation, outcome.scene_revision)
                    && g.has_action_timing(dispatch_before)
                {
                    t0_t1_samples.push(g.last_t0_to_t1_us);
                    t1_t2_samples.push(g.last_t1_to_t2_us);
                    t2_t3_samples.push(g.last_t2_to_t3_us);
                    t0_t3_samples.push(g.last_t0_to_t3_us);
                }
            }
        }
        if t0_t3_samples.len() != steps {
            return Err(format!("missing paint timing for {} of {steps} actions", steps - t0_t3_samples.len()));
        }
        let elapsed_ms = suite_start.elapsed().as_secs_f64() * 1000.0;

        t0_t1_samples.sort_unstable();
        t1_t2_samples.sort_unstable();
        t2_t3_samples.sort_unstable();
        t0_t3_samples.sort_unstable();

        let mean_t0_t3 = if t0_t3_samples.is_empty() {
            0.0
        } else {
            t0_t3_samples.iter().map(|&v| v as f64).sum::<f64>() / (t0_t3_samples.len() as f64)
        };

        Ok(json!({
            "mode": if has_matched { "matched_workload_step" } else { "interactive_host_action" },
            "framework": self.framework,
            "steps": steps,
            "matched_op_count": total_ops,
            "elapsed_ms": (elapsed_ms * 100.0).round() / 100.0,
            "t0_to_t1_p50_us": percentile_us(&t0_t1_samples, 0.50),
            "t1_to_t2_p50_us": percentile_us(&t1_t2_samples, 0.50),
            "t2_to_t3_p50_us": percentile_us(&t2_t3_samples, 0.50),
            "p50_us": percentile_us(&t0_t3_samples, 0.50),
            "p95_us": percentile_us(&t0_t3_samples, 0.95),
            "p99_us": percentile_us(&t0_t3_samples, 0.99),
            "max_us": t0_t3_samples.last().copied().unwrap_or(0),
            "mean_us": (mean_t0_t3 * 10.0).round() / 10.0,
            "dropped_or_overwritten": steps - t0_t3_samples.len(),
            "process_rss_kib": current_process_rss_kib(),
            "t4_gpu_present_latency_ms": Value::Null
        }))
    }

    fn motion_snapshot(&self) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Snapshot { reply: tx })
            .map_err(|_| "motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "motion.snapshot timed out".to_string())?
    }

    fn motion_graph(&self) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Graph { reply: tx })
            .map_err(|_| "motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "motion.graph timed out".to_string())?
    }

    fn motion_trace(&self, limit: usize) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Trace { limit, reply: tx })
            .map_err(|_| "motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "motion.trace timed out".to_string())?
    }

    fn motion_clock_set_mode(&self, mode: &str) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::SetMode {
                mode: mode.to_string(),
                reply: tx,
            })
            .map_err(|_| "motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "clock.set_mode timed out".to_string())?
    }

    fn motion_clock_reset(&self, start_us: u64, mode: &str) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::ResetClock {
                start_us,
                mode: mode.to_string(),
                reply: tx,
            })
            .map_err(|_| "motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "clock.reset timed out".to_string())?
    }

    fn motion_clock_advance(&self, delta_ms: f64) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Advance {
                delta_ms,
                reply: tx,
            })
            .map_err(|_| "motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "clock.advance timed out".to_string())?
    }

    fn motion_clock_step_frame(&self, dt_ms: Option<f64>) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::StepFrame { dt_ms, reply: tx })
            .map_err(|_| "motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "clock.step_frame timed out".to_string())?
    }

    fn motion_evaluate(&self, spec: &Value) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Evaluate {
                spec: spec.clone(),
                reply: tx,
            })
            .map_err(|_| "motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "motion.evaluate timed out".to_string())?
    }

    fn motion_replay_trajectory(&self, steps: &Value) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::ReplayTrajectory {
                steps: steps.clone(),
                reply: tx,
            })
            .map_err(|_| "motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "ui.trajectory timed out".to_string())?
    }

    #[cfg(feature = "devtools")]
    fn read_provider_fields(&self, provider_id: Option<&str>) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::ReadProviders {
                provider_id: provider_id.map(str::to_string),
                reply: tx,
            })?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "read_provider_fields timed out".to_string())?
    }

    #[cfg(feature = "devtools")]
    fn dispatch_state_edit(&self, provider_id: &str, field: &str, value: &Value) -> Result<Value, String> {
        let val = self.js_tx.management(Duration::from_secs(5), |permit, reply| {
            JsCmd::EditProvider {
                permit,
                provider_id: provider_id.to_string(),
                field: field.to_string(),
                value: value.clone(),
                reply,
            }
        })?;
        Ok(val.get("readback").cloned().unwrap_or(val))
    }

    #[cfg(feature = "devtools")]
    fn dispatch_store_action(&self, store_id: &str, action: &Value) -> Result<Value, String> {
        self.js_tx.management(Duration::from_secs(5), |permit, reply| {
            JsCmd::DispatchStoreAction {
                permit,
                store_id: store_id.to_string(),
                action: action.clone(),
                reply,
            }
        })
    }

    #[cfg(feature = "devtools")]
    fn install_host_override(&self, kind: &str, config: &Value) -> Result<Value, String> {
        self.js_tx.management(Duration::from_secs(5), |permit, reply| {
            JsCmd::InstallHostOverride {
                permit,
                kind: kind.to_string(),
                config: config.clone(),
                reply,
            }
        })
    }

    #[cfg(feature = "devtools")]
    fn remove_host_override(&self, id: &str) -> Result<(), String> {
        self.js_tx.management(Duration::from_secs(5), |permit, reply| {
            JsCmd::RemoveHostOverride {
                permit,
                id: id.to_string(),
                reply,
            }
        })
    }

    fn live_capabilities(&self) -> cavetto_runtime::LiveHostCapabilities {
        cavetto_runtime::LiveHostCapabilities {
            interactive: true,
            eval: cfg!(feature = "devtools"),
            source_reload: matches!(&self.bundle_source, BundleSource::FilePath { path, .. } if project::is_project(path)),
            provider_edit: cfg!(feature = "devtools"),
            store_dispatch: cfg!(feature = "devtools"),
            replay: cfg!(feature = "devtools"),
        }
    }

    fn hmr_supported(&self) -> bool {
        true
    }

    #[cfg(feature = "devtools")]
    fn eval_source_in_scene(&self, source: &str, source_url: &str) -> Result<String, String> {
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::EvalSource {
                source: source.to_string(),
                source_url: source_url.to_string(),
                reply: tx,
            })?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "eval_source_in_scene timed out".to_string())?
    }

    #[cfg(feature = "devtools")]
    fn debugger_eval_in_frame(&self, frame_index: u32, expression: &str) -> Result<Value, String> {
        let ctrl = self
            .sm_debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active SpiderMonkey debug handle".to_string())?;
        ctrl.eval_in_frame(frame_index, expression, Duration::from_secs(10))
    }

    #[cfg(feature = "devtools")]
    fn debugger_snapshot(&self) -> Result<Value, String> {
        let ctrl = self
            .sm_debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active SpiderMonkey debug handle".to_string())?;
        ctrl.snapshot(Duration::from_secs(10))
    }

    #[cfg(feature = "devtools")]
    fn debugger_set_variable_in_frame(
        &self,
        frame_index: u32,
        name: &str,
        value: &Value,
    ) -> Result<Value, String> {
        let ctrl = self
            .sm_debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active SpiderMonkey debug handle".to_string())?;
        ctrl.set_variable_in_frame(frame_index, name, value, Duration::from_secs(10))
    }

    #[cfg(feature = "devtools")]
    fn open_replay_target(
        &self,
        manifest: &Value,
        artifact_bytes: Option<&[u8]>,
    ) -> Result<Box<dyn cavetto_runtime::recording::ReplayTargetSession>, String> {
        Ok(Box::new(crate::replay_target::SpiderMonkeyReplayTarget::new(
            manifest,
            artifact_bytes,
        )?))
    }

    fn render_stats(&self) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::RenderStats { reply: tx })
            .map_err(|_| "render host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(15))
            .map_err(|_| "render.stats timed out".to_string())?
    }

    fn storage_usage(&self) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::StorageUsage { reply: tx })
            .map_err(|_| "JS host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "storage.usage timed out".to_string())?
    }

    fn storage_cleanup(&self, scope: &str, app: Option<&str>) -> Result<Value, String> {
        self.js_tx.management(Duration::from_secs(10), |permit, reply| {
            JsCmd::StorageCleanup {
                permit,
                scope: scope.to_string(),
                app: app.map(str::to_string),
                reply,
            }
        })
    }

    fn storage_export_home(
        &self,
        dest_dir: &str,
        paths: Option<&[String]>,
    ) -> Result<Value, String> {
        self.js_tx.management(Duration::from_secs(10), |permit, reply| {
            JsCmd::StorageExportHome {
                permit,
                dest_dir: dest_dir.to_string(),
                paths: paths.map(|p| p.to_vec()),
                reply,
            }
        })
    }

    fn storage_uninstall(&self, app: &str, level: &str) -> Result<Value, String> {
        self.js_tx.management(Duration::from_secs(10), |permit, reply| {
            JsCmd::StorageUninstall {
                permit,
                app: app.to_string(),
                level: level.to_string(),
                reply,
            }
        })
    }
}


/// The executing VM's subject and the verified package identity for a signed launch.
///
/// Task authorization and recovery still require a separate Core decision.
pub struct SignedLaunch {
    subject: Subject,
    publisher: String,
    archive_digest: String,
}

impl SignedLaunch {
    fn bind(subject: &Subject, app: &InstalledApp) -> Result<Self, String> {
        if !app.owns_launch_subject(subject)
            || subject.app() != app.info.id
            || subject.installation() != app.installation
            || subject.version() != app.info.version
        {
            return Err("signed launch subject does not match the verified installation".into());
        }
        Ok(Self {
            subject: subject.clone(),
            publisher: app.info.publisher.clone(),
            archive_digest: app.info.digest.clone(),
        })
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn publisher(&self) -> &str {
        &self.publisher
    }

    pub fn archive_digest(&self) -> &str {
        &self.archive_digest
    }
}

/// Own the runtime and JS worker for the lifetime of the application window.
/// An attached control server can come and go independently.
#[must_use]
pub struct HostLifetime {
    pub runtime: Arc<CavettoRuntime>,
    /// SDK launcher feedback, owned by the native host process.
    #[cfg(feature = "control-server")]
    pub watch: Option<project::watch::Watch>,
    queue: JsQueue,
    owner: Option<std::thread::JoinHandle<()>>,
    signed_launch: Option<SignedLaunch>,
}

impl HostLifetime {
    /// Process-local identity from the signed VM startup, while its subject is live.
    pub fn signed_launch(&self) -> Option<&SignedLaunch> {
        self.signed_launch
            .as_ref()
            .filter(|launch| launch.subject.is_live())
    }
}

impl Drop for HostLifetime {
    fn drop(&mut self) {
        self.queue.close();
        // The queue cannot service a sentinel while the VM is parked at
        // a breakpoint. Disconnect through the controller before joining.
        self.runtime.shutdown_debugger();
        if let Some(owner) = self.owner.take() {
            let _ = owner.join();
        }
    }
}

pub struct HostRuntimeInit {
    pub lifetime: HostLifetime,
    pub shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    pub js_tx: JsQueue,
    pub wake_rx: async_channel::Receiver<()>,
    pub ui_backend: Arc<dyn UiBackendHost>,
}

/// Start the application itself. No transport, listener or credential is needed.
pub fn start_host(
    bundle_source: BundleSource,
    framework: String,
    profile: String,
    data_dir: &std::path::Path,
    ui_backend: Arc<dyn UiBackendHost>,
) -> Result<HostRuntimeInit, String> {
    start_host_with_node_selection(
        bundle_source,
        framework,
        profile,
        data_dir,
        ui_backend,
        None,
    )
}

/// Start a development host with an explicit Node selection from the launcher.
///
/// # Errors
/// Rejects a bundle outside the launch selection or a failed host startup.
pub fn start_host_with_node_selection(
    bundle_source: BundleSource,
    framework: String,
    profile: String,
    data_dir: &std::path::Path,
    ui_backend: Arc<dyn UiBackendHost>,
    selection: Option<&str>,
) -> Result<HostRuntimeInit, String> {
    start_configured(
        bundle_source, framework, profile, data_dir, ui_backend, selection, LaunchOptions::default(),
    )
}

/// Launch a Core-verified desktop installation with optional process-local limits.
///
/// # Errors
/// Returns the policy validation or host startup error.
pub fn start_signed_host(
    app: Arc<cavetto_core::app::InstalledApp>,
    limits: Option<LaunchLimits>,
    data_dir: &std::path::Path,
    ui_backend: Arc<dyn UiBackendHost>,
) -> Result<HostRuntimeInit, String> {
    start_configured(
        BundleSource::SignedApp(app),
        "solid".into(),
        "release".into(),
        data_dir,
        ui_backend,
        None,
        LaunchOptions { limits, ..LaunchOptions::default() },
    )
}

/// Start the packaged workspace with explicitly pinned, installed Save roles.
/// No developer bundle, installation or capability grant is accepted here.
///
/// # Errors
/// Returns an error for invalid inputs or an unavailable installation.
#[cfg(feature = "bundled-desktop")]
pub fn start_mounted_host(
    feed: Option<PathBuf>,
    mounts: desktop::save_mounts::DesktopSaveMounts,
    data_dir: &std::path::Path,
    ui_backend: Arc<dyn UiBackendHost>,
) -> Result<HostRuntimeInit, String> {
    start_configured(
        BundleSource::Bundled { feed },
        "foundation".into(),
        "release".into(),
        data_dir,
        ui_backend,
        None,
        LaunchOptions { limits: None, mounts: Some(mounts) },
    )
}

#[derive(Default)]
struct LaunchOptions {
    limits: Option<LaunchLimits>,
    #[cfg(feature = "bundled-desktop")]
    mounts: Option<desktop::save_mounts::DesktopSaveMounts>,
}

fn start_configured(
    bundle_source: BundleSource,
    framework: String,
    profile: String,
    data_dir: &std::path::Path,
    ui_backend: Arc<dyn UiBackendHost>,
    selection: Option<&str>,
    options: LaunchOptions,
) -> Result<HostRuntimeInit, String> {
    #[cfg(not(feature = "node-compat"))]
    if selection.is_some() {
        return Err("Node selection requires the node-compat host feature".into());
    }
    let mut bundle = bundle_source.load_bundle()?;
    #[cfg(feature = "node-compat")]
    let node_artifacts = bundle.selected_node_artifacts(&profile, selection)?;
    let mut metadata = bundle.take_metadata();
    let framework = match &bundle {
        RuntimeBundle::Foundation(_) => "foundation".to_owned(),
        RuntimeBundle::App(_) => framework,
    };

    let grants = match &bundle_source {
        BundleSource::Installed { session, .. } => Some(session.grants_path()),
        _ => None,
    };
    let services = RuntimeServices::open(data_dir, grants, default_host_backend)?;
    let session = SessionState::new(
        "cavetto",
        std::env::consts::OS,
        bundle_source.label(),
        framework.clone(),
        profile.clone(),
    );
    let session_id = session.session_id.clone();
    let process_id = session.runtime_process_instance_id.clone();

    let (motion_tx, motion_rx) = async_channel::unbounded();
    let (host_input_tx, host_input_rx) = async_channel::unbounded();
    let init_state = SharedHostState {
        generation: 1,
        started_at: Some(Instant::now()),
        motion_rx: Some(motion_rx),
        host_input_rx: Some(host_input_rx),
        ..Default::default()
    };
    metadata.generation = init_state.generation;
    let shared = Arc::new((Mutex::new(init_state), Condvar::new()));
    // Wakes are level-triggered. Commands and Scene deltas are not coalesced.
    let (wake_tx, wake_rx) = async_channel::bounded(1);
    #[cfg(feature = "devtools")]
    let tools = sm_host::DevTools {
        inspector: Arc::new(Mutex::new(Some(services.inspector.clone()))),
        ..Default::default()
    };

    let ui_backend_identity = ui_backend.identity();
    #[cfg(feature = "devtools")]
    let dependency: sm_host::DependencySlot = Default::default();
    let (js_tx, startup, owner) = sm_host::spawn(
        bundle,
        data_dir.join("apps"),
        shared.clone(),
        wake_tx,
        sm_host::HostServices {
            limits: options.limits,
            #[cfg(feature = "bundled-desktop")]
            mounts: options.mounts,
            #[cfg(feature = "node-compat")]
            node_artifacts,
            #[cfg(feature = "node-compat")]
            node_http_evidence: Some(services.node_http_evidence(&session)),
            #[cfg(feature = "devtools")]
            tools: tools.clone(),
            #[cfg(feature = "devtools")]
            dependency: dependency.clone(),
            input_observer: Some(services.host_input_observer(&session, &ui_backend_identity.backend_id)),
            source: Some(bundle_source.clone()),
            #[cfg(all(target_os = "ios", feature = "bundled-desktop", not(feature = "control-server")))]
            reader_backend: (profile == "release"
                && matches!(&bundle_source, BundleSource::Bundled { feed: None })
                && ui_backend.has_ios_presenter())
                .then(|| ui_backend.clone()),
        },
    )?;

    let watch = (cfg!(feature = "control-server") && profile == "debug"
        && matches!(&bundle_source, BundleSource::FilePath { path, .. } if project::is_project(path)))
        .then(project::watch::Watch::default);
    let driver = Arc::new(LiveBridge {
        watch: watch.clone(),
        shared: shared.clone(),
        js_tx: js_tx.clone(),
        motion_tx,
        host_input_tx,
        ui_backend: ui_backend.clone(),
        ui_identity: ui_backend_identity.clone(),
        #[cfg(feature = "devtools")]
        sm_debug_ctrl: tools.control,
        metadata: Mutex::new(metadata),
        recording_input: Mutex::new(None),
        recording_lease: Mutex::new(None),
        bundle_source: bundle_source.clone(),
        profile: profile.clone(),
        framework: framework.clone(),
        session_id,
        process_id,
        engine_version: startup.engine_version,
    });

    let runtime = CavettoRuntime::bind(session, services, driver);
    #[cfg(feature = "devtools")]
    if framework == "redux" && profile == "debug" {
        let weak = Arc::downgrade(&runtime);
        let subject = runtime.session_snapshot().app_id;
        *dependency.lock() = Some(Arc::new(move |generation, port, parent| {
            weak.upgrade().ok_or_else(|| "DEPENDENCY_CONTEXT_CLOSED".to_string())?
                .consume_input_dependency(&subject, generation, port, parent)
        }));
        js_tx.send(JsCmd::DebugSync)?;
    }

    {
        let sess = runtime.session_snapshot();
        runtime.inspector.register_module(
            "runtime_host",
            "rust_provider",
            &sess.generation_id,
            json!({
                "framework": framework,
                "profile": profile,
                "bundle": bundle_source.label(),
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "engine": "spidermonkey",
                "scope_debug_supported": scope_debug_supported(),
                "ui_backend": ui_backend_identity
            }),
            "cavetto-dev-host host metadata",
        );
    }

    Ok(HostRuntimeInit {
        lifetime: HostLifetime {
            runtime,
            #[cfg(feature = "control-server")]
            watch,
            queue: js_tx.clone(),
            owner: Some(owner),
            signed_launch: startup.signed_launch,
        },
        shared,
        js_tx,
        wake_rx,
        ui_backend,
    })
}

#[cfg(all(test, feature = "devtools"))]
mod tests {
    use super::replay_target::SpiderMonkeyReplayTarget;
    use cavetto_runtime::recording::{InputFamily, RecordingEntry, ReplayPolicy, ReplayTargetSession};
    use serde_json::json;

    #[test]
    fn fresh_vm_replay_target_executes_js_bundle_and_boundary_entries() {
        let js_bundle = br#"
            var _count = 0;
            var _overrides = {};
            globalThis.__cavettoReadProviders = function() {
                return JSON.stringify([{ provider_id: "counter", values: { count: _count } }]);
            };
            globalThis.__cavettoDispatchStoreAction = function(arg) {
                var parsed = typeof arg === "string" ? JSON.parse(arg) : arg;
                if (parsed.action && parsed.action.type === "inc") {
                    _count += Number(parsed.action.by || 1);
                }
                return JSON.stringify({ count: _count });
            };
            globalThis.__cavettoInstallHostOverride = function(arg) {
                var parsed = typeof arg === "string" ? JSON.parse(arg) : arg;
                _overrides[parsed.fixtureId || "ov"] = parsed;
                return JSON.stringify({ ok: true });
            };
        "#;
        let manifest = json!({ "artifact_digest": "digest-js-1" });
        let mut target = SpiderMonkeyReplayTarget::new(&manifest, Some(js_bundle)).expect("fresh VM init");

        let e1 = RecordingEntry {
            rec_seq: 1,
            family: InputFamily::TestControl,
            replay_policy: ReplayPolicy::Deterministic,
            origin_actor: "agent".into(),
            intervention_ref: None,
            payload: json!({ "op": "state.dispatch", "storeId": "counter", "action": { "type": "inc", "by": 3 } }),
            timestamp_utc: "2026-12-08T00:00:00Z".into(),
            expected_state_hash: None,
            expected_scene_rev: None,
        };
        let out1 = target.apply_entry(&e1).expect("apply entry 1");
        assert!(out1.state_hash.is_some());
        assert_eq!(out1.state_summary["providers"][0]["values"]["count"], 3);

        // Fresh VM reproducibility check: a second target produces identical state_hash.
        let mut target2 = SpiderMonkeyReplayTarget::new(&manifest, Some(js_bundle)).expect("second fresh VM");
        let out2 = target2.apply_entry(&e1).expect("apply entry 1 on target2");
        assert_eq!(out1.state_hash, out2.state_hash);
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    #[test]
    fn publication_invalidates_old_layout_even_with_reused_revision() {
        let shared = (Mutex::new(SharedHostState::default()), Condvar::new());
        let scene = Scene::default();
        publish(&shared, &scene, 1, |state| {
            state.painted_scene = Some(scene.clone());
            state.painted_generation = 1;
            state.focused_node = Some(7);
            state.frame_seq = 4;
            state.time_dispatch(Instant::now(), 3);
        });
        publish(&shared, &scene, 1, |_| {});
        assert!(shared.0.lock().painted_input_scene(1, true).is_ok());
        publish(&shared, &Scene::default(), 2, |_| {});
        let state = shared.0.lock();
        assert_eq!(state.generation, 2);
        assert_eq!(state.frame_seq, 4);
        assert!(state.focused_node.is_none());
        assert!(state.pending_render_at.is_none());
        assert!(state.painted_input_scene(1, false).is_err());
        assert!(state.painted_input_scene(2, false).is_err());
        assert!(!state.has_frame(3, 2, 0));
    }

    #[test]
    fn unpainted_generation_and_superseded_timings_cannot_pass() {
        let mut state = SharedHostState {
            frame_seq: 7,
            painted_generation: 3,
            painted_scene_rev: 2,
            generation: 3,
            ..Default::default()
        };
        assert!(!state.has_frame(6, 3, 2));
        assert!(state.painted_input_scene(3, false).is_err());
        state.painted_scene = Some(state.scene.clone());
        assert!(state.painted_input_scene(3, true).is_ok());
        assert!(state.painted_input_scene(2, false).is_err());
        assert!(!state.has_frame(7, 3, 2));
        assert!(!state.has_frame(6, 4, 2));
        assert!(!state.has_frame(6, 3, 3));
        assert!(state.has_frame(6, 3, 2));
        state.time_dispatch(Instant::now(), 1);
        state.time_dispatch(Instant::now(), 2);
        assert_eq!(state.superseded_timings, 1);
        state.scene.apply_batch(&[json!(["create", 1, "fragment", "", ""])]).unwrap();
        assert!(state.painted_input_scene(3, true).is_err());
        assert!(state.painted_input_scene(3, false).is_ok());
        assert_eq!(state.take_render_timing(), None);
        assert_eq!(state.superseded_timings, 2);
        state.time_dispatch(Instant::now(), 3);
        assert_eq!(state.take_render_timing().unwrap().2, 3);
        assert_eq!(state.take_render_timing(), None);
        state.last_timing_dispatch = 3;
        state.last_timing_rev = 2;
        assert!(state.has_action_timing(2));
        assert!(!state.has_action_timing(1));
        state.js_dispatch_seq += 1;
        assert!(!state.has_action_timing(2));
    }
}

#[cfg(target_os = "ios")]
pub mod ios_document;
