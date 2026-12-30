//! Spec: docs/specs/capability-and-platform.md (CON-NETWORK-GATEWAY, CTR-NETWORK-GATEWAY)
//! CAP1: Cavetto Network Gateway (reqwest native transport, host-locked scopes,
//! per-redirect re-authorization, loopback/SSRF isolation, bounded bodies, redacted audits).

use crate::permission::{CapabilityDescriptor, CapabilitySupport, DynamicPermissionEngine};
use cavetto_evidence_store::{
    make_event, EvidenceStoreBackend, ExecutionContext, OriginActor, OriginChannel,
    PersistenceClass, ProducerKind,
};
use reqwest::redirect::Policy;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;
use url::Url;

pub const CAP_NET_HTTP: &str = "network.http";

#[derive(Debug, Clone)]
pub struct HttpScope {
    method: String,
    scheme: String,
    host: String,
    port: u16,
    path_prefix: String,
}

impl HttpScope {
    fn covers_origin(&self, url: &Url, host: &str) -> bool {
        self.scheme == url.scheme()
            && self.host == host
            && Some(self.port) == url.port_or_known_default()
    }

    pub fn new(method: &str, url_prefix: &str) -> Result<Self, String> {
        reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| "invalid HTTP method")?;
        let parsed = parse_scoped_url(url_prefix)?;
        let host = NetworkGateway::validate_url_security(&parsed)?;
        if parsed.query().is_some() {
            return Err("URL prefix must not contain a query".into());
        }
        Ok(Self {
            method: method.into(),
            scheme: parsed.scheme().into(),
            host,
            port: parsed.port_or_known_default().ok_or("URL missing port")?,
            path_prefix: parsed.path().into(),
        })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    fn matches(&self, method: &str, url: &Url, host: &str) -> bool {
        method == self.method
            && self.covers_origin(url, host)
            && reject_ambiguous_path(url.path()).is_ok()
            && url
                .path()
                .strip_prefix(&self.path_prefix)
                .is_some_and(|rest| {
                    rest.is_empty() || self.path_prefix.ends_with('/') || rest.starts_with('/')
                })
    }
}

// Check the wire path before the URL parser can remove dot segments.
fn parse_scoped_url(input: &str) -> Result<Url, String> {
    if input.contains(['#', '\\']) || input.bytes().any(|b| b <= 32 || b == 127) {
        return Err("invalid HTTP URL".into());
    }
    let (_, rest) = input.split_once("://").ok_or("missing HTTP authority")?;
    let resource = rest.split('?').next().unwrap_or_default();
    let (authority, path) = resource.split_once('/').unwrap_or((resource, ""));
    if authority.is_empty() || authority.contains('@') {
        return Err("expected an HTTP host without credentials".into());
    }
    reject_ambiguous_path(path)?;
    Url::parse(input).map_err(|_| "invalid HTTP URL".into())
}

fn reject_ambiguous_path(path: &str) -> Result<(), String> {
    for token in path.split('%').skip(1) {
        let decoded = token
            .get(..2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .ok_or("malformed percent encoding in path")?;
        if matches!(decoded, b'.' | b'/' | b'\\' | b'%' | 0..=31 | 127) {
            return Err("ambiguous path encoding".into());
        }
    }
    if path.split('/').any(|segment| matches!(segment, "." | "..")) {
        return Err("ambiguous path traversal".into());
    }
    Ok(())
}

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

/// The host supplies the existing store and its live session identity.
/// Neither the store nor this binding confers a network grant.
#[derive(Clone)]
pub struct HttpEvidence {
    store: Arc<dyn EvidenceStoreBackend>,
    session: Option<(String, String)>,
}

impl HttpEvidence {
    pub fn for_session(store: Arc<dyn EvidenceStoreBackend>, process: &str, session: &str) -> Self {
        Self {
            store,
            session: Some((process.to_owned(), session.to_owned())),
        }
    }
}

pub struct NetworkGateway {
    permissions: Arc<DynamicPermissionEngine>,
    evidence: OnceLock<HttpEvidence>,
    seq: AtomicU64,
    reactor: OnceLock<Result<tokio::runtime::Runtime, String>>,
    scopes: OnceLock<Vec<HttpScope>>,
    #[cfg(test)]
    pub(crate) test_loopback: bool,
}

/// Release the registration even if the caller cannot take its ID.
struct RequestRegistration<'a> {
    permissions: &'a DynamicPermissionEngine,
    id: Option<uuid::Uuid>,
}

impl RequestRegistration<'_> {
    fn finish(&mut self) -> bool {
        self.id
            .take()
            .is_some_and(|id| self.permissions.finish_request(id))
    }
}

impl Drop for RequestRegistration<'_> {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Drop for NetworkGateway {
    fn drop(&mut self) {
        // Dev Runtime owners may themselves live in a Tokio context.
        if let Some(Ok(runtime)) = self.reactor.take() {
            runtime.shutdown_background();
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ResponseText {
    Lossy,
    Utf8,
    TransferStatus,
    TransferUtf8,
}

impl ResponseText {
    fn decode(self, bytes: Vec<u8>) -> Result<String, String> {
        match String::from_utf8(bytes) {
            Ok(text) => Ok(text),
            Err(error) if matches!(self, Self::Lossy) =>
                Ok(String::from_utf8_lossy(error.as_bytes()).into_owned()),
            Err(_) => Err("Expected a UTF-8 response".into()),
        }
    }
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
                description: "HTTP/HTTPS application egress through Cavetto Network Gateway"
                    .to_string(),
            },
            CapabilitySupport::Supported {
                backend: "reqwest-native".to_string(),
            },
        );
        Ok(Self {
            permissions,
            evidence: evidence
                .map(|store| HttpEvidence {
                    store,
                    session: None,
                })
                .map(OnceLock::from)
                .unwrap_or_default(),
            seq: AtomicU64::new(0),
            reactor: OnceLock::new(),
            scopes: OnceLock::new(),
            #[cfg(test)]
            test_loopback: false,
        })
    }

    pub(crate) fn bind_http_evidence(&self, evidence: HttpEvidence) -> Result<(), String> {
        self.evidence
            .set(evidence)
            .map_err(|_| "HTTP evidence already bound".to_string())
    }

    pub(crate) fn install_scopes(&self, scopes: Vec<HttpScope>) -> Result<(), String> {
        self.scopes
            .set(scopes)
            .map_err(|_| "network scopes already installed".to_string())
    }

    /// Preconnect admits only the origin, never a method or a stream.
    pub(crate) fn authorize_http_origin(
        &self,
        ctx: &ExecutionContext,
        origin: &str,
    ) -> Result<String, String> {
        let parsed = parse_scoped_url(origin)?;
        if parsed.query().is_some() || parsed.path() != "/" {
            return Err("HTTP/2 origin must not contain a query or path".into());
        }
        let host = Self::validate_url_security(&parsed)?;
        if !self.scopes.get().is_some_and(|scopes| {
            scopes
                .iter()
                .any(|scope| scope.covers_origin(&parsed, &host))
        }) {
            self.emit_network_audit(ctx, "CONNECT", &parsed, "deny", "origin_denied", None);
            return Err("origin not authorized by an installed network scope".into());
        }
        self.check_host(ctx, "CONNECT", &parsed, &host)?;
        self.emit_network_audit(ctx, "CONNECT", &parsed, "allow", "permitted_origin", None);
        Ok(host)
    }

    fn authorize_hop(
        &self,
        ctx: &ExecutionContext,
        method: &str,
        url: &Url,
    ) -> Result<String, String> {
        let host = match Self::validate_url_security(url) {
            Ok(h) => h,
            Err(e) => {
                self.emit_network_audit(ctx, method, url, "deny", "ssrf_blocked", None);
                return Err(e);
            }
        };

        if let Some(scopes) = self.scopes.get() {
            if !scopes.iter().any(|scope| scope.matches(method, url, &host)) {
                self.emit_network_audit(ctx, method, url, "deny", "scope_denied", None);
                return Err("request not authorized by an installed network scope".into());
            }
        }

        self.check_host(ctx, method, url, &host)?;
        Ok(host)
    }

    fn check_host(
        &self,
        ctx: &ExecutionContext,
        method: &str,
        url: &Url,
        host: &str,
    ) -> Result<(), String> {
        let perm = self
            .permissions
            .evaluate(ctx, CAP_NET_HTTP, Some(host), None, true);
        if !perm.allowed {
            self.emit_network_audit(ctx, method, url, "deny", "permission_denied", None);
            return Err(format!(
                "network permission denied ({:?}): {}",
                perm.state, perm.reason
            ));
        }
        Ok(())
    }

    pub(crate) fn authorize_http(
        &self,
        ctx: &ExecutionContext,
        method: &str,
        url: &str,
    ) -> Result<(), String> {
        if self.scopes.get().is_none() {
            return Err("network scopes not installed".into());
        }
        reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| "invalid HTTP method")?;
        let parsed = parse_scoped_url(url)?;
        self.authorize_hop(ctx, method, &parsed)?;
        self.emit_network_audit(ctx, method, &parsed, "allow", "permitted", None);
        Ok(())
    }

    pub fn redact_url(url: &Url) -> String {
        let mut clean = url.clone();
        clean.set_fragment(None);
        let _ = clean.set_password(None);
        let _ = clean.set_username("");
        if clean.query().is_some() {
            clean.set_query(Some("[redacted]"));
        }
        clean.to_string()
    }

    fn is_restricted_ip(ip: IpAddr) -> bool {
        match ip.to_canonical() {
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

    fn validate_url_security(url: &Url) -> Result<String, String> {
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("expected HTTP(S) URL without embedded credentials".into());
        }
        let host = url.host().ok_or("URL missing host")?;
        Ok(match host {
            url::Host::Domain(name) => name.to_owned(),
            url::Host::Ipv4(ip) => ip.to_string(),
            url::Host::Ipv6(ip) => ip.to_string(),
        })
    }

    fn emit_network_audit(
        &self,
        ctx: &ExecutionContext,
        method: &str,
        url: &Url,
        decision: &'static str,
        outcome: &'static str,
        status_code: Option<u16>,
    ) {
        if let Some(ev) = self.evidence.get() {
            // Response metadata may retain a path. Persistent evidence is
            // stricter: only the HTTP origin and a fixed method vocabulary.
            let origin = match url.scheme() {
                "http" | "https" if url.has_host() => url.origin().ascii_serialization(),
                _ => "[redacted]".to_owned(),
            };
            let method = match method {
                "GET" | "HEAD" | "POST" | "PUT" | "DELETE" | "CONNECT" | "OPTIONS" | "TRACE"
                | "PATCH" => method,
                _ => "OTHER",
            };
            let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
            let mut rec = make_event(
                "network.gateway.request",
                json!({
                    "capability_id": CAP_NET_HTTP,
                    "method": method,
                    "url_redacted": origin,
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
            if let Some((process, session)) = &ev.session {
                // Each AppGateway has a fresh session UUID and sequence.
                // Keep its generation and trace, but index under the host session.
                rec.producer.instance_id.clone_from(&ctx.session_id);
                rec.context.runtime_process_instance_id = Some(process.clone());
                rec.context.session_id = Some(session.clone());
            }
            let _ = ev.store.submit(rec);
        }
    }

    pub fn execute(
        &self,
        ctx: &ExecutionContext,
        spec: HttpRequestSpec,
    ) -> Result<HttpResponseData, String> {
        self.execute_guarded(ctx, spec, (), |_| Ok(()))
    }

    /// Keep generation admission locked through request registration only.
    /// Closing the app can then interrupt DNS, connect or body reads.
    pub(crate) fn execute_guarded(
        &self,
        ctx: &ExecutionContext,
        spec: HttpRequestSpec,
        admission: impl Sized,
        on_registered: impl FnOnce(uuid::Uuid) -> Result<(), String>,
    ) -> Result<HttpResponseData, String> {
        self.execute_text(ctx, spec, admission, on_registered, ResponseText::Lossy)
    }

    pub(crate) fn execute_text(
        &self,
        ctx: &ExecutionContext,
        spec: HttpRequestSpec,
        admission: impl Sized,
        on_registered: impl FnOnce(uuid::Uuid) -> Result<(), String>,
        decoding: ResponseText,
    ) -> Result<HttpResponseData, String> {
        let (id, mut cancelled) = self
            .permissions
            .begin_request(CAP_NET_HTTP, &ctx.generation_id)
            .map_err(|error| error.to_string())?;
        let mut registration = RequestRegistration {
            permissions: &self.permissions,
            id: Some(id),
        };
        drop(admission);
        on_registered(id)?;
        if !matches!(cancelled.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)) {
            return Err("network request cancelled".into());
        }
        let result = self.request(ctx, spec, cancelled, decoding);
        if !registration.finish() {
            return Err("network request cancelled".into());
        }
        result
    }

    fn request(
        &self,
        ctx: &ExecutionContext,
        mut spec: HttpRequestSpec,
        mut cancelled: tokio::sync::oneshot::Receiver<()>,
        decoding: ResponseText,
    ) -> Result<HttpResponseData, String> {
        let deadline = std::time::Instant::now()
            .checked_add(Duration::from_millis(spec.timeout_ms))
            .ok_or("request deadline out of range")?;
        if spec
            .body
            .as_ref()
            .is_some_and(|body| body.len() > 8 * 1024 * 1024)
        {
            return Err("request body exceeds limit".into());
        }
        if spec
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("host"))
        {
            return Err("the transport owns the Host header".into());
        }

        let mut current_url = if self.scopes.get().is_some() {
            parse_scoped_url(&spec.url)?
        } else {
            Url::parse(&spec.url).map_err(|e| format!("invalid URL: {e}"))?
        };
        let method_upper = spec.method.to_ascii_uppercase();
        let method = reqwest::Method::from_bytes(method_upper.as_bytes())
            .map_err(|e| format!("invalid HTTP method: {e}"))?;

        for hop in 0..=spec.max_redirects {
            let host = self.authorize_hop(ctx, &method_upper, &current_url)?;

            enum HopOutcome {
                Redirect {
                    status: u16,
                    location: String,
                },
                Complete {
                    status: u16,
                    body: Vec<u8>,
                    truncated: bool,
                },
                TransportErr(String),
                ProtocolErr(String),
            }

            let req_url = current_url.clone();
            let req_method = method.clone();
            let headers = spec.headers.clone();
            // Transfer the payload once. Redirects never replay the body.
            let req_body = spec.body.take();
            let allow_loopback = false;
            #[cfg(test)]
            let allow_loopback = self.test_loopback || allow_loopback;
            let limit = spec.max_bytes.min(8 * 1024 * 1024);

            // One lazy reactor per gateway. HTTP ownership never enters the JS thread.
            let reactor = self
                .reactor
                .get_or_init(|| {
                    tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(1)
                        .enable_all()
                        .build()
                        .map_err(|e| e.to_string())
                })
                .as_ref()
                .map_err(Clone::clone)?;
            let operation = async move {
                // Resolve only after authorization and pin the checked addresses to
                // this hop, including on redirects. No second resolver or proxy.
                let port = req_url.port_or_known_default().unwrap();
                let addresses: Vec<_> = match tokio::net::lookup_host((host.as_str(), port)).await {
                    Ok(addrs) => addrs.collect(),
                    Err(e) => {
                        return HopOutcome::TransportErr(format!("DNS resolution failed: {e}"))
                    }
                };
                if addresses.is_empty()
                    || addresses.iter().any(|addr| {
                        let ip = addr.ip().to_canonical();
                        Self::is_restricted_ip(ip) && !(allow_loopback && ip.is_loopback())
                    })
                {
                    return HopOutcome::ProtocolErr("restricted destination".into());
                }
                // Handle redirects manually so EVERY hop is re-checked for SSRF & host scope.
                let mut client = Client::builder()
                    .redirect(Policy::none())
                    .no_proxy()
                    .resolve_to_addrs(&host, &addresses);
                if matches!(decoding, ResponseText::TransferStatus | ResponseText::TransferUtf8) {
                    client = client.https_only(true).retry(reqwest::retry::never());
                }
                let client = match client.build() {
                    Ok(c) => c,
                    Err(e) => {
                        return HopOutcome::TransportErr(format!("build reqwest client: {e}"))
                    }
                };
                let mut req = client.request(req_method, req_url);
                for (k, v) in headers {
                    req = req.header(k, v);
                }
                if let Some(b) = req_body {
                    req = req.body(b);
                }
                let mut resp = match req.send().await {
                    Ok(r) => r,
                    Err(e) => return HopOutcome::TransportErr(e.without_url().to_string()),
                };
                let status = resp.status();
                if status.is_redirection() {
                    let loc = match resp
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                    {
                        Some(l) => l.to_string(),
                        None => {
                            return HopOutcome::ProtocolErr(
                                "redirect response missing Location header".to_string(),
                            )
                        }
                    };
                    return HopOutcome::Redirect {
                        status: status.as_u16(),
                        location: loc,
                    };
                }
                // A conditional create has no response-body authority. Return
                // only the status, even if the server sends arbitrary data.
                if matches!(decoding, ResponseText::TransferStatus) {
                    return HopOutcome::Complete {
                        status: status.as_u16(),
                        body: Vec::new(),
                        truncated: false,
                    };
                }
                if matches!(decoding, ResponseText::TransferUtf8)
                    && (status == reqwest::StatusCode::PARTIAL_CONTENT
                        || resp.headers().contains_key(reqwest::header::CONTENT_RANGE))
                {
                    return HopOutcome::ProtocolErr("partial HTTP readback".into());
                }
                let mut buf = Vec::new();
                let mut truncated = false;
                loop {
                    let chunk = match resp.chunk().await {
                        Ok(Some(bytes)) => bytes,
                        Ok(None) => break,
                        Err(e) => {
                            return HopOutcome::ProtocolErr(format!(
                                "read response stream: {}",
                                e.without_url()
                            ))
                        }
                    };
                    let n = chunk.len();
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
            };
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            reactor.spawn(async move {
                let outcome = tokio::select! {
                    biased;
                    _ = &mut cancelled => HopOutcome::TransportErr("cancelled".into()),
                    _ = tokio::time::sleep_until(deadline.into()) => HopOutcome::TransportErr("request deadline exceeded".into()),
                    outcome = operation => outcome,
                };
                let _ = send.send((outcome, cancelled));
            });
            let outcome;
            (outcome, cancelled) = receive.recv().map_err(|_| "HTTP reactor stopped")?;
            let (status_u16, buf, truncated) = match outcome {
                HopOutcome::TransportErr(e) => {
                    self.emit_network_audit(
                        ctx,
                        &method_upper,
                        &current_url,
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
                            &current_url,
                            "allow",
                            "redirect_limit_exceeded",
                            Some(status),
                        );
                        return Err("redirect limit exceeded".into());
                    }
                    if !matches!(method, reqwest::Method::GET | reqwest::Method::HEAD) {
                        return Err("automatic redirects require GET or HEAD".into());
                    }
                    let previous = current_url.origin();
                    current_url = current_url
                        .join(&location)
                        .map_err(|e| format!("invalid redirect Location: {e}"))?;
                    if matches!(&previous, url::Origin::Tuple(scheme, _, _) if scheme == "https")
                        && current_url.scheme() != "https"
                    {
                        return Err("insecure redirect from HTTPS".into());
                    }
                    if current_url.origin() != previous {
                        spec.headers.clear();
                    }
                    continue;
                }
                HopOutcome::Complete {
                    status,
                    body,
                    truncated,
                } => (status, body, truncated),
            };

            self.emit_network_audit(
                ctx,
                &method_upper,
                &current_url,
                "allow",
                "completed",
                Some(status_u16),
            );

            return Ok(HttpResponseData {
                status: status_u16,
                final_url_redacted: Self::redact_url(&current_url),
                bytes_read: buf.len(),
                // A byte limit can split a UTF-8 character. An incomplete
                // readback is rejected by the caller before delivery.
                body: if truncated && matches!(decoding, ResponseText::TransferUtf8) {
                    String::new()
                } else {
                    decoding.decode(buf)?
                },
                truncated,
            });
        }

        Err("unexpected redirect loop exit".into())
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;
    use crate::{AppGateway, GrantScope};
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        sync::mpsc,
        thread,
        time::Instant,
    };

    fn spec(url: String) -> HttpRequestSpec {
        serde_json::from_value(serde_json::json!({"url": url, "method": "GET"})).unwrap()
    }

    #[test]
    fn strict_delivery_preserves_literal_replacement_and_rejects_incomplete_utf8() {
        let literal = "茶�".as_bytes().to_vec();
        assert_eq!(ResponseText::Utf8.decode(literal).unwrap(), "茶�");
        // Lossy replacement has the same encoded length as these three
        // bytes, so comparing lengths after decoding is insufficient.
        let incomplete = vec![0xf0, 0x9f, 0x8c];
        assert!(ResponseText::Utf8.decode(incomplete.clone()).is_err());
        assert_eq!(ResponseText::Lossy.decode(incomplete).unwrap(), "�");
    }

    fn accept_request(listener: &TcpListener) -> TcpStream {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        Instant::now() < deadline,
                        "request never reached the listener"
                    );
                    thread::sleep(Duration::from_millis(5));
                }
                Err(err) => panic!("accept: {err}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut headers = Vec::new();
        while !headers.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            socket.read_exact(&mut byte).unwrap();
            headers.push(byte[0]);
            assert!(headers.len() < 8192);
        }
        socket
    }

    #[test]
    fn concurrent_requests_cancel_independently_and_discard_late_completion() {
        let permissions = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let ctx = ExecutionContext {
            runtime_process_instance_id: "test-process".into(),
            session_id: "test-session".into(),
            generation_id: "current".into(),
            operation_id: None,
            scenario_run_id: None,
            trace_id: "test-trace".into(),
            current_span_id: None,
        };
        let mut gateway = NetworkGateway::new(permissions.clone(), None).unwrap();
        gateway.test_loopback = true;
        permissions
            .grant(
                &ctx,
                CAP_NET_HTTP,
                GrantScope::HostLocked {
                    hosts: vec!["127.0.0.1".into()],
                },
            )
            .unwrap();
        let first_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let other_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        first_listener.set_nonblocking(true).unwrap();
        other_listener.set_nonblocking(true).unwrap();
        let (first_ids, first_registered) = mpsc::sync_channel(1);
        let (other_ids, other_registered) = mpsc::sync_channel(1);

        thread::scope(|scope| {
            let first = scope.spawn(|| {
                gateway.execute_guarded(
                    &ctx,
                    spec(format!("http://{}/", first_listener.local_addr().unwrap())),
                    (),
                    |id| first_ids.send(id).map_err(|err| err.to_string()),
                )
            });
            let other = scope.spawn(|| {
                gateway.execute_guarded(
                    &ctx,
                    spec(format!("http://{}/", other_listener.local_addr().unwrap())),
                    (),
                    |id| other_ids.send(id).map_err(|err| err.to_string()),
                )
            });
            let first_id = first_registered
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            let other_id = other_registered
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            let mut first_socket = accept_request(&first_listener);
            let mut other_socket = accept_request(&other_listener);
            assert!(!permissions.cancel_request(CAP_NET_HTTP, "retired", first_id));
            assert!(!permissions.cancel_request("storage.app", "current", first_id));
            assert!(permissions.cancel_request(CAP_NET_HTTP, "current", first_id));
            assert!(!permissions.cancel_request(CAP_NET_HTTP, "current", first_id));

            let _ = first_socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nlate");
            other_socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
            assert_eq!(
                first.join().unwrap().unwrap_err(),
                "network request cancelled"
            );
            assert_eq!(other.join().unwrap().unwrap().body, "ok");
            assert!(!permissions.finish_request(first_id));
            assert!(!permissions.finish_request(other_id));
        });
    }

    #[test]
    fn host_can_cancel_before_dispatch_and_old_generation_cannot_cancel() {
        let root = tempfile::tempdir().unwrap();
        let gateway = AppGateway::session(root.path().into(), "current").unwrap();
        let result = gateway.request_http_with_registration(
            "current",
            spec("http://127.0.0.1/".into()),
            |id| {
                assert!(gateway.cancel_http_request("retired", id).is_err());
                assert!(gateway.cancel_http_request("current", id)?);
                assert!(!gateway.cancel_http_request("current", id)?);
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err(), "network request cancelled");
    }

    #[test]
    fn rejected_registration_releases_capacity_without_sending() {
        let root = tempfile::tempdir().unwrap();
        let gateway = AppGateway::session(root.path().into(), "current").unwrap();
        for _ in 0..64 {
            let mut published_id = None;
            let result = gateway.request_http_with_registration(
                "current",
                spec("http://127.0.0.1/".into()),
                |id| {
                    published_id = Some(id);
                    Err("registration recipient closed".into())
                },
            );
            assert_eq!(result.unwrap_err(), "registration recipient closed");
            assert!(!gateway
                .cancel_http_request("current", published_id.unwrap())
                .unwrap());
        }
    }
}
