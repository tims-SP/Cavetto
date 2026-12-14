//! Headless Cavetto execution for trusted, bundled applications.
//! A process owns one Core. Each live generation owns a SpiderMonkey worker.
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
mod node_io;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_server;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
mod node_tasks;
mod spidermonkey;
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
pub use node_host::{NodeConfig, NodeObserver};

use cavetto_scene_mutation::{contract::HostEvent, Scene};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[cfg(not(target_os = "wasi"))]
mod native;
#[cfg(not(target_os = "wasi"))]
pub use native::{Core, HostAccess, Target};

/// The host must obtain the manifest from a trusted source. A matching digest
/// verifies the bytes, it cannot authenticate a self-supplied publisher.
pub struct Bundle {
    artifact_id: String,
    source: String,
}

impl Bundle {
    pub fn artifact_id(&self) -> &str {
        &self.artifact_id
    }

    pub fn from_trusted_manifest(manifest: &str, source: String) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Manifest {
            artifact_id: String,
            artifact_digest: String,
        }
        let m: Manifest = serde_json::from_str(manifest).map_err(|e| e.to_string())?;
        if m.artifact_id.trim().is_empty() || m.artifact_id.contains('\0') {
            return Err("invalid artifact id".into());
        }
        if format!("{:x}", Sha256::digest(source.as_bytes())) != m.artifact_digest {
            return Err("source digest mismatch".into());
        }
        Ok(Self {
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

/// The browser coordinator may deliver data to the provider's one fixed
/// entry point. It cannot select a function name or inject executable code.
#[cfg(target_os = "wasi")]
#[derive(Deserialize)]
#[serde(untagged)]
pub enum WebInput {
    Events(Vec<HostEvent>),
    Message { message: serde_json::Value },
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
    let engine =
        mozjs::rust::JSEngine::init().map_err(|e| format!("SpiderMonkey init failed: {e:?}"))?;
    let version = spidermonkey::version();
    #[cfg(feature = "node-compat-web")]
    let state = spidermonkey::State::new_web();
    #[cfg(not(feature = "node-compat-web"))]
    let state = Default::default();
    spidermonkey::run(engine.handle(), &state, bundle, |completed| {
        let reply = completed.value?;
        let scene = completed.scene;
        let Some(input) = next(&version, &scene, &state.batches.take(), &reply)? else {
            return Ok(None);
        };
        let input = match input {
            WebInput::Events(events) => {
                spidermonkey::Input::Events(encode_events(&scene, &events)?)
            }
            WebInput::Message { message } => spidermonkey::Input::Call {
                name: c"__cavettoReceive",
                argument: message.to_string(),
            },
        };
        Ok(Some((scene, input)))
    })
}
