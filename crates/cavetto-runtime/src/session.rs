use chrono::{DateTime, Duration, Utc};
use cavetto_evidence_store::{
    make_event, EvidenceStoreBackend, ExecutionContext, OriginActor, OriginChannel,
    PersistenceClass, ProducerKind,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

pub use cavetto_control::{default_ready_dir, is_pid_alive, LeaseRole, RuntimeReadyDescriptor};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionState {
    pub project_id: String,
    pub target_environment_id: String,
    pub runtime_process_instance_id: String,
    pub session_id: String,
    pub generation_num: u64,
    pub generation_id: String,
    pub lease_epoch: u64,
    pub controller_principal: Option<String>,
    pub owner_principal: Option<String>,
    pub lease_expires_at: Option<DateTime<Utc>>,
    pub app_id: String,
    pub framework: String,
    pub build_profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
}

impl SessionState {
    pub fn new(
        project_id: impl Into<String>,
        target_environment_id: impl Into<String>,
        app_id: impl Into<String>,
        framework: impl Into<String>,
        build_profile: impl Into<String>,
    ) -> Self {
        let proc_id = format!("proc-{}", Uuid::new_v4());
        Self {
            project_id: project_id.into(),
            target_environment_id: target_environment_id.into(),
            runtime_process_instance_id: proc_id,
            session_id: format!("sess-{}", Uuid::new_v4()),
            generation_num: 1,
            generation_id: "gen-1".to_string(),
            lease_epoch: 0,
            controller_principal: None,
            owner_principal: None,
            lease_expires_at: None,
            app_id: app_id.into(),
            framework: framework.into(),
            build_profile: build_profile.into(),
            preview_url: None,
        }
    }

    pub fn with_preview_url(mut self, preview_url: impl Into<String>) -> Self {
        self.preview_url = Some(preview_url.into());
        self
    }

    pub fn execution_context(&self, operation_id: Option<String>) -> ExecutionContext {
        ExecutionContext {
            runtime_process_instance_id: self.runtime_process_instance_id.clone(),
            session_id: self.session_id.clone(),
            generation_id: self.generation_id.clone(),
            operation_id,
            scenario_run_id: None,
            trace_id: format!("tr-{}", Uuid::new_v4()),
            current_span_id: None,
        }
    }

    pub fn is_lease_expired(&self) -> bool {
        self.lease_expires_at
            .is_some_and(|exp| Utc::now() > exp)
    }

    pub fn acquire_lease(
        &mut self,
        principal_id: &str,
        role: LeaseRole,
        ttl_secs: i64,
        evidence: Option<&Arc<dyn EvidenceStoreBackend>>,
    ) -> Result<u64, String> {
        if role == LeaseRole::Observer {
            return Ok(self.lease_epoch);
        }
        if role == LeaseRole::Owner {
            if let Some(ref existing) = self.owner_principal {
                if existing != principal_id && !self.is_lease_expired() {
                    return Err(format!("owner already held by '{existing}'"));
                }
            }
            self.owner_principal = Some(principal_id.to_string());
        }
        if role >= LeaseRole::Controller {
            if let Some(ref existing) = self.controller_principal {
                if existing != principal_id && !self.is_lease_expired() && role != LeaseRole::Owner {
                    return Err(format!(
                        "controller lease held exclusively by '{existing}' (explicit transfer or owner revoke required)"
                    ));
                }
            }
            self.lease_epoch += 1;
            self.controller_principal = Some(principal_id.to_string());
            let exp = Utc::now() + Duration::seconds(ttl_secs.max(5));
            self.lease_expires_at = Some(exp);

            if let Some(ev) = evidence {
                let ctx = self.execution_context(None);
                let role_str = match role {
                    LeaseRole::Observer => "observer",
                    LeaseRole::Controller => "controller",
                    LeaseRole::Owner => "owner",
                };
                let rec = make_event(
                    "runtime.lease.acquired",
                    json!({
                        "lease_epoch": self.lease_epoch,
                        "holder_instance_id": principal_id,
                        "expires_at_utc": exp.to_rfc3339(),
                        "role": role_str,
                        "principal_id": principal_id
                    }),
                    "runtime.session",
                    ProducerKind::Runtime,
                    OriginActor::Agent,
                    OriginChannel::Cli,
                    &ctx,
                    PersistenceClass::Critical,
                    self.lease_epoch,
                );
                ev.submit(rec)?;
            }
        }
        Ok(self.lease_epoch)
    }

    pub fn require_role(
        &self,
        principal_id: &str,
        required: LeaseRole,
        provided_epoch: Option<u64>,
    ) -> Result<(), String> {
        match required {
            LeaseRole::Observer => Ok(()),
            LeaseRole::Controller => {
                if self.is_lease_expired() {
                    return Err("controller lease expired".into());
                }
                if self.controller_principal.as_deref() != Some(principal_id)
                    && self.owner_principal.as_deref() != Some(principal_id)
                {
                    return Err(format!(
                        "permission denied: '{principal_id}' lacks active controller lease (held by {:?})",
                        self.controller_principal
                    ));
                }
                if let Some(ep) = provided_epoch {
                    if ep != self.lease_epoch {
                        return Err(format!(
                            "fenced controller lease epoch {ep} != current {}",
                            self.lease_epoch
                        ));
                    }
                }
                Ok(())
            }
            LeaseRole::Owner => {
                if self.owner_principal.as_deref() != Some(principal_id) {
                    return Err(format!("permission denied: '{principal_id}' is not session owner"));
                }
                Ok(())
            }
        }
    }

    /// Hot reload: increments App Generation, keeps logical Session & active Controller lease,
    /// returns `(old_generation_id, new_generation_id)`.
    pub fn advance_generation(&mut self) -> (String, String) {
        let old = self.generation_id.clone();
        self.generation_num += 1;
        self.generation_id = format!("gen-{}", self.generation_num);
        (old, self.generation_id.clone())
    }

    /// Snapshot the identity of the running target for CLI, MCP and Preview.
    pub fn ready_descriptor(
        &self,
        engine: &str,
        rpc_endpoint: impl Into<String>,
        tls: bool,
    ) -> RuntimeReadyDescriptor {
        RuntimeReadyDescriptor {
            schema: "cavetto-runtime-ready/v1".to_string(),
            rpc_endpoint: rpc_endpoint.into(),
            preview_url: self.preview_url.clone(),
            runtime_process_instance_id: self.runtime_process_instance_id.clone(),
            session_id: self.session_id.clone(),
            target_environment_id: self.target_environment_id.clone(),
            app_id: self.app_id.clone(),
            generation_id: self.generation_id.clone(),
            engine: engine.to_string(),
            framework: self.framework.clone(),
            build_profile: self.build_profile.clone(),
            tls,
            pid: std::process::id(),
            written_at_utc: Utc::now().to_rfc3339(),
        }
    }
}

pub fn write_ready_descriptor(
    desc: &RuntimeReadyDescriptor,
    explicit_ready_file: Option<&std::path::Path>,
) -> Result<Vec<std::path::PathBuf>, String> {
    let payload = serde_json::to_string_pretty(&desc.connection_info()).map_err(|e| e.to_string())?;
    let mut written = Vec::new();

    let dir = default_ready_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("create ready dir {}: {e}", dir.display()))?;
    let reg_path = dir.join(format!("target-{}.json", desc.pid));
    std::fs::write(&reg_path, &payload).map_err(|e| format!("write {}: {e}", reg_path.display()))?;
    written.push(reg_path);

    if let Some(path) = explicit_ready_file {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create ready parent {}: {e}", parent.display()))?;
            }
        }
        std::fs::write(path, &payload).map_err(|e| format!("write {}: {e}", path.display()))?;
        written.push(path.to_path_buf());
    }
    Ok(written)
}

/// Retain the Runtime discovery API for existing in-process consumers.
pub fn discover_ready_targets(dir: Option<&std::path::Path>) -> Vec<RuntimeReadyDescriptor> {
    cavetto_control::discover_ready_targets(dir.unwrap_or(&default_ready_dir()), false)
}

#[cfg(test)]
mod ready_tests {
    use super::*;

    #[test]
    fn ready_descriptor_roundtrip_and_discovery() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut s = SessionState::new("cavetto", "web-wasm32", "dist/uikit.js", "solid", "debug");
        s.preview_url = Some("http://127.0.0.1:41000/".into());
        let desc = s.ready_descriptor("spidermonkey", "http://127.0.0.1:41001", false);
        let p = dir.path().join("target-self.json");
        std::fs::write(&p, serde_json::to_string_pretty(&desc).unwrap()).unwrap();
        let found = discover_ready_targets(Some(dir.path()));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].session_id, s.session_id);
        assert_eq!(found[0].preview_url.as_deref(), Some("http://127.0.0.1:41000/"));
    }
}

