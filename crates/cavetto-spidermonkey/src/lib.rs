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
mod node_codec;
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
mod picker;
mod spidermonkey;
#[cfg(all(target_os = "wasi", not(feature = "devtools")))]
mod web_storage;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
pub use node_host::{NodeConfig, NodeEntry, NodeObserver};
#[cfg(all(target_os = "wasi", not(feature = "devtools")))]
pub use web_storage::{WebPickerGrant, WebStorageGrant};

use cavetto_scene_mutation::{contract::HostEvent, Scene};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[cfg(not(target_os = "wasi"))]
mod stencil;
#[cfg(not(target_os = "wasi"))]
pub use stencil::{StencilCacheFailure, StencilCacheStats};
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
mod debug;
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
pub use debug::DebugControl;
#[cfg(all(not(target_os = "wasi"), feature = "devtools"))]
pub use native::InspectorUpdates;
#[cfg(not(target_os = "wasi"))]
mod native;
#[cfg(not(target_os = "wasi"))]
pub use native::{InputDispatchReceipt, MessagePort, PickerRequest, Runtime, Target};
#[cfg(not(target_os = "wasi"))]
mod lifecycle;
#[cfg(not(target_os = "wasi"))]
pub use lifecycle::{ExecutionPhase, LifecycleError, LifecycleSnapshot, LifecycleUpdate};

pub const fn devtools_supported() -> bool {
    cfg!(feature = "devtools")
}

/// Project the same bounded SDK payload for both native and WASI callers.
/// The host separately verifies the declaration, activation and app identity.
fn project_storage_request(
    action: &str,
    payload: Option<&str>,
) -> Result<serde_json::Value, String> {
    let input = payload
        .filter(|text| text.len() <= 65536)
        .ok_or("invalid storage request")?;
    let value: serde_json::Value =
        serde_json::from_str(input).map_err(|_| "invalid storage JSON")?;
    let key = value["key"]
        .as_str()
        .filter(|key| !key.is_empty() && key.len() <= 256)
        .ok_or("invalid key")?;
    match action {
        "get" => Ok(serde_json::json!({"key":key})),
        "set" => {
            Ok(serde_json::json!({"key":key,"value":value.get("value").ok_or("missing value")?}))
        }
        _ => Err("capability denied".into()),
    }
}

#[cfg(all(test, not(target_os = "wasi")))]
#[test]
fn storage_request_projects_only_the_bounded_key_and_value() {
    use serde_json::json;
    let data = json!({"key":"笔记", "value":null, "picked_path":"ignored"}).to_string();
    assert_eq!(
        project_storage_request("get", Some(&data)).unwrap(),
        json!({"key":"笔记"})
    );
    assert_eq!(
        project_storage_request("set", Some(&data)).unwrap(),
        json!({"key":"笔记","value":null})
    );
    assert!(project_storage_request("clear", Some(&data)).is_err());
    assert!(project_storage_request("set", Some(r#"{"key":"x"}"#)).is_err());
    let long_key = json!({"key":"记".repeat(86)}).to_string();
    assert!(project_storage_request("get", Some(&long_key)).is_err());
    let oversized = json!({"key":"x","value":"x".repeat(65536)}).to_string();
    assert!(project_storage_request("set", Some(&oversized)).is_err());
}

/// The host must obtain the manifest from a trusted source. A matching digest
/// verifies the bytes, it cannot authenticate a self-supplied publisher.
#[derive(Clone)]
pub struct Bundle {
    #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
    storage: Option<web_storage::Storage>,
    #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
    picker_generation: Option<u64>,
    node_compat: bool,
    artifact_id: String,
    #[cfg(not(target_os = "wasi"))]
    installation: String,
    #[cfg(not(target_os = "wasi"))]
    version: u64,
    source: String,
}

impl Bundle {
    /// Only a verified static host can opt in. Neither a manifest nor a
    /// declaration alone enables storage or a one-use picker activation.
    #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
    pub fn from_web_boot(
        manifest: &str,
        source: String,
        storage: Option<WebStorageGrant>,
        picker: Option<WebPickerGrant>,
    ) -> Result<Self, String> {
        let mut bundle = Self::from_trusted_manifest(manifest, source)?;
        if bundle.requires_node() && (storage.is_some() || picker.is_some()) {
            return Err("web capability denied".into());
        }
        if let Some(grant) = storage {
            bundle.storage = Some(grant.bind(manifest)?);
        }
        if let Some(grant) = picker {
            bundle.picker_generation = Some(grant.bind(manifest, bundle.storage.as_ref())?);
        }
        Ok(bundle)
    }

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
            build_profile: Option<String>,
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
        if m.node_compat {
            // Worker-only manifests have no build profile. Application
            // manifests must agree with the identity pinned by the host.
            if let Some(profile) = m.build_profile.as_deref() {
                let (name, suffix) = m
                    .artifact_id
                    .split_once(':')
                    .ok_or("Invalid Node identity")?;
                if name.is_empty()
                    || suffix != profile
                    || !matches!(profile, "debug" | "dev" | "release")
                {
                    return Err("Node artifact does not match its build profile".into());
                }
            }
        }
        if format!("{:x}", Sha256::digest(source.as_bytes())) != m.artifact_digest {
            return Err("source digest mismatch".into());
        }
        Ok(Self {
            #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
            storage: None,
            #[cfg(all(target_os = "wasi", not(feature = "devtools")))]
            picker_generation: None,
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
        if !scene.accepts_host_event(ev) {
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
    /// Delivered only by the browser application's trusted input coordinator.
    PickerEvents {
        picker_events: Vec<HostEvent>,
        #[cfg(not(feature = "devtools"))]
        picker_generation: u64,
    },
    Message {
        message: serde_json::Value,
    },
    /// Ask a dedicated Node Worker to check its own monotonic deadlines.
    #[cfg(feature = "node-compat-web")]
    TimerWake {
        timer_wake: bool,
    },
    #[cfg(feature = "devtools")]
    DevCall {
        dev_call: WebDevCall,
        argument: serde_json::Value,
    },
    #[cfg(feature = "devtools")]
    DevEval {
        eval_source: String,
        url: String,
    },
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
        Option<u32>,
    ) -> Result<Option<WebInput>, String>,
) -> Result<(), String> {
    let engine =
        mozjs::rust::JSEngine::init().map_err(|e| format!("SpiderMonkey init failed: {e:?}"))?;
    let version = spidermonkey::version();
    #[cfg(feature = "node-compat-web")]
    let node_enabled = bundle.requires_node();
    #[cfg(feature = "node-compat-web")]
    let state = if node_enabled {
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
    #[cfg(not(feature = "devtools"))]
    let state = state.with_web_access(bundle.storage, bundle.picker_generation);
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
            #[cfg(feature = "node-compat-web")]
            let delay = state.web_timer_delay.get();
            #[cfg(not(feature = "node-compat-web"))]
            let delay = None;
            let Some(input) =
                next(&version, &scene, &state.batches.take(), &inspector, reply, delay)?
            else {
                return Ok(None);
            };
            dev_turn = false;
            let input = match input {
                WebInput::Events(events) => {
                    spidermonkey::Input::Events(encode_events(&scene, &events)?)
                }
                #[cfg(not(feature = "devtools"))]
                WebInput::PickerEvents {
                    picker_generation, ..
                } if state.picker_generation != Some(picker_generation) => {
                    return Err("retired picker generation".into());
                }
                WebInput::PickerEvents { picker_events, .. } => {
                    let payload = encode_events(&scene, &picker_events)?;
                    if picker::direct_button(&scene, &picker_events) {
                        spidermonkey::Input::PickerEvents(payload)
                    } else {
                        spidermonkey::Input::Events(payload)
                    }
                }
                #[cfg(feature = "node-compat-web")]
                WebInput::TimerWake { timer_wake } => {
                    if !timer_wake || !node_enabled {
                        return Err("unexpected Web timer wake".into());
                    }
                    spidermonkey::Input::WebTimerWake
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
    run_worker_inner(bundle, |version, scene, batches, _inspector, reply, _delay| {
        next(version, scene, batches, reply?)
    })
}

/// Run one development/preview application in a dedicated WASI Worker,
/// forwarding `__cavettoInspectorPublish` turn deltas alongside scene batches.
#[cfg(all(target_os = "wasi", feature = "devtools"))]
pub fn run_dev_worker(
    bundle: Bundle,
    mut next: impl FnMut(
        &str,
        &Scene,
        &[Vec<serde_json::Value>],
        &[(String, serde_json::Value)],
        Result<&str, &str>,
    ) -> Result<Option<WebInput>, String>,
) -> Result<(), String> {
    run_worker_inner(bundle, |version, scene, batches, inspector, reply, _delay| {
        next(version, scene, batches, inspector, reply)
    })
}

/// Run a dedicated WASI Worker and report the next optional Node timer delay
/// in milliseconds. The owner replaces its previous wake after every turn.
/// Inspector updates and development error replies require `devtools`.
#[cfg(target_os = "wasi")]
pub fn run_worker_with_deadlines(
    bundle: Bundle,
    next: impl FnMut(
        &str,
        &Scene,
        &[Vec<serde_json::Value>],
        &[(String, serde_json::Value)],
        Result<&str, &str>,
        Option<u32>,
    ) -> Result<Option<WebInput>, String>,
) -> Result<(), String> {
    run_worker_inner(bundle, next)
}
