//! Spec: docs/specs/dev-runtime-control-plane.md (CTR-DEV-RUNTIME-DESIGN, CON-DEV-RUNTIME)
//! Optional RPC/MCP attachment. Only the application owns the runtime.
use crate::{scope_debug_supported, HostRuntimeInit};
use cavetto_dev_mcp::{build_loopback_tls_config, spawn_http_server, RemoteEndpointConfig};
use cavetto_runtime::CavettoRuntime;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[derive(Clone, clap::Args, Default)]
pub struct ControlOptions {
    /// Attach the RPC and MCP server at this address.
    #[arg(long)]
    pub listen: Option<String>,
    /// Publish connection metadata for the attached server.
    #[arg(long)]
    pub ready_file: Option<PathBuf>,
    /// Use a local development certificate.
    #[arg(long)]
    pub tls: bool,
    /// Bearer token. Defaults to CAVETTO_DEV_RUNTIME_TOKEN for attached servers.
    #[arg(long)]
    pub token: Option<String>,
}

impl ControlOptions {
    pub fn enabled(&self) -> bool {
        self.listen.is_some() || self.ready_file.is_some() || self.tls || self.token.is_some()
    }

    /// Attach to an existing target on a host-provided Tokio executor.
    pub async fn bind(
        &self,
        runtime: Arc<CavettoRuntime>,
        data_dir: &Path,
        default_listen: &str,
    ) -> Result<(Value, Vec<PathBuf>), String> {
        let token = self
            .token
            .clone()
            .or_else(|| std::env::var("CAVETTO_DEV_RUNTIME_TOKEN").ok())
            .unwrap_or_else(|| "local-dev-token".into());
        let listen = self.listen.as_deref().unwrap_or(default_listen);
        let cert_path = data_dir.join("rd3-cert.pem");
        let use_tls = self.tls;
        let config = Arc::new(RemoteEndpointConfig::loopback_dev(
            token,
            "observer-token".into(),
        ));
        let tls = if use_tls {
            let (pem, config) = build_loopback_tls_config()?;
            fs::write(&cert_path, &pem)
                .map_err(|e| format!("write {}: {e}", cert_path.display()))?;
            Some((pem, config))
        } else {
            None
        };
        let server = spawn_http_server(runtime.clone(), config, listen, tls).await?;
        let scheme = if use_tls { "https" } else { "http" };
        let descriptor = runtime.session_snapshot().ready_descriptor(
            runtime.engine_name(),
            format!("{scheme}://{}", server.addr),
            use_tls,
        );
        let published = cavetto_runtime::write_ready_descriptor(&descriptor, self.ready_file.as_deref())?;
        let mut ready = descriptor.connection_info();
        ready["cert_pem"] = json!(use_tls.then_some(cert_path));
        Ok((ready, published))
    }

    /// Native UI hosts have no async executor. Keep it only while connected.
    pub fn attach(
        &self,
        host: &HostRuntimeInit,
        data_dir: &Path,
    ) -> Result<Option<ControlServer>, String> {
        if !self.enabled() {
            return Ok(None);
        }
        let executor = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
        let (mut ready, published) = executor.block_on(self.bind(
            host.lifetime.runtime.clone(),
            data_dir,
            "127.0.0.1:8787",
        ))?;
        ready["os"] = std::env::consts::OS.into();
        ready["arch"] = std::env::consts::ARCH.into();
        ready["scope_debug"] = scope_debug_supported().into();
        ready["ui_backend"] = host.ui_backend.identity().backend_id.into();
        let line = format!("CAVETTO_DEV_HOST_READY:{ready}");
        println!("{line}");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        eprintln!("{line}");
        Ok(Some(ControlServer {
            executor: Some(executor),
            published,
            ready,
        }))
    }
}

/// Dropping the attachment stops accepting calls without stopping the application.
#[must_use]
pub struct ControlServer {
    executor: Option<tokio::runtime::Runtime>,
    published: Vec<PathBuf>,
    pub ready: Value,
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        if let Some(executor) = self.executor.take() {
            executor.shutdown_timeout(Duration::from_secs(2));
        }
        // A different target may have taken over the launcher's ready file.
        for path in &self.published {
            if let Ok(raw) = fs::read(path) {
                if let Ok(record) = serde_json::from_slice::<Value>(&raw) {
                    if record["session_id"] == self.ready["session_id"]
                        && record["rpc_endpoint"] == self.ready["rpc_endpoint"]
                    {
                        let _ = fs::remove_file(path);
                    }
                }
            }
        }
    }
}
