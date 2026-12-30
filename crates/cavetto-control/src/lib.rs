//! Spec: docs/specs/dev-runtime-control-plane.md (CTR-DEV-RUNTIME-DESIGN, CTR-AGENT-OP-0.2, CON-DEV-RUNTIME, CON-SESSION-LEASE)
//! Shared wire types and local target discovery. A host supplies the execution
//! boundary; no debugger, listener or concrete application lives here.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
mod discovery;
mod storage;
pub use discovery::{
    default_ready_dir, discover_ready_targets, is_local_endpoint, load_ready_file,
    local_credential, runtime_dir, write_private_record, write_ready_descriptor,
    ControlPublication,
};
pub use storage::{validate_home_export_paths, validate_storage_app};

/// Authenticated RPC and MCP routes relative to the same target.
pub const RPC_PATH: &str = "/runtime/v1/rpc";
pub const MCP_PATH: &str = "/mcp";

pub fn rpc_url(endpoint: &str) -> String {
    format!("{}{RPC_PATH}", endpoint.trim_end_matches('/'))
}

pub fn mcp_url(endpoint: &str) -> String {
    format!("{}{MCP_PATH}", endpoint.trim_end_matches('/'))
}

/// Only local hosts may use the ephemeral development certificate.
pub fn allow_loopback_certificate(endpoint: &str) -> bool {
    let Some(authority) = endpoint.trim_end_matches('/').strip_prefix("https://") else {
        return false;
    };
    authority
        .parse::<std::net::SocketAddr>()
        .is_ok_and(|addr| addr.ip().is_loopback())
        || authority
            .strip_prefix("localhost:")
            .is_some_and(|port| port.parse::<u16>().is_ok())
}

/// A control request. Remote adapters replace the claimed principal after authentication.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeRequest {
    pub request_id: String,
    #[serde(default = "default_principal")]
    pub principal_id: String,
    #[serde(default)]
    pub lease_epoch: Option<u64>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

fn default_principal() -> String {
    "local-dev".to_string()
}

/// Identity verified by the transport. Never deserialize this from tool arguments.
#[derive(Debug, Clone, Serialize)]
pub struct ControlPrincipal {
    pub principal_id: String,
    pub max_role: LeaseRole,
}

/// A single application target. The implementation owns session state,
/// lease fencing, capability checks and evidence for every adapter.
pub trait ControlTarget: Send + Sync {
    /// Trusted in-process owner only.
    fn handle_request(&self, request: RuntimeRequest) -> Value;

    /// Apply transport credentials before entering the same execution path.
    fn handle_authenticated(
        &self,
        principal: &ControlPrincipal,
        request: RuntimeRequest,
    ) -> Result<Value, Value>;
}

/// Formats an Agent 0.2 compliant OperationResult envelope (`schemas/dev-runtime/0.2/operation-result.schema.json`).
#[expect(
    clippy::too_many_arguments,
    reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch"
)]
pub fn build_operation_result(
    operation_id: &str,
    session_id: Option<&str>,
    ok: bool,
    status: &str,
    summary: &str,
    data: Value,
    diagnostics: Vec<Value>,
    error: Option<Value>,
) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("schemaVersion".into(), json!("0.2"));
    obj.insert("ok".into(), json!(ok));
    obj.insert("operationId".into(), json!(operation_id));
    if let Some(sid) = session_id {
        obj.insert("sessionId".into(), json!(sid));
    }
    obj.insert("status".into(), json!(status));
    obj.insert("summary".into(), json!(summary));
    obj.insert("data".into(), data);
    obj.insert("artifacts".into(), json!([]));
    obj.insert("diagnostics".into(), json!(diagnostics));
    if let Some(err) = error {
        obj.insert("error".into(), err);
    }
    Value::Object(obj)
}

/// Maximum authority carried by a credential or a session lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaseRole {
    Observer = 0,
    Controller = 1,
    Owner = 2,
}

impl LeaseRole {
    /// Resolve the default once for both admission and lease acquisition.
    pub fn requested(params: &Value) -> Option<Self> {
        match params.get("role") {
            None => Some(Self::Controller),
            Some(role) => match role.as_str()? {
                "observer" => Some(Self::Observer),
                "controller" => Some(Self::Controller),
                "owner" => Some(Self::Owner),
                _ => None,
            },
        }
    }
}

/// Published by `cavetto-dev-host` / `cavetto-web-bridge` on startup so `cavetto-dev` CLI
/// and external agents discover the actual bound RPC endpoint and Preview URL without guessing ports.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeReadyDescriptor {
    pub schema: String,
    pub rpc_endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
    pub runtime_process_instance_id: String,
    pub session_id: String,
    pub target_environment_id: String,
    pub app_id: String,
    pub generation_id: String,
    #[serde(default)]
    pub engine: String,
    pub framework: String,
    pub build_profile: String,
    pub tls: bool,
    pub pid: u32,
    pub written_at_utc: String,
}

impl RuntimeReadyDescriptor {
    /// URLs are derived from the bound address, never from the Preview page.
    pub fn rpc_url(&self) -> String {
        rpc_url(&self.rpc_endpoint)
    }

    pub fn mcp_url(&self) -> String {
        mcp_url(&self.rpc_endpoint)
    }

    /// Ready files and CLI target listings carry identical connection metadata.
    pub fn connection_info(&self) -> Value {
        let mut info = serde_json::json!(self);
        // The native launcher and Node Test SDK call the base address "endpoint".
        info["endpoint"] = self.rpc_endpoint.as_str().into();
        info["rpc_url"] = self.rpc_url().into();
        info["mcp_url"] = self.mcp_url().into();
        info
    }
}

/// Exclude exited servers from discovery, including children awaiting reaping.
/// Permission errors are treated conservatively when pruning another process.
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        match std::fs::read(format!("/proc/{pid}/stat")) {
            Ok(stat) => running_stat(&stat),
            Err(error) => error.kind() != std::io::ErrorKind::NotFound,
        }
    }
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
    {
        use rustix::process::{test_kill_process, Pid};
        i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .is_some_and(|id| test_kill_process(id) != Err(rustix::io::Errno::SRCH))
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, STILL_ACTIVE},
            System::Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        };
        // SAFETY: Query-only, non-inheritable handle owned for this call. The
        // output pointer is valid and the handle is closed exactly once.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return GetLastError() != ERROR_INVALID_PARAMETER;
            }
            let mut code = 0;
            let success = GetExitCodeProcess(process, &mut code);
            CloseHandle(process);
            success == 0 || code == STILL_ACTIVE as u32
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        // Platforms without OS process enumeration can only identify self.
        false
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn running_stat(stat: &[u8]) -> bool {
    // The comm field is parenthesized and may itself contain spaces or ')'.
    let state = stat
        .iter()
        .rposition(|byte| *byte == b')')
        .and_then(|i| stat.get(i + 2));
    !matches!(state, Some(b'Z' | b'X' | b'x'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_process_can_be_targeted_but_zero_cannot() {
        assert!(is_pid_alive(std::process::id()));
        assert!(!is_pid_alive(0));
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn zombies_have_no_live_transport() {
        assert!(!running_stat(b"51 (a) name) Z 1 2 3"));
        assert!(!running_stat(b"51 (name) X 1 2 3"));
        assert!(running_stat(b"51 (name) S 1 2 3"));
    }

    #[test]
    fn only_local_target_addresses_accept_development_certificates() {
        for addr in ["127.0.0.1:1234", "[::1]:1234", "localhost:1234"] {
            assert!(allow_loopback_certificate(&format!("https://{addr}/")));
        }
        for addr in [
            "localhost.example:443",
            "127.0.0.1:443@example.org",
            "192.0.2.1:1234",
        ] {
            assert!(!allow_loopback_certificate(&format!("https://{addr}")));
        }
    }
}
