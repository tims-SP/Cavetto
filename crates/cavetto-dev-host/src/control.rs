//! Spec: docs/specs/dev-runtime-control-plane.md (CTR-DEV-RUNTIME-DESIGN, CON-DEV-RUNTIME)
//! Optional RPC/MCP attachment. Only the application owns the runtime.
use crate::{scope_debug_supported, HostRuntimeInit};
use cavetto_dev_mcp::{build_loopback_tls_config, spawn_http_server, RemoteEndpointConfig};
use cavetto_runtime::{write_private_record, CavettoRuntime, ControlPublication};
use serde_json::{json, Value};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[derive(Clone, clap::Args, Default)]
pub struct ControlOptions {
    /// Attach RPC and MCP to a numeric loopback address (e.g. 127.0.0.1:0).
    #[arg(long)]
    pub listen: Option<String>,
    /// Publish connection metadata for the attached server.
    #[arg(long)]
    pub ready_file: Option<PathBuf>,
    /// Use a local development certificate.
    #[arg(long)]
    pub tls: bool,
    /// Prefer CAVETTO_DEV_RUNTIME_TOKEN or automatic local session credentials.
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
    ) -> Result<(Value, ControlPublication), String> {
        let explicit = self
            .token
            .clone()
            .or_else(|| std::env::var("CAVETTO_DEV_RUNTIME_TOKEN").ok());
        let auto = explicit.is_none();
        let token = explicit.unwrap_or_else(random_credential);
        let observer =
            std::env::var("CAVETTO_DEV_OBSERVER_TOKEN").unwrap_or_else(|_| random_credential());
        validate_credentials(&token, &observer)?;
        let listen = loopback(self.listen.as_deref().unwrap_or(default_listen))?;
        let cert_path = data_dir.join("rd3-cert.pem");
        let use_tls = self.tls;
        let config = Arc::new(RemoteEndpointConfig::loopback_dev(token.clone(), observer));
        let tls = if use_tls {
            let (pem, config) = build_loopback_tls_config()?;
            write_private_record(&cert_path, &pem)
                .map_err(|e| format!("write {}: {e}", cert_path.display()))?;
            Some((pem, config))
        } else {
            None
        };
        let server = spawn_http_server(runtime.clone(), config, &listen.to_string(), tls).await?;
        let scheme = if use_tls { "https" } else { "http" };
        let descriptor = runtime.session_snapshot().ready_descriptor(
            runtime.engine_name(),
            format!("{scheme}://{}", server.addr),
            use_tls,
        );
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let published = ControlPublication::register(
            &descriptor,
            self.ready_file.as_deref(),
            auto.then_some(token),
        );
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let published = ControlPublication::publish_in(
            &data_dir.join("targets"),
            &descriptor,
            self.ready_file.as_deref(),
            auto.then_some(token),
        );
        let published =
            published.map_err(|error| format!("cannot publish control session: {error}"))?;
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
        host.js_tx.send(crate::JsCmd::ControlAttached(true))?;
        if let Some(watch) = &host.lifetime.watch {
            ready["watch_feedback"] = watch.connected().into();
        }
        let line = format!("CAVETTO_DEV_HOST_READY:{ready}");
        println!("{line}");
        if let Err(error) = std::io::Write::flush(&mut std::io::stdout()) {
            eprintln!("cannot flush ready line: {error}");
        }
        eprintln!("{line}");
        Ok(Some(ControlServer {
            queue: host.js_tx.clone(),
            runtime: Arc::downgrade(&host.lifetime.runtime),
            executor: Some(executor),
            _publication: published,
            ready,
        }))
    }
}

/// Dropping the attachment stops accepting calls without stopping the application.
#[must_use]
pub struct ControlServer {
    queue: crate::JsQueue,
    runtime: std::sync::Weak<CavettoRuntime>,
    executor: Option<tokio::runtime::Runtime>,
    _publication: ControlPublication,
    pub ready: Value,
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        if let Some(executor) = self.executor.take() {
            executor.shutdown_timeout(Duration::from_secs(2));
        }
        if let Some(runtime) = self.runtime.upgrade() {
            runtime.disconnect_debugger();
        }
        let _ = self.queue.send(crate::JsCmd::ControlAttached(false));
    }
}

fn random_credential() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn validate_credentials(owner: &str, observer: &str) -> Result<(), String> {
    if owner == observer
        || [owner, observer].iter().any(|token| {
            token.is_empty() || token.len() > 1024 || !token.bytes().all(|b| b.is_ascii_graphic())
        })
    {
        return Err(
            "control credentials must be distinct, nonempty ASCII tokens without whitespace".into(),
        );
    }
    Ok(())
}

fn loopback(value: &str) -> Result<SocketAddr, String> {
    let address = value
        .parse::<SocketAddr>()
        .map_err(|_| "control --listen requires a numeric loopback address and port".to_string())?;
    if !address.ip().is_loopback() {
        return Err("the development control server only listens on loopback".into());
    }
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_roles_and_loopback_are_required() {
        assert_ne!(random_credential(), random_credential());
        assert!(validate_credentials("owner", "read").is_ok());
        for (owner, observer) in [
            ("", "read"),
            ("owner", ""),
            ("same", "same"),
            ("a b", "read"),
        ] {
            assert!(validate_credentials(owner, observer).is_err());
        }
        for address in ["127.0.0.1:0", "[::1]:8787"] {
            assert!(loopback(address).is_ok());
        }
        for address in ["0.0.0.0:0", "[::]:8787", "192.168.1.1:80", "host:80"] {
            assert!(loopback(address).is_err());
        }
    }
}
