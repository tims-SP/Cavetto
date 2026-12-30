//! One developer-selected SDK project per bridge. All source, application
//! identity and grants come from the host. No HTTP route selects a directory.
//! This is a development sandbox, separate from installed, signed releases.

#[path = "project/picker.rs"]
mod picker;

use cavetto_core::execution::{Execution, SourceGeneration};
use cavetto_runtime::protocol::ProjectCapabilities;
use cavetto_runtime::{sourcemap::ParsedSourceMap, update::ArtifactManifest, CavettoRuntime};
use parking_lot::Mutex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(super) const BUNDLE: &str = "dist/app.debug.js";
pub(super) const PICKER: &str = "/bridge/project/picker";
// The browser encodes tab, newline, quote and backslash as two bytes.
pub(super) const PICKER_LIMIT: usize = 2 * cavetto_host_feeds::LIMIT + 1024;

struct Grant {
    ticket: String,
    generation: SourceGeneration,
    storage: Option<Execution>,
    issued: Instant,
    artifact: ArtifactManifest,
    source_map: Option<ParsedSourceMap>,
    recording_source: Vec<u8>,
    reload: bool,
    picker: picker::Picker,
    // Diagnostic only. Never used to admit a selection.
    browser_picker_reported: bool,
}

#[derive(Default)]
struct Generations {
    active: Option<Grant>,
    pending: Option<Grant>,
}

impl Generations {
    fn pending(&self, ticket: &str) -> Option<&Grant> {
        self.pending.as_ref().filter(|grant| {
            ticket == grant.ticket && grant.issued.elapsed() < Duration::from_secs(45)
        })
    }

    fn activate(&mut self, ticket: &str, picker_protocol: Option<u64>) -> Result<bool, String> {
        let reload = self.pending(ticket).ok_or("retired SDK ticket")?.reload;
        if let Some(grant) = &mut self.pending {
            grant.browser_picker_reported =
                picker_protocol == Some(1) && grant.generation.declares("file.picker");
        }
        self.active = self.pending.take();
        Ok(reload)
    }

    fn storage(&self, ticket: &str, action: &str) -> Option<&Execution> {
        if !matches!(action, "get" | "set") {
            return None;
        }
        // Staged Workers may read initial data. They cannot publish writes.
        let active = self.active.as_ref().filter(|grant| grant.ticket == ticket);
        active
            .or_else(|| {
                if action == "get" {
                    self.pending(ticket)
                } else {
                    None
                }
            })?
            .storage
            .as_ref()
    }
}

pub(super) struct Project {
    root: PathBuf,
    base: PathBuf,
    pub(super) id: String,
    generations: Mutex<Generations>,
    pub(super) watch: cavetto_dev_host::project::watch::Watch,
}

impl Project {
    pub(super) fn open(root: &Path) -> Result<Self, String> {
        let base = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            })
            .filter(|p| p.is_absolute())
            .ok_or("no user state directory available for Web Preview")?;
        Self::open_at(root, base)
    }

    fn open_at(root: &Path, base: PathBuf) -> Result<Self, String> {
        let root = root
            .canonicalize()
            .map_err(|e| format!("SDK project: {e}"))?;
        let build = cavetto_dev_host::project::load(&root.join(BUNDLE), "debug")
            .map_err(|e| format!("{e:#}"))?;
        Ok(Self {
            root,
            base,
            id: build.info.id,
            generations: Mutex::new(Generations::default()),
            watch: Default::default(),
        })
    }

    fn namespace(&self) -> String {
        let mut digest = Sha256::new();
        digest.update(self.root.as_os_str().as_encoded_bytes());
        digest.update([0]);
        digest.update(self.id.as_bytes());
        format!("{:x}", digest.finalize())
    }

    pub(super) fn data_dir(&self) -> PathBuf {
        self.base
            .join("cavetto-dev/web/projects")
            .join(self.namespace())
    }

    pub(super) fn stage(&self, supplied: Option<&str>, reload: bool) -> Result<Value, String> {
        let build = cavetto_dev_host::project::load(&self.root.join(BUNDLE), "debug")
            .map_err(|e| format!("{e:#}"))?;
        if build.info.id != self.id {
            return Err("application ID changed; restart Preview to switch sandboxes".into());
        }
        if supplied.is_some_and(|source| source != build.source) {
            return Err("source differs from the selected SDK build and source map".into());
        }
        let mut generations = self.generations.lock();
        let previous = generations
            .active
            .as_ref()
            .map(|active| active.generation.subject());
        let declared: Vec<_> = build.info.capabilities.iter().map(String::as_str).collect();
        // A browser VM gets the same Core execution contract as a native
        // developer project. Its storage root is disjoint from CLI data,
        // other projects and installed releases. No production grant is read.
        let (generation, execution) = SourceGeneration::prepare(
            &self.id,
            &self.namespace(),
            build.info.version,
            previous,
            self.data_dir()
                .join("sandboxes")
                .join(&self.id)
                .join("storage"),
            &declared,
        )?;
        let grant = Grant {
            ticket: uuid::Uuid::new_v4().to_string(),
            generation,
            storage: declared.contains(&"storage.app").then_some(execution),
            issued: Instant::now(),
            artifact: serde_json::from_str(&build.manifest).map_err(|e| e.to_string())?,
            source_map: build.source_map,
            recording_source: build.source.as_bytes().to_vec(),
            reload,
            picker: picker::Picker::default(),
            browser_picker_reported: false,
        };
        let mut reply =
            json!({"projectTicket":grant.ticket, "manifest":build.manifest, "source":build.source});
        if grant.generation.declares("file.picker") {
            reply["projectPicker"] = json!({"protocol":1, "appId":self.id});
        }
        generations.pending = Some(grant);
        Ok(reply)
    }

    pub(super) fn cancel(&self, ticket: &str) {
        let mut generations = self.generations.lock();
        if generations
            .pending
            .as_ref()
            .is_some_and(|grant| grant.ticket == ticket)
        {
            generations.pending = None;
        }
    }

    pub(super) fn take_source_map(&self) -> Option<ParsedSourceMap> {
        self.generations.lock().active.as_mut()?.source_map.take()
    }

    /// Sample both reports from one activation, including manifest-only reloads.
    pub(super) fn telemetry(&self) -> (Option<Value>, Option<Value>) {
        let generations = self.generations.lock();
        let active = generations.active.as_ref();
        let watch = self
            .watch
            .snapshot(active.map(|grant| grant.artifact.code_revision.as_str()));
        let picker = active
            .filter(|grant| grant.browser_picker_reported)
            .map(|grant| {
                json!({
                    "app_id": grant.artifact.artifact_id,
                    "code_revision": grant.artifact.code_revision,
                    "protocol": 1,
                    "activation": "user_gesture",
                })
            });
        (watch, picker)
    }

    pub(super) fn active_project_capabilities(&self) -> Option<ProjectCapabilities> {
        let generations = self.generations.lock();
        let active = generations.active.as_ref()?;
        Some(ProjectCapabilities {
            app_id: active.artifact.artifact_id.clone(),
            code_revision: active.artifact.code_revision.clone(),
            declared: active.generation.declarations().to_vec(),
        })
    }

    pub(super) fn active_artifact(&self) -> Option<ArtifactManifest> {
        Some(self.generations.lock().active.as_ref()?.artifact.clone())
    }

    pub(super) fn active_recording_bundle(&self) -> Option<(ArtifactManifest, Vec<u8>)> {
        let generations = self.generations.lock();
        let active = generations.active.as_ref()?;
        Some((active.artifact.clone(), active.recording_source.clone()))
    }

    pub(super) fn request(
        &self,
        runtime: &CavettoRuntime,
        state: &Mutex<super::SharedWebState>,
        route: &str,
        body: &[u8],
    ) -> Result<Value, String> {
        if route == PICKER {
            return Ok(self.pick(body));
        }
        let request: Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
        let ticket = request["ticket"].as_str().ok_or("missing SDK ticket")?;
        let mut generations = self.generations.lock();
        if route == "/bridge/project/activate" {
            // The first activation may have committed before its response
            // was received. Retrying it never rebinds an already active map.
            if generations
                .active
                .as_ref()
                .is_some_and(|grant| grant.ticket == ticket)
            {
                return Ok(json!({"ok":true}));
            }
            let reload = generations.activate(ticket, request["pickerProtocol"].as_u64())?;
            let active = generations
                .active
                .as_mut()
                .ok_or("missing active SDK project")?;
            state
                .lock()
                .activate_project(active.artifact.code_revision.clone(), reload);
            // A fresh browser attaches after bind. On a hot reload, Runtime
            // instead takes the map atomically when advancing the generation.
            if !reload {
                runtime
                    .update_manager
                    .bind_host_artifact(active.artifact.clone());
                runtime
                    .sources
                    .replace_for_generation(active.source_map.take());
            }
            return Ok(json!({"ok":true}));
        }
        if route != "/bridge/project/storage" {
            return Err("unknown SDK operation".into());
        }
        let action = request["action"]
            .as_str()
            .ok_or("missing storage operation")?;
        let Some(storage) = generations.storage(ticket, action) else {
            return Ok(
                json!({"status":"denied","error":"inactive, undeclared or retired storage access"}),
            );
        };
        let input = &request["args"];
        if input.to_string().len() > 65536 {
            return Err("storage request exceeds 64 KiB".into());
        }
        let key = input["key"]
            .as_str()
            .filter(|key| !key.is_empty() && key.len() <= 256)
            .ok_or("invalid storage key")?;
        let args = if action == "set" {
            json!({"key":key,"value":input.get("value").ok_or("missing storage value")?})
        } else {
            json!({"key":key})
        };
        // Keep activation serialized with the real gateway invocation.
        let result = storage
            .invoke("storage.app", action, &args)
            .map_err(|_| "Web Preview application storage failed")?;
        if result.to_string().len() > 65536 {
            return Err("stored value exceeds the SDK transport limit".into());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    pub(super) fn build(root: &Path, id: &str, permissions: &[&str]) {
        let source = "const boot = 1;";
        let digest = cavetto_install::sha256(source.as_bytes());
        let map = r#"{"version":3,"sources":["src/main.tsx"],"names":[],"mappings":"AAAA"}"#;
        let manifest = json!({
            "artifact_id":id, "artifact_digest":digest, "code_revision":format!("rev-{}", &digest[..12]),
            "framework":"solid", "artifact_format":"source_js", "build_profile":"debug",
            "name":"Notes", "version":1, "capabilities":permissions,
            "sourcemap_file":"app.debug.js.map", "sourcemap_digest":cavetto_install::sha256(map.as_bytes()),
            "modules":[],
        });
        let config = json!({"id":id,"name":"Notes","version":1,"permissions":permissions});
        fs::create_dir_all(root.join("dist")).unwrap();
        fs::write(root.join("cavetto.json"), config.to_string()).unwrap();
        fs::write(root.join(BUNDLE), source).unwrap();
        fs::write(
            root.join("dist/app.debug.js.manifest.json"),
            manifest.to_string(),
        )
        .unwrap();
        fs::write(root.join("dist/app.debug.js.map"), map).unwrap();
    }

    #[test]
    fn recording_source_is_the_activated_verified_memory_snapshot() {
        let dir = std::env::temp_dir().join(format!("web-record-source-{}", uuid::Uuid::new_v4()));
        build(&dir, "org.example.recording", &[]);
        let project = Project::open_at(&dir, dir.join("state")).unwrap();
        let staged = project.stage(None, false).unwrap();
        assert!(project.active_recording_bundle().is_none(), "pending build is not active");
        project.generations.lock().activate(staged["projectTicket"].as_str().unwrap(), None).unwrap();
        fs::write(dir.join(BUNDLE), "unverified replacement").unwrap();
        let (artifact, source) = project.active_recording_bundle().unwrap();
        assert_eq!(source, b"const boot = 1;");
        assert_eq!(artifact.artifact_digest, cavetto_install::sha256(&source));
        assert!(project.stage(None, true).is_err());
        assert_eq!(project.active_recording_bundle().unwrap().1, source);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sdk_project_scopes_grants_and_activates_only_verified_builds() {
        let dir = std::env::temp_dir().join(format!("web-sdk-{}", uuid::Uuid::new_v4()));
        build(&dir, "org.example.notes", &["storage.app"]);
        let project = Project::open_at(&dir, dir.join("state")).unwrap();
        let first = project.stage(None, false).unwrap();
        assert!(project.active_project_capabilities().is_none());
        let ticket = first["projectTicket"].as_str().unwrap();
        let prior;
        {
            let mut generations = project.generations.lock();
            assert!(generations.storage(ticket, "get").is_some());
            assert!(generations.storage(ticket, "set").is_none());
            assert!(generations.storage(ticket, "delete").is_none());
            assert!(generations.activate("wrong", None).is_err());
            assert!(!generations.activate(ticket, None).unwrap());
            let endpoint = generations.storage(ticket, "set").unwrap();
            prior = endpoint.subject().clone();
            endpoint
                .invoke("storage.app", "set", &json!({"key":"note","value":"测试"}))
                .unwrap();
            assert!(generations.activate(ticket, None).is_err());
        }
        let map = project.take_source_map().unwrap();
        assert_eq!(
            project.active_artifact().unwrap().code_revision,
            map.code_revision
        );
        assert_eq!(map.sources, ["src/main.tsx"]);
        assert!(project.take_source_map().is_none());
        let failed = project.stage(None, true).unwrap();
        let failed_ticket = failed["projectTicket"].as_str().unwrap();
        project.cancel(failed_ticket);
        assert!(project
            .generations
            .lock()
            .activate(failed_ticket, None)
            .is_err());
        assert!(prior.is_live());
        assert!(project.stage(Some("different"), true).is_err());
        fs::write(dir.join("dist/app.debug.js.map"), "broken").unwrap();
        assert!(project.stage(None, true).is_err());
        assert!(project.generations.lock().storage(ticket, "set").is_some());
        build(&dir, "org.example.notes", &[]);
        let next = project.stage(Some("const boot = 1;"), true).unwrap();
        let active = project.active_project_capabilities().unwrap();
        assert_eq!(active.app_id, "org.example.notes");
        assert_eq!(active.code_revision, map.code_revision);
        assert_eq!(active.declared, ["storage.app"]);
        let next_ticket = next["projectTicket"].as_str().unwrap();
        {
            let mut generations = project.generations.lock();
            assert!(generations.storage(next_ticket, "get").is_none());
            assert!(generations.storage(ticket, "get").is_some());
            assert!(generations.activate(next_ticket, None).unwrap());
            assert!(generations.storage(next_ticket, "set").is_none());
            assert!(generations.storage(ticket, "get").is_none());
        }
        assert!(!prior.is_live());
        let changed = project.active_project_capabilities().unwrap();
        assert_eq!(changed.code_revision, active.code_revision);
        assert!(changed.declared.is_empty());
        build(&dir, "org.example.notes", &["storage.app"]);
        let restored = project.stage(None, true).unwrap();
        let restored = restored["projectTicket"].as_str().unwrap();
        let read = project
            .generations
            .lock()
            .storage(restored, "get")
            .unwrap()
            .invoke("storage.app", "get", &json!({"key":"note"}))
            .unwrap();
        assert_eq!(read["value"], "测试");
        build(&dir, "org.example.other", &[]);
        assert!(project.stage(None, true).is_err());
        let other = Project::open_at(&dir, dir.join("state")).unwrap();
        assert_ne!(project.namespace(), other.namespace());
        build(&dir.join("copy"), "org.example.notes", &["storage.app"]);
        let copy = Project::open_at(&dir.join("copy"), dir.join("state")).unwrap();
        assert_ne!(project.namespace(), copy.namespace());
        fs::remove_dir_all(dir).unwrap();
    }
}
