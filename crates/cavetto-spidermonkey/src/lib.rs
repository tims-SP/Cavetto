//! Spec: docs/specs/runtime-and-core.md, docs/specs/dev-runtime-control-plane.md, docs/specs/node-compat.md (CON-SPIDERMONKEY-RUNTIME, CON-WASI-WORKER, CON-STENCIL-CACHE, CTR-SPIDERMONKEY-RUNTIME, CTR-REMOTE-DEBUG)
//! Headless Cavetto execution for trusted, bundled applications.
//! A process owns one Runtime. Each live generation owns a SpiderMonkey worker.
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
mod node_asymmetric;
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
mod node_binary;
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
mod node_cipher;
#[cfg(any(
    all(feature = "node-compat", not(target_os = "wasi")),
    all(feature = "node-compat-web", target_os = "wasi")
))]
mod node_crypto;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_files;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_host;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_histogram;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_quantiles;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_io;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_hpack;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_server;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_tasks;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_threads;
mod spidermonkey;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
pub use node_host::{NodeConfig, NodeEntry, NodeObserver};

use cavetto_scene_mutation::{contract::HostEvent, Scene};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[cfg(not(target_os = "wasi"))]
mod stencil;
#[cfg(not(target_os = "wasi"))]
pub use stencil::StencilCacheStats;
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
mod debug;
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
pub use debug::DebugControl;
#[cfg(not(target_os = "wasi"))]
mod native;
#[cfg(not(target_os = "wasi"))]
pub use native::{Runtime, Target};

pub const fn devtools_supported() -> bool {
    cfg!(feature = "devtools")
}

/// The host must obtain the manifest from a trusted source. A matching digest
/// verifies the bytes, it cannot authenticate a self-supplied publisher.
#[derive(Clone)]
pub struct Bundle {
    node_compat: bool,
    artifact_id: String,
    #[cfg(not(target_os = "wasi"))]
    installation: String,
    #[cfg(not(target_os = "wasi"))]
    version: u64,
    source: String,
}

impl Bundle {
    /// A request for the host's Node profile. It never conveys grants or executable bootstrap code.
    pub fn requires_node(&self) -> bool {
        self.node_compat
    }

    pub fn artifact_id(&self) -> &str {
        &self.artifact_id
    }

    pub fn from_trusted_manifest(manifest: &str, source: String) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Manifest {
            #[serde(default)]
            node_compat: bool,
            artifact_id: String,
            artifact_digest: String,
            #[cfg(not(target_os = "wasi"))]
            installation: Option<String>,
            #[cfg(not(target_os = "wasi"))]
            version: Option<u64>,
        }
        let m: Manifest = serde_json::from_str(manifest).map_err(|e| e.to_string())?;
        if m.artifact_id.trim().is_empty() || m.artifact_id.contains('\0') {
            return Err("invalid artifact id".into());
        }
        if format!("{:x}", Sha256::digest(source.as_bytes())) != m.artifact_digest {
            return Err("source digest mismatch".into());
        }
        Ok(Self {
            #[cfg(not(target_os = "wasi"))]
            installation: m
                .installation
                .unwrap_or_else(|| format!("bundled:{}", m.artifact_id)),
            #[cfg(not(target_os = "wasi"))]
            version: m.version.unwrap_or(0),
            node_compat: m.node_compat,
            artifact_id: m.artifact_id,
            source,
        })
    }
}

fn encode_events(scene: &Scene, events: &[HostEvent]) -> Result<String, String> {
    for ev in events {
        if ev.scene_revision != scene.revision()
            || !scene.has_listener(ev.target_node_id, &ev.event_type)
        {
            return Err(format!(
                "stale scene or missing listener for {} on node {} (input {}, committed {})",
                ev.event_type,
                ev.target_node_id,
                ev.scene_revision,
                scene.revision()
            ));
        }
    }
    serde_json::to_string(events).map_err(|e| e.to_string())
}

/// Only allowlisted dev-runtime hooks may be invoked when compiled with `devtools`.
#[cfg(all(target_os = "wasi", feature = "devtools"))]
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebDevCall {
    ReadProviders,
    EditProvider,
    DispatchStoreAction,
    InstallHostOverride,
    RemoveHostOverride,
}

#[cfg(all(target_os = "wasi", feature = "devtools"))]
impl WebDevCall {
    const fn c_name(&self) -> &'static std::ffi::CStr {
        match self {
            Self::ReadProviders => c"__cavettoReadProviders",
            Self::EditProvider => c"__cavettoEditProvider",
            Self::DispatchStoreAction => c"__cavettoDispatchStoreAction",
            Self::InstallHostOverride => c"__cavettoInstallHostOverride",
            Self::RemoveHostOverride => c"__cavettoRemoveHostOverride",
        }
    }
}

/// The browser coordinator may deliver data to the provider's one fixed
/// entry point. It cannot select a function name or inject executable code
/// unless built explicitly with the `devtools` feature.
#[cfg(target_os = "wasi")]
#[derive(Deserialize)]
#[serde(untagged)]
pub enum WebInput {
    Events(Vec<HostEvent>),
    Message { message: serde_json::Value },
    #[cfg(feature = "devtools")]
    DevCall {
        dev_call: WebDevCall,
        argument: serde_json::Value,
    },
    #[cfg(feature = "devtools")]
    DevEval { eval_source: String, url: String },
}

#[cfg(target_os = "wasi")]
fn run_worker_inner(
    bundle: Bundle,
    mut next: impl FnMut(
        &str,
        &Scene,
        &[Vec<serde_json::Value>],
        &[(String, serde_json::Value)],
        Result<&str, &str>,
    ) -> Result<Option<WebInput>, String>,
) -> Result<(), String> {
    let engine =
        mozjs::rust::JSEngine::init().map_err(|e| format!("SpiderMonkey init failed: {e:?}"))?;
    let version = spidermonkey::version();
    #[cfg(feature = "node-compat-web")]
    let state = if bundle.requires_node() {
        spidermonkey::State::new_web()
    } else {
        spidermonkey::State::default()
    };
    #[cfg(not(feature = "node-compat-web"))]
    if bundle.requires_node() {
        return Err("Node application requires the node-compat-web host feature".into());
    }
    #[cfg(not(feature = "node-compat-web"))]
    let state = spidermonkey::State::default();
    #[cfg_attr(not(feature = "devtools"), allow(unused_mut))]
    let mut dev_turn = false;
    spidermonkey::run(
        engine.handle(),
        &state,
        bundle.artifact_id,
        bundle.source,
        || Ok(()),
        |completed| {
            let reply = match &completed.value {
                Ok(text) => Ok(text.as_str()),
                Err(err) if dev_turn => Err(err.as_str()),
                Err(err) => return Err(err.clone()),
            };
            let scene = completed.scene;
            #[cfg(feature = "devtools")]
            let inspector = state.inspector_updates.take();
            #[cfg(not(feature = "devtools"))]
            let inspector: Vec<(String, serde_json::Value)> = Vec::new();
            let Some(input) =
                next(&version, &scene, &state.batches.take(), &inspector, reply)?
            else {
                return Ok(None);
            };
            dev_turn = false;
            let input = match input {
                WebInput::Events(events) => {
                    spidermonkey::Input::Events(encode_events(&scene, &events)?)
                }
                WebInput::Message { message } => spidermonkey::Input::Call {
                    name: c"__cavettoReceive",
                    argument: message.to_string(),
                },
                #[cfg(feature = "devtools")]
                WebInput::DevCall { dev_call, argument } => {
                    dev_turn = true;
                    spidermonkey::Input::Call {
                        name: dev_call.c_name(),
                        argument: argument.to_string(),
                    }
                }
                #[cfg(feature = "devtools")]
                WebInput::DevEval { eval_source, url } => {
                    dev_turn = true;
                    spidermonkey::Input::Evaluate {
                        source: eval_source,
                        url: std::ffi::CString::new(url).map_err(|e| e.to_string())?,
                    }
                }
            };
            Ok(Some((scene, input)))
        },
    )
}

/// Run one trusted application in a dedicated WASI Worker. The caller supplies
/// the next semantic input batch, or returns None to shut the instance down.
/// Worker termination is the browser's cancellation boundary.
#[cfg(target_os = "wasi")]
pub fn run_worker(
    bundle: Bundle,
    mut next: impl FnMut(
        &str,
        &Scene,
        &[Vec<serde_json::Value>],
        &str,
    ) -> Result<Option<WebInput>, String>,
) -> Result<(), String> {
    run_worker_inner(bundle, |version, scene, batches, _inspector, reply| {
        next(version, scene, batches, reply?)
    })
}

/// Run one development/preview application in a dedicated WASI Worker,
/// forwarding `__cavettoInspectorPublish` turn deltas alongside scene batches.
#[cfg(all(target_os = "wasi", feature = "devtools"))]
pub fn run_dev_worker(
    bundle: Bundle,
    next: impl FnMut(
        &str,
        &Scene,
        &[Vec<serde_json::Value>],
        &[(String, serde_json::Value)],
        Result<&str, &str>,
    ) -> Result<Option<WebInput>, String>,
) -> Result<(), String> {
    run_worker_inner(bundle, next)
}
