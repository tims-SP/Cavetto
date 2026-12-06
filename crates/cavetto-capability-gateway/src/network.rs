//! CAP1: Cavetto Network Gateway (reqwest native transport, host-locked scopes,
//! per-redirect re-authorization, loopback/SSRF isolation, bounded bodies, redacted audits).

use crate::permission::{CapabilityDescriptor, CapabilitySupport, DynamicPermissionEngine};
use cavetto_evidence_store::{
    make_event, EvidenceStoreBackend, ExecutionContext, OriginActor, OriginChannel,
    PersistenceClass, ProducerKind,
};
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

pub const CAP_NET_HTTP: &str = "network.http";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpRequestSpec {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_max_bytes")]
    pub max_bytes: usize,
    #[serde(default = "default_max_redirects")]
    pub max_redirects: u8,
    #[serde(default)]
    pub allow_loopback_for_test: bool,
}

fn default_timeout_ms() -> u64 {
    10_000
}
fn default_max_bytes() -> usize {
    1024 * 1024
}
fn default_max_redirects() -> u8 {
    5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpResponseData {
    pub status: u16,
    pub final_url_redacted: String,
    pub body: String,
    pub bytes_read: usize,
    pub truncated: bool,
}

pub struct NetworkGateway {
    permissions: Arc<DynamicPermissionEngine>,
    evidence: Option<Arc<dyn EvidenceStoreBackend>>,
    seq: AtomicU64,
}

impl NetworkGateway {
    pub fn new(
        permissions: Arc<DynamicPermissionEngine>,
        evidence: Option<Arc<dyn EvidenceStoreBackend>>,
    ) -> Result<Self, String> {
        permissions.register_capability(
            CapabilityDescriptor {
                id: CAP_NET_HTTP.to_string(),
                category: "network".to_string(),
                requires_permission: true,
                description: "HTTP/HTTPS application egress through Cavetto Network Gateway".to_string(),
            },
            CapabilitySupport::Supported {
                backend: "reqwest-native".to_string(),
            },
        );
        Ok(Self {
            permissions,
            evidence,
            seq: AtomicU64::new(0),
        })
    }

    pub fn redact_url(url: &Url) -> String {
        let mut clean = url.clone();
        let _ = clean.set_password(None);
        let _ = clean.set_username("");
        if clean.query().is_some() {
            clean.set_query(Some("[redacted]"));
        }
        clean.to_string()
    }

    fn is_restricted_ip(ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.octets()[0] == 169 && v4.octets()[1] == 254
            }
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        }
    }

    fn validate_url_security(url: &Url, allow_loopback: bool) -> Result<String, String> {
        let scheme = url.scheme();
        if !matches!(scheme, "http" | "https") {
            return Err(format!("unsupported URL scheme '{scheme}'; only http/https allowed"));
        }
        let host = url
            .host_str()
            .ok_or_else(|| "URL missing host".to_string())?
            .to_string();

        if let Ok(ip) = host.parse::<IpAddr>() {
            if Self::is_restricted_ip(ip) && !(allow_loopback && ip.is_loopback()) {
                return Err(format!("SSRF isolation blocked restricted IP host '{host}'"));
            }
        } else if (host.eq_ignore_ascii_case("localhost") || host.ends_with(".local"))
            && !allow_loopback
        {
            return Err(format!("SSRF isolation blocked local host '{host}'"));
        } else if !allow_loopback {
            let port = url.port_or_known_default().unwrap_or(80);
            if let Ok(addrs) = (host.as_str(), port).to_socket_addrs() {
                for addr in addrs {
                    if Self::is_restricted_ip(addr.ip()) {
                        return Err(format!(
                            "SSRF isolation blocked resolved private/loopback IP {} for host '{host}'",
                            addr.ip()
                        ));
                    }
                }
            }
        }
        Ok(host)
    }

    fn emit_network_audit(
        &self,
        ctx: &ExecutionContext,
        method: &str,
        url_redacted: &str,
        decision: &str,
        outcome: &str,
        status_code: Option<u16>,
    ) {
        if let Some(ref ev) = self.evidence {
            let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
            let rec = make_event(
                "network.gateway.request",
                json!({
                    "capability_id": CAP_NET_HTTP,
                    "method": method,
                    "url_redacted": url_redacted,
                    "decision": decision,
                    "outcome": outcome,
                    "status_code": status_code
                }),
                "runtime.network_gateway",
                ProducerKind::Runtime,
                OriginActor::Application,
                OriginChannel::RuntimeInternal,
                ctx,
                PersistenceClass::Critical,
                seq,
            );
            let _ = ev.submit(rec);
        }
    }

    pub fn execute(
        &self,
        ctx: &ExecutionContext,
        spec: HttpRequestSpec,
    ) -> Result<HttpResponseData, String> {
        let mut current_url = Url::parse(&spec.url).map_err(|e| format!("invalid URL: {e}"))?;
        let method_upper = spec.method.to_ascii_uppercase();
        let method = reqwest::Method::from_bytes(method_upper.as_bytes())
            .map_err(|e| format!("invalid HTTP method: {e}"))?;

        for hop in 0..=spec.max_redirects {
            let redacted = Self::redact_url(&current_url);
            let host = match Self::validate_url_security(&current_url, spec.allow_loopback_for_test) {
                Ok(h) => h,
                Err(e) => {
                    self.emit_network_audit(ctx, &method_upper, &redacted, "deny", "ssrf_blocked", None);
                    return Err(e);
                }
            };

            let perm = self
                .permissions
                .evaluate(ctx, CAP_NET_HTTP, Some(&host), None, true);
            if !perm.allowed {
                self.emit_network_audit(
                    ctx,
                    &method_upper,
                    &redacted,
                    "deny",
                    "permission_denied",
                    None,
                );
                return Err(format!(
                    "network permission denied ({:?}): {}",
                    perm.state, perm.reason
                ));
            }

            enum HopOutcome {
                Redirect { status: u16, location: String },
                Complete { status: u16, body: Vec<u8>, truncated: bool },
                TransportErr(String),
                ProtocolErr(String),
            }

            let req_url = current_url.clone();
            let req_method = method.clone();
            let headers = spec.headers.clone();
            let req_body = if hop == 0 { spec.body.clone() } else { None };
            let timeout_ms = spec.timeout_ms;
            let limit = spec.max_bytes.min(8 * 1024 * 1024);

            let outcome = std::thread::spawn(move || -> HopOutcome {
                // Handle redirects manually so EVERY hop is re-checked for SSRF & host scope.
                let client = match Client::builder()
                    .redirect(Policy::none())
                    .timeout(Duration::from_millis(timeout_ms))
                    .build()
                {
                    Ok(c) => c,
                    Err(e) => return HopOutcome::TransportErr(format!("build reqwest client: {e}")),
                };
                let mut req = client.request(req_method, req_url);
                for (k, v) in headers {
                    req = req.header(k, v);
                }
                if let Some(b) = req_body {
                    req = req.body(b);
                }
                let mut resp = match req.send() {
                    Ok(r) => r,
                    Err(e) => return HopOutcome::TransportErr(e.to_string()),
                };
                let status = resp.status();
                if status.is_redirection() {
                    let loc = match resp
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                    {
                        Some(l) => l.to_string(),
                        None => return HopOutcome::ProtocolErr("redirect response missing Location header".to_string()),
                    };
                    return HopOutcome::Redirect {
                        status: status.as_u16(),
                        location: loc,
                    };
                }
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let mut truncated = false;
                loop {
                    let n = match resp.read(&mut chunk) {
                        Ok(n) => n,
                        Err(e) => return HopOutcome::ProtocolErr(format!("read response stream: {e}")),
                    };
                    if n == 0 {
                        break;
                    }
                    let remaining = limit.saturating_sub(buf.len());
                    if n > remaining {
                        buf.extend_from_slice(&chunk[..remaining]);
                        truncated = true;
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                HopOutcome::Complete {
                    status: status.as_u16(),
                    body: buf,
                    truncated,
                }
            })
            .join()
            .unwrap_or_else(|_| HopOutcome::TransportErr("http worker thread panicked".into()));

            let (status_u16, buf, truncated) = match outcome {
                HopOutcome::TransportErr(e) => {
                    self.emit_network_audit(
                        ctx,
                        &method_upper,
                        &redacted,
                        "allow",
                        "transport_error",
                        None,
                    );
                    return Err(format!("http transport error: {e}"));
                }
                HopOutcome::ProtocolErr(e) => return Err(e),
                HopOutcome::Redirect { status, location } => {
                    if hop == spec.max_redirects {
                        self.emit_network_audit(
                            ctx,
                            &method_upper,
                            &redacted,
                            "allow",
                            "redirect_limit_exceeded",
                            Some(status),
                        );
                        return Err("redirect limit exceeded".into());
                    }
                    current_url = current_url
                        .join(&location)
                        .map_err(|e| format!("invalid redirect Location: {e}"))?;
                    continue;
                }
                HopOutcome::Complete { status, body, truncated } => (status, body, truncated),
            };

            self.emit_network_audit(
                ctx,
                &method_upper,
                &redacted,
                "allow",
                "completed",
                Some(status_u16),
            );

            return Ok(HttpResponseData {
                status: status_u16,
                final_url_redacted: redacted,
                body: String::from_utf8_lossy(&buf).into_owned(),
                bytes_read: buf.len(),
                truncated,
            });
        }

        Err("unexpected redirect loop exit".into())
    }
}
