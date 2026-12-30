//! Native TCP provider for an opt-in Node adapter. A shared Tokio reactor owns
//! sockets; no JS engine calls occur on an I/O thread.
use cavetto_capability_gateway::{DynamicPermissionEngine, CAP_NET_HTTP};
use cavetto_evidence_store::ExecutionContext;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    io::Result as IoResult,
    net::SocketAddr,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf},
    net::TcpStream,
    runtime::Handle,
    sync::{mpsc, watch},
};
use tokio_rustls::{client::TlsStream, TlsConnector};
mod datagram;
mod tcp;
mod records;
mod upgrade;
use upgrade::Upgrade;
pub(super) mod trace;
mod trust;
mod sessions;
mod client_tickets;
pub(super) mod finished;
pub(super) use tcp::NetworkRef;
#[cfg(target_os = "linux")]
mod explicit_ca;
#[cfg(target_os = "linux")]
mod process;
#[cfg(target_os = "linux")]
mod ipc;
#[cfg(target_os = "linux")]
pub(crate) use process::{ClusterRole, CommandWait, WorkerEntry};
pub const PROCESS_CAPABILITY: &str = "process.exec.fixed";
pub(super) use datagram::scope as udp_scope;
pub const UDP_CAPABILITY: &str = "network.udp.datagram";
pub const TCP_CAPABILITY: &str = "network.tcp.client";
pub(super) const MAX_SOCKETS: usize = 1200;
const MAX_QUEUE: usize = 32;
pub(super) const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;
const MAX_EVENTS: usize = 32768;

#[derive(Default)]
pub struct Wake {
    ready: Mutex<bool>,
    callback: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
    cv: Condvar,
}
impl Wake {
    /// Bind after successful activation, including events queued during startup.
    pub(super) fn attach(&self, wake: impl Fn() + Send + Sync + 'static) {
        let ready = self.ready.lock().expect("Node readiness lock poisoned");
        self.callback
            .set(Box::new(wake))
            .unwrap_or_else(|_| unreachable!("one owner per generation"));
        let pending = *ready;
        drop(ready);
        if pending {
            if let Some(callback) = self.callback.get() {
                callback();
            }
        }
    }

    pub(super) fn take(&self) -> bool {
        std::mem::take(&mut *self.ready.lock().expect("Node readiness lock poisoned"))
    }

    pub fn notify(&self) {
        let mut ready = self.ready.lock().unwrap();
        if !*ready {
            *ready = true;
            self.cv.notify_one();
            let callback = self.callback.get();
            drop(ready);
            if let Some(wake) = callback {
                wake();
            }
        }
    }
    pub fn wait(&self, timeout: Duration) -> bool {
        let mut ready = self
            .cv
            .wait_timeout_while(self.ready.lock().unwrap(), timeout, |v| !*v)
            .unwrap()
            .0;
        let was = *ready;
        *ready = false;
        was
    }
}
// One event-loop reference per live process or worker. Closing the handle
// releases its reference even on generation retirement or failed dispatch.
pub(super) struct TaskReference {
    metrics: Arc<Metrics>,
    active: bool,
}

impl TaskReference {
    pub(super) fn new(metrics: &Arc<Metrics>) -> Self {
        metrics.active_tasks.fetch_add(1, Ordering::Relaxed);
        Self {
            metrics: metrics.clone(),
            active: true,
        }
    }

    pub(super) fn set(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        if active {
            self.metrics.active_tasks.fetch_add(1, Ordering::Relaxed);
        } else {
            self.metrics.active_tasks.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Drop for TaskReference {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[derive(Default)]
pub struct Metrics {
    pub live: AtomicUsize,
    referenced_network: AtomicUsize,
    pub peak: AtomicUsize,
    pub active_timers: AtomicUsize,
    pub referenced_timers: AtomicUsize,
    pub active_tasks: AtomicUsize,
    pub active_files: AtomicUsize,
    pub active_listeners: AtomicUsize,
    pub active_http_requests: AtomicUsize,
    pub peak_files: AtomicUsize,
    pub file_read_bytes: AtomicU64,
    pub file_written_bytes: AtomicU64,
    pub file_input_copied: AtomicU64,
    pub(super) binary: Arc<super::node_binary::BinaryMetrics>,
    pub queued: AtomicUsize,
    pub written: AtomicU64,
    pub read: AtomicU64,
    pub write_copy: AtomicU64,
    pub events: AtomicU64,
    pub waits: AtomicU64,
    pub pump_calls: AtomicU64,
    pub pump_ns: AtomicU64,
    pub accepted_sockets: AtomicU64,
    pub tls_handshakes: AtomicU64,
    pub tls_handshake_ns: AtomicU64,
    pub tls_handshake_max_ns: AtomicU64,
    pub event_overflow: AtomicBool,
    pub aborted: AtomicBool,
    #[cfg(target_os = "linux")]
    pub(super) entry_bootstrap: std::sync::OnceLock<crate::stencil::StencilCacheStats>,
    #[cfg(target_os = "linux")]
    entry_cache_error: std::sync::OnceLock<(&'static str, std::io::ErrorKind)>,
}
impl std::ops::Deref for Metrics {
    type Target = super::node_binary::BinaryMetrics;
    fn deref(&self) -> &Self::Target {
        &self.binary
    }
}
impl Metrics {
    pub fn snapshot(&self) -> Value {
        macro_rules! get {
            ($k:ident) => {
                self.$k.load(Ordering::Relaxed)
            };
        }
        let mut snapshot = json!({"active_sockets":get!(live),"active_timers":get!(active_timers),"referenced_timers":get!(referenced_timers),"active_tasks":get!(active_tasks),"active_files":get!(active_files),"active_listeners":get!(active_listeners),"active_http_requests":get!(active_http_requests),"peak_files":get!(peak_files),"file_read_bytes":get!(file_read_bytes),"file_written_bytes":get!(file_written_bytes),"file_input_copied":get!(file_input_copied),"crypto_input_borrowed":get!(crypto_input_borrowed),"crypto_input_copied":get!(crypto_input_copied),"crypto_key_imported":get!(crypto_key_imported),"crypto_cipher_direct":get!(crypto_cipher_direct),"crypto_inplace_bytes":get!(crypto_inplace_bytes),"crypto_cipher_buffered":get!(crypto_cipher_buffered),"crypto_cipher_buffered_peak":get!(crypto_cipher_buffered_peak),"active_crypto_states":get!(active_crypto_states),"active_crypto_keys":get!(active_crypto_keys),"peak_crypto_keys":get!(peak_crypto_keys),"crypto_pressure_gc":get!(crypto_pressure_gc),"peak_sockets":get!(peak),"queued_bytes":get!(queued),"bytes_written":get!(written),"bytes_read":get!(read),"external_capacity":get!(external_capacity),"external_peak":get!(external_peak),"external_bytes":get!(external_bytes),"external_freed":get!(external_freed),"copied_reads":get!(copied_reads),"write_copy":get!(write_copy),"events":get!(events),"waits":get!(waits),"pump_calls":get!(pump_calls),"pump_ns":get!(pump_ns),"accepted_sockets":get!(accepted_sockets),"tls_handshakes":get!(tls_handshakes),"tls_handshake_ns":get!(tls_handshake_ns),"tls_handshake_max_ns":get!(tls_handshake_max_ns),"event_overflow":get!(event_overflow)});
        snapshot["referenced_network"]=Value::from(get!(referenced_network));
        #[cfg(target_os = "linux")]
        if let Some(stats) = self.entry_bootstrap.get() {
            snapshot["entry_bootstrap"] = json!({
                "hits": stats.hits,
                "compiles": stats.compiles,
                "invalidations": stats.invalidations,
                "last_decodes": stats.last_decodes,
                "last_cache_failures": stats.last_cache_failures,
            });
        }
        #[cfg(target_os = "linux")]
        if let Some((operation, kind)) = self.entry_cache_error.get() {
            snapshot["entry_cache_error"] = json!({
                "operation": operation,
                "kind": format!("{kind:?}"),
            });
        }
        snapshot
    }
}
/// One admission per physical socket, shared across protocol ownership transfer.
/// Only native transport actors hold strong references (request slots use Weak).
pub(super) struct SocketLease {
    reference: NetworkRef,
    trace: AtomicBool,
    tcp: std::sync::OnceLock<socket2::Socket>,
}
impl SocketLease {
    pub(super) fn admit(metrics: &Arc<Metrics>) -> Result<Arc<Self>, String> {
        let previous = metrics
            .live
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                (v < MAX_SOCKETS).then_some(v + 1)
            })
            .map_err(|_| "EMFILE: socket budget")?;
        metrics.peak.fetch_max(previous + 1, Ordering::Relaxed);
        Ok(Arc::new(Self {reference:NetworkRef::new(metrics),trace:AtomicBool::new(false),tcp:Default::default()}))
    }
}
impl Drop for SocketLease {
    fn drop(&mut self) {
        self.reference.metrics.live.fetch_sub(1, Ordering::AcqRel);
    }
}
struct Payload {
    data: Vec<u8>,
    metrics: Arc<Metrics>,
}
impl Drop for Payload {
    fn drop(&mut self) {
        self.metrics
            .queued
            .fetch_sub(self.data.len(), Ordering::Relaxed);
    }
}
mod duplex;
mod http2;
mod websocket;
mod proxy;
enum Command {
    Http2(Value, Option<tokio::sync::OwnedSemaphorePermit>),
    Http2Update(crate::node_hpack::settings::Change),
    Write(u64, Payload),
    Datagram(u64, Payload, Arc<datagram::LocalPeer>),
    Resume,
    Upgrade(Upgrade),
    End(Option<u64>),
    Export {
        length: usize,
        label: String,
        context: Option<Vec<u8>>,
        reply: std::sync::mpsc::SyncSender<Result<Vec<u8>, String>>,
    },
}
struct Timer {
    referenced: bool,
    metrics: Arc<Metrics>,
    cancel: watch::Sender<bool>,
    pending: Arc<AtomicBool>,
    seq: u64,
    repeat: bool,
}
impl Timer {
    fn reference(&mut self, value: bool) {
        if self.referenced != value {
            self.referenced = value;
            if value {
                self.metrics.referenced_timers.fetch_add(1, Ordering::Relaxed);
            } else {
                self.metrics.referenced_timers.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }
}
impl Drop for Timer {
    fn drop(&mut self) { self.reference(false); }
}
struct TimerGuard(Arc<Metrics>);
impl Drop for TimerGuard {
    fn drop(&mut self) {
        self.0.active_timers.fetch_sub(1, Ordering::Relaxed);
    }
}
struct HttpBinding {
    handle: String,
    origin: String,
    permissions: Arc<DynamicPermissionEngine>,
    generation: String,
}
impl Drop for HttpBinding {
    fn drop(&mut self) {
        self.permissions
            .release_generation_handle(&self.handle, &self.generation);
    }
}
struct Socket {
    lease: std::sync::Weak<SocketLease>,
    tx: mpsc::Sender<Command>,
    cancel: watch::Sender<bool>,
    handle: String,
    read_credit: bool,
    http: Option<HttpBinding>,
}
enum Event {
    TlsTrace(String),
    Session(u64, String, Option<String>),
    #[cfg(target_os = "linux")]
    Child(u64, Value),
    #[cfg(target_os = "linux")]
    Cluster(u64, Value, Option<tokio::sync::OwnedSemaphorePermit>, Option<Arc<tokio::net::TcpListener>>),
    Wire(u64, Vec<u8>, tokio::sync::oneshot::Sender<()>),
    Consumed(u64),
    DuplexClosed(u64, String),
    Http2(u64, Value, Option<tokio::sync::OwnedSemaphorePermit>),
    // Listener and socket events have separate queues. Keep the listener
    // alive across the handshake until JS delivery is ordered before close.
    Accepted(u64, Socket, Value, Arc<super::node_server::ListenerGuard>),
    Connected(u64, Value, Option<SocketAddr>),
    WebSocketClose(u64, u16, String),
    Data(u64, Vec<u8>),
    Packet(u64, Vec<u8>, SocketAddr),
    Write(u64, u64),
    End(u64),
    Shutdown(u64, u64),
    Closed(u64, String),
    Timer(u64, u64),
}
#[derive(Clone)]
struct Emitter {
    tx: mpsc::Sender<Event>,
    wake: Arc<Wake>,
    metrics: Arc<Metrics>,
}
impl Emitter {
    fn send(&self, e: Event) {
        match self.tx.try_send(e) {
            Ok(()) => {
                self.metrics.events.fetch_add(1, Ordering::Relaxed);
                self.wake.notify();
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.metrics.event_overflow.store(true, Ordering::Release);
                self.wake.notify();
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {}
        }
    }
}
struct Resource {
    lease: Option<Arc<SocketLease>>,
    id: u64,
    handle: String,
    generation: String,
    permissions: Arc<DynamicPermissionEngine>,
    metrics: Arc<Metrics>,
    emitter: Emitter,
    error: String,
}
impl Drop for Resource {
    fn drop(&mut self) {
        self.permissions
            .release_generation_handle(&self.handle, &self.generation);
        // A close callback can immediately inspect the budget or open a
        // replacement. Release this actor's lease before waking the host.
        drop(self.lease.take());
        self.emitter
            .send(Event::Closed(self.id, std::mem::take(&mut self.error)));
    }
}
trait Incoming: AsyncRead + AsyncWrite + Unpin + Send {
    fn as_any(&self) -> &dyn std::any::Any;
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any + Send>;
}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> Incoming for T {
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any + Send> {
        self
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
impl dyn Incoming {
    /// Export keying material only for the accepted TCP TLS server stream.
    /// The boxed trait object is downcast to the concrete tokio-rustls type so
    /// no other transport can satisfy the request.
    fn export_keying_material(
        &self,
        out: &mut [u8],
        label: &[u8],
        context: Option<&[u8]>,
    ) -> Result<(), rustls::Error> {
        let any = self.as_any();
        match any.downcast_ref::<tokio_rustls::server::TlsStream<trace::Transport<TcpStream>>>() {
            Some(stream) => stream
                .get_ref()
                .1
                .export_keying_material(out, label, context)
                .map(|_| ()),
            None => Err(rustls::Error::General(
                "keying material unavailable for transport".into(),
            )),
        }
    }
}

/// Accepted sockets get their own revocable handles. A graceful listener close
/// stops accepting connections without terminating clients that are draining.
#[derive(Clone)]
pub(super) struct Acceptor {
    emitter: Emitter,
    permissions: Arc<DynamicPermissionEngine>,
    generation: String,
}

impl Acceptor {
    pub(super) async fn serve(
        self,
        guard: Arc<super::node_server::ListenerGuard>,
        id: u64,
        stream: impl AsyncRead + AsyncWrite + Send + Unpin + 'static,
        capability: &str,
        scope: &str,
        lease: Arc<SocketLease>,
        info: Value,
    ) {
        let (cancel, mut rx) = watch::channel(false);
        let signal = cancel.clone();
        let Ok(handle) = self.permissions.register_host_locked_handle(
            capability,
            &self.generation,
            scope,
            if capability == super::node_server::UNIX_LISTEN { "unix.accept" } else { "tcp.accept" },
            Arc::new(move || {
                signal.send_replace(true);
            }),
        ) else {
            // Revocation can race the accept or TLS handshake.
            return;
        };
        let (tx, mut commands) = mpsc::channel(MAX_QUEUE);
        let weak = Arc::downgrade(&lease);
        let mut resource = Resource {
            lease: Some(lease),
            id,
            handle: handle.clone(),
            generation: self.generation,
            permissions: self.permissions,
            metrics: self.emitter.metrics.clone(),
            emitter: self.emitter,
            error: String::new(),
        };
        resource.emitter.send(Event::Accepted(
            id,
            Socket {
                lease: weak,
                tx,
                cancel,
                handle,
                read_credit: false,
                http: None,
            },
            info,
            guard,
        ));
        let result = tokio::select! {
            biased;
            _ = cancelled(&mut rx) => Err("EACCES: accepted socket revoked".into()),
            result = drive_socket(&resource, Stream::Accepted(Box::new(stream)), None, &mut commands, None) => result,
        };
        if let Err(error) = result {
            resource.error = error;
        }
    }
}

enum Stream {
    Accepted(Box<dyn Incoming>),
    Tcp(TcpStream),
    Tls(Box<TlsStream<Box<dyn Incoming>>>),
    #[cfg(target_os = "linux")]
    ExplicitCa(Box<tokio_rustls::client::TlsStream<Box<dyn Incoming>>>, bool),
    Upgraded(Box<hyper_util::rt::TokioIo<hyper::upgrade::Upgraded>>),
}
/// Report only negotiated public metadata and the DER certificates sent on
/// the wire. Never expose the TLS session or signing key to JavaScript.
pub(super) fn describe_tls(info: &mut Value, state: &rustls::CommonState) {
    use base64::{engine::general_purpose::STANDARD, Engine};
    info["protocol"] = json!(match state.protocol_version() {
        Some(rustls::ProtocolVersion::TLSv1_3) => "TLSv1.3",
        Some(rustls::ProtocolVersion::TLSv1_2) => "TLSv1.2",
        _ => "unknown",
    });
    info["alpnProtocol"] = match state.alpn_protocol() {
        Some(bytes) => json!(bytes.iter().map(|byte| char::from(byte & 0x7f)).collect::<String>()),
        None => Value::Bool(false),
    };
    info["resumed"] = json!(state.handshake_kind() == Some(rustls::HandshakeKind::Resumed));
    if let Some(suite) = state.negotiated_cipher_suite() {
        info["cipher"] = json!(suite.suite().as_str());
    }
    if let Some(group) = state.negotiated_key_exchange_group() {
        info["group"] = json!(group.name().as_str());
    }
    if let Some(certs) = state.peer_certificates() {
        info["peer"] = Value::Array(certs.iter().map(|c| Value::String(STANDARD.encode(c))).collect());
    }
}

impl Stream {
    /// Export keying material from the established TLS session. Only the
    /// rustls public API is used; no raw secrets leave the provider.
    fn export_keying_material(
        &self,
        out: &mut [u8],
        label: &[u8],
        context: Option<&[u8]>,
    ) -> Result<(), String> {
        match self {
            Self::Tls(s) => s
                .get_ref()
                .1
                .export_keying_material(out, label, context)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            #[cfg(target_os = "linux")]
            Self::ExplicitCa(s, _) => s
                .get_ref()
                .1
                .export_keying_material(out, label, context)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            Self::Accepted(s) => s
                .as_ref()
                .export_keying_material(out, label, context)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            Self::Tcp(_) | Self::Upgraded(_) => {
                Err("ERR_TLS_INVALID_STATE: not a TLS socket".into())
            }
        }
    }
    fn tls_info(&self) -> Value {
        let mut info = json!({});
        let state: &rustls::CommonState = match self {
            Self::Tcp(_) | Self::Upgraded(_) | Self::Accepted(_) => return Value::Null,
            #[cfg(target_os = "linux")]
            Self::ExplicitCa(s, alias) => {
                let client = s.get_ref().1;
                info["localAlias"] = json!(alias);
                info["selfSignedLeaf"] = json!(explicit_ca::self_signed_leaf(client));
                client
            }
            Self::Tls(s) => s.get_ref().1,
        };
        describe_tls(&mut info, state);
        finished::describe(&mut info);
        info
    }
}
/// Read at most one TLS record chunk from a buffered TLS stream. tokio-rustls
/// 0.26 coalesces several records inside one `poll_read`; copying only the
/// current `poll_fill_buf` chunk keeps the plaintext fragment bound visible to
/// the caller without touching plain or hyper transports.
fn read_one_tls_record<T: tokio::io::AsyncBufRead + Unpin>(
    stream: &mut T,
    cx: &mut Context<'_>,
    b: &mut ReadBuf<'_>,
) -> Poll<IoResult<()>> {
    if b.remaining() == 0 {
        return Poll::Ready(Ok(()));
    }
    let mut pinned = Pin::new(stream);
    match pinned.as_mut().poll_fill_buf(cx) {
        Poll::Pending => Poll::Pending,
        Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
        Poll::Ready(Ok(chunk)) => {
            if chunk.is_empty() {
                return Poll::Ready(Ok(()));
            }
            let n = chunk.len().min(b.remaining());
            b.put_slice(&chunk[..n]);
            pinned.as_mut().consume(n);
            Poll::Ready(Ok(()))
        }
    }
}
impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        b: &mut ReadBuf<'_>,
    ) -> Poll<IoResult<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_read(cx, b),
            Self::Tls(s) => read_one_tls_record(s.as_mut(), cx, b),
            #[cfg(target_os = "linux")]
            Self::ExplicitCa(s, _) => read_one_tls_record(s.as_mut(), cx, b),
            Self::Upgraded(s) => Pin::new(s.as_mut()).poll_read(cx, b),
            Self::Accepted(s) => Pin::new(s.as_mut()).poll_read(cx, b),
        }
    }
}
impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        b: &[u8],
    ) -> Poll<IoResult<usize>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_write(cx, b),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, b),
            #[cfg(target_os = "linux")]
            Self::ExplicitCa(s, _) => Pin::new(s.as_mut()).poll_write(cx, b),
            Self::Upgraded(s) => Pin::new(s.as_mut()).poll_write(cx, b),
            Self::Accepted(s) => Pin::new(s.as_mut()).poll_write(cx, b),
        }
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_flush(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
            #[cfg(target_os = "linux")]
            Self::ExplicitCa(s, _) => Pin::new(s.as_mut()).poll_flush(cx),
            Self::Upgraded(s) => Pin::new(s.as_mut()).poll_flush(cx),
            Self::Accepted(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
            #[cfg(target_os = "linux")]
            Self::ExplicitCa(s, _) => Pin::new(s.as_mut()).poll_shutdown(cx),
            Self::Upgraded(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
            Self::Accepted(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}
async fn handshake(
    tcp: impl Incoming + 'static,
    config: Option<Arc<rustls::ClientConfig>>,
    name: String,
) -> Result<Stream, String> {
    let tcp: Box<dyn Incoming> = Box::new(tcp);
    let config = config.ok_or("TLS host trust root missing")?;
    let name = rustls::pki_types::ServerName::try_from(name).map_err(|e| e.to_string())?;
    let tls = tokio::time::timeout(
        Duration::from_secs(5),
        TlsConnector::from(config).connect(name, tcp),
    )
    .await
    .map_err(|_| "TLS timeout")?
    .map_err(|e| e.to_string())?;
    Ok(Stream::Tls(Box::new(tls)))
}
async fn cancelled(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}
pub(super) fn tls_versions(version: Option<&str>) -> &'static [&'static rustls::SupportedProtocolVersion] {
    const V12: &[&rustls::SupportedProtocolVersion] = &[&rustls::version::TLS12];
    const V13: &[&rustls::SupportedProtocolVersion] = &[&rustls::version::TLS13];
    match version {
        Some("TLSv1.2") => V12,
        Some("TLSv1.3") => V13,
        _ => rustls::DEFAULT_VERSIONS,
    }
}

struct TlsTarget {
    capture: Option<Arc<sessions::Capture>>,
    #[cfg(target_os = "linux")]
    preconfigured: Option<bool>,
    name: String,
    protocols: Vec<Vec<u8>>,
    #[cfg(target_os = "linux")]
    explicit_ca: Option<(Arc<str>, bool, Option<explicit_ca::Alias>)>,
}

async fn run_socket(
    mut resource: Resource,
    bound: Option<Arc<tokio::net::TcpListener>>,
    ws: Option<Value>,
    proxy: Option<proxy::Proxy>,
    settings: Option<crate::node_hpack::settings::Settings>,
    addr: SocketAddr,
    source: Option<std::net::IpAddr>,
    prebound: Option<socket2::Socket>,
    tls: Option<TlsTarget>,
    tls_config: Option<Arc<rustls::ClientConfig>>,
    mut commands: mpsc::Receiver<Command>,
    mut cancel: watch::Receiver<bool>,
) {
    let result = async {
        let dial = async {
            if let Some(socket) = prebound {
                tokio::net::TcpSocket::from_std_stream(socket.into()).connect(addr).await
            } else if let Some(source) = source {
                let socket = if source.is_ipv4() {
                    tokio::net::TcpSocket::new_v4()?
                } else {
                    tokio::net::TcpSocket::new_v6()?
                };
                socket.bind(SocketAddr::new(source, 0))?;
                socket.connect(addr).await
            } else {
                TcpStream::connect(addr).await
            }
        };
        let tcp = tokio::time::timeout(Duration::from_secs(5), dial)
            .await
            .map_err(|_| "TCP timeout")?
            .map_err(|e| e.to_string())?;
        drop(bound);
        if settings.is_none() && ws.is_none() && proxy.is_none() {
            if let Some(lease) = &resource.lease { lease.attach(&tcp); }
        }
        tcp.set_nodelay(true).map_err(|e| e.to_string())?;
        let local = tcp.local_addr().map_err(|e| e.to_string())?;
        let transport = if let Some(proxy) = proxy {
            proxy.open(Stream::Tcp(tcp), tls_config.clone(), tls.is_some()).await?
        } else {
            Stream::Tcp(tcp)
        };
        let capture = tls.as_ref().and_then(|target| target.capture.clone());
        let stream = match tls {
            #[cfg(target_os = "linux")]
            Some(TlsTarget { name, preconfigured: Some(aliased), .. }) => {
                let stream = handshake(trace::Transport::outgoing(transport, &resource), tls_config, name).await?;
                let Stream::Tls(tls) = stream else { return Err("EIO: expected TLS".into()) };
                Stream::ExplicitCa(tls, aliased)
            }
            #[cfg(target_os = "linux")]
            Some(TlsTarget { name, protocols, explicit_ca: Some((ca, direct, alias)), .. }) => {
                explicit_ca::connect(trace::Transport::outgoing(transport, &resource), &name, &ca, direct, alias, protocols).await?
            }
            Some(target) => {
                let mut cfg = tls_config.clone();
                if !target.protocols.is_empty() {
                    if let Some(cfg) = &mut cfg {
                        Arc::make_mut(cfg).alpn_protocols = target.protocols;
                    }
                }
                handshake(trace::Transport::outgoing(transport, &resource), cfg, target.name).await?
            }
            None => transport,
        };
        if let Some(options) = ws {
            return websocket::drive(&resource, stream, options, &mut commands).await;
        }
        if let Some(settings) = settings {
            return http2::drive(resource.id, &resource.emitter, stream, &mut commands, settings)
                .await
                .map_err(|error| error.to_string());
        }
        drive_socket(&resource, stream, Some(local), &mut commands, capture).await
    };
    let result = tokio::select! {biased;_=cancelled(&mut cancel)=>Err("EACCES: capability revoked or closed".into()),r=result=>r};
    if let Err(e) = result {
        resource.error = e;
    }
}
async fn shutdown_writer(
    writer: &mut (impl AsyncWrite + Unpin),
    deadline: Duration,
) -> IoResult<()> {
    tokio::time::timeout(deadline, writer.shutdown())
        .await
        .map_err(|_| std::io::ErrorKind::TimedOut)?
}

async fn drive_socket(
    resource: &Resource,
    stream: Stream,
    local: Option<SocketAddr>,
    commands: &mut mpsc::Receiver<Command>,
    capture: Option<Arc<sessions::Capture>>,
) -> Result<(), String> {
    let id = resource.id;
    if let Some(capture) = capture {
        capture.connected(stream.tls_info(), local);
    } else if !matches!(stream, Stream::Accepted(_)) {
        resource
            .emitter
            .send(Event::Connected(id, stream.tls_info(), local));
    }
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut capacity = 4096usize;
    let mut resume = false;
    let mut eof = false;
    let mut ending = false;
    let mut on_shutdown = None;
    let mut ended = false;
    let mut pending: VecDeque<(u64, Payload, usize)> = VecDeque::new();
    let mut completed = vec![];
    let mut flush_needed = false;
    let mut upgrade: Option<Upgrade> = None;
    enum Written {
        Bytes(usize),
        Flushed,
    }
    loop {
        if pending.is_empty() && !flush_needed {
            if let Some(upgrade) = upgrade.take() {
                let (stream,info) = finished::scope(upgrade.apply(reader.unsplit(writer), resource)).await?;
                (reader, writer) = tokio::io::split(stream);
                resource.emitter.send(Event::Connected(id, info, local));
            }
            if ending && !ended {
                shutdown_writer(&mut writer, Duration::from_secs(5))
                    .await
                    .map_err(|err| match err.kind() {
                        std::io::ErrorKind::TimedOut => "ETIMEDOUT: socket shutdown",
                        _ => "EIO: socket shutdown failed",
                    })?;
                ended = true;
                if let Some(cb) = on_shutdown.take() {
                    resource.emitter.send(Event::Shutdown(id, cb));
                }
                if eof {
                    return Ok(());
                }
            }
        }
        let reading = resume && !eof && upgrade.is_none();
        let mut data = if reading {
            vec![0; capacity]
        } else {
            Vec::new()
        };
        let writing = !pending.is_empty() || flush_needed;
        tokio::select! {biased;
         cmd=commands.recv(),if pending.len()<MAX_QUEUE&&upgrade.is_none()=>match cmd{
          None=>return Ok::<(),String>(()),
          Some(Command::Resume)=>resume=true,
          Some(Command::Write(cb,p))=>{if ending{return Err("write after end".into())}if p.data.is_empty(){resource.emitter.send(Event::Write(id,cb))}else{pending.push_back((cb,p,0));}}
          Some(Command::Upgrade(next))=>{upgrade=Some(next);resume=false;}
          Some(Command::Http2(..) | Command::Http2Update(_))=>return Err("expected HTTP/2 connection".into()),
          Some(Command::Datagram(..))=>return Err("expected datagram socket".into()),
          Some(Command::End(cb))=>{ending=true;on_shutdown=cb}
          Some(Command::Export{length,label,context,reply})=>{
           // Recombine the split halves only for this command, then split
           // them back so the reactor keeps its single-owner invariant.
           let stream=reader.unsplit(writer);
           let mut out=vec![0u8;length];
           let result=stream.export_keying_material(&mut out,label.as_bytes(),context.as_deref());
           (reader,writer)=tokio::io::split(stream);
           let _=reply.try_send(result.map(|_|out));
          }
         },
         result=async {if let Some((_,p,offset))=pending.front(){writer.write(&p.data[*offset..]).await.map(Written::Bytes)}else{writer.flush().await.map(|_|Written::Flushed)}},if writing=>match result{
          Ok(Written::Bytes(0))=>return Err("socket write returned zero".into()),
          Ok(Written::Bytes(n))=>{resource.metrics.written.fetch_add(n as u64,Ordering::Relaxed);let (cb,p,off)=pending.front_mut().unwrap();*off+=n;if *off==p.data.len(){completed.push(*cb);pending.pop_front();}flush_needed=true}
          Ok(Written::Flushed)=>{flush_needed=false;for cb in completed.drain(..){resource.emitter.send(Event::Write(id,cb));}}
          Err(e)=>return Err(e.to_string()),
         },
         n=reader.read(&mut data),if reading=>match n{
          Ok(0)=>{eof=true;resource.emitter.send(Event::End(id));if ended{return Ok(())}},
          Ok(n)=>{data.truncate(n);resource.metrics.read.fetch_add(n as u64,Ordering::Relaxed);resource.emitter.send(Event::Data(id,data));resume=false;if n==capacity{capacity=(capacity*2).min(65536)}else if n<capacity/4{capacity=(capacity/2).max(1024)}},
          Err(e) if e.kind()==std::io::ErrorKind::ConnectionReset=>return Err("read ECONNRESET".into()),
          Err(e)=>return Err(e.to_string()),
         }
        }
    }
}
async fn run_upgrade(
    mut resource: Resource,
    upgrade: hyper::upgrade::OnUpgrade,
    mut commands: mpsc::Receiver<Command>,
    mut cancel: watch::Receiver<bool>,
    mut parent: watch::Receiver<bool>,
) {
    let result = async {
        let stream = tokio::time::timeout(Duration::from_secs(5), upgrade)
            .await
            .map_err(|_| "upgrade timeout")?
            .map_err(|e| e.to_string())?;
        drive_socket(
            &resource,
            Stream::Upgraded(Box::new(hyper_util::rt::TokioIo::new(stream))),
            None,
            &mut commands,
            None,
        )
        .await
    };
    let result = tokio::select! {biased;_=cancelled(&mut cancel)=>Err("EACCES: upgraded socket revoked".into()),_=cancelled(&mut parent)=>Err("EACCES: listener closed".into()),r=result=>r};
    if let Err(e) = result {
        resource.error = e;
    }
}
pub struct NodeIo {
    h2_limit: Arc<tokio::sync::Semaphore>,
    pub(super) runtime: Handle,
    permissions: Arc<DynamicPermissionEngine>,
    ctx: ExecutionContext,
    endpoint: Option<SocketAddr>,
    host_trust: trust::Trust,
    sessions: sessions::Registry,
    default_trust: Option<trust::Trust>,
    #[cfg(target_os = "linux")]
    direct_identity: bool,
    #[cfg(target_os = "linux")]
    local_aliases: std::collections::BTreeMap<String, explicit_ca::Alias>,
    pub wake: Arc<Wake>,
    pub metrics: Arc<Metrics>,
    emitter: Emitter,
    rx: mpsc::Receiver<Event>,
    duplex: HashMap<u64, duplex::Session>,
    sockets: HashMap<u64, Socket>,
    udp_id: Option<u64>,
    fixed_udp: std::sync::Weak<tokio::net::UdpSocket>,
    local_udp: HashMap<u64, Arc<datagram::LocalPeer>>,
    #[cfg(target_os = "linux")]
    process_slots: Arc<tokio::sync::Semaphore>,
    #[cfg(target_os = "linux")]
    children: HashMap<u64, process::Running>,
    #[cfg(target_os = "linux")]
    channels: HashMap<u64, ipc::Channel>,
    timers: HashMap<u64, Timer>,
    next: u64,
    timer_seq: u64,
    read_data: HashMap<u64, Vec<u8>>,
}
impl NodeIo {
    fn trust(&self, explicit: Option<&str>) -> &trust::Trust {
        if explicit.is_some() { &self.host_trust }
        else { self.default_trust.as_ref().unwrap_or(&self.host_trust) }
    }

    pub fn new(
        runtime: Handle,
        permissions: Arc<DynamicPermissionEngine>,
        ctx: ExecutionContext,
        endpoint: Option<SocketAddr>,
        ca: &str,
        #[cfg(target_os = "linux")] local_identity: Option<&str>,
        #[cfg(target_os = "linux")] aliases: std::collections::BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let wake = Arc::new(Wake::default());
        let metrics = Arc::new(Metrics::default());
        let (tx, rx) = mpsc::channel(MAX_EVENTS);
        let emitter = Emitter {
            tx,
            wake: wake.clone(),
            metrics: metrics.clone(),
        };
        Ok(Self {
            runtime,
            permissions,
            ctx,
            endpoint,
            host_trust: trust::Trust::new(ca)?,
            sessions: sessions::Registry::default(),
            default_trust: None,
            #[cfg(target_os = "linux")]
            local_aliases: explicit_ca::aliases(local_identity, aliases).map_err(|e| e.to_string())?,
            #[cfg(target_os = "linux")]
            direct_identity: !ca.is_empty() && local_identity.is_some_and(|cert| cert.trim() == ca.trim()),
            wake,
            metrics,
            emitter,
            rx,
            duplex: HashMap::new(),
            sockets: HashMap::new(),
            h2_limit: Arc::new(tokio::sync::Semaphore::new(16)),
            udp_id: None,
            fixed_udp: std::sync::Weak::new(),
            local_udp: HashMap::new(),
            #[cfg(target_os = "linux")]
            process_slots: Arc::new(tokio::sync::Semaphore::new(process::MAX_CHILDREN)),
            #[cfg(target_os = "linux")]
            children: HashMap::new(),
            #[cfg(target_os = "linux")]
            channels: HashMap::new(),
            timers: HashMap::new(),
            next: 1,
            timer_seq: 1,
            read_data: HashMap::new(),
        })
    }
    fn valid(&self, id: u64) -> Option<&Socket> {
        self.sockets
            .get(&id)
            .filter(|s| !*s.cancel.borrow() && self.permissions.is_handle_active(&s.handle))
    }
    pub fn h2_update(&self, id: u64, change: crate::node_hpack::settings::Change) -> Result<(), String> {
        self.send_h2(id, Command::Http2Update(change))
    }

    pub fn h2_request(&self, id: u64, request: &Value) -> Result<(), String> {
        if request.to_string().len() > 384 * 1024 {
            return Err("EFBIG: HTTP/2 request exceeds budget".into());
        }
        // A deferred upload finishes an admitted stream and cannot open a new one.
        let permit = if request["finish"] == true {
            None
        } else {
            Some(self.h2_limit.clone().try_acquire_owned()
                .map_err(|_| "ENOBUFS: HTTP/2 stream budget")?)
        };
        self.send_h2(id, Command::Http2(request.clone(), permit))
    }

    fn send_h2(&self, id: u64, command: Command) -> Result<(), String> {
        let tx = if let Some(session) = self.duplex.get(&id) {
            session.client.as_ref().ok_or("EINVAL: not a client")?
        } else {
            &self.valid(id).ok_or("EACCES: HTTP/2 session unavailable")?.tx
        };
        tx.try_send(command)
            .map_err(|_| "ENOBUFS: HTTP/2 session unavailable".into())
    }

    // The same loopback-only source restriction applies to interface probes
    // and live dials. No outbound connection is made by this probe.
    pub(super) fn can_bind_loopback(&self, address:&str) -> Result<bool,String> {
        let source = address.parse::<std::net::IpAddr>().map_err(|_|"EINVAL: localAddress")?;
        let scope = self.endpoint.filter(|peer| peer.port()==0 && peer.ip().is_loopback()
            && source.is_loopback() && source.is_ipv4()==peer.is_ipv4())
            .ok_or("EACCES: loopback binding not authorized")?;
        if !self.permissions.evaluate(&self.ctx,TCP_CAPABILITY,Some(&scope.to_string()),None,false).allowed {
            return Err("EACCES: TCP grant revoked".into());
        }
        let endpoint=SocketAddr::new(source,0);
        let socket=socket2::Socket::new(socket2::Domain::for_address(endpoint),socket2::Type::STREAM,
            Some(socket2::Protocol::TCP)).map_err(|_|"EIO: socket unavailable")?;
        Ok(socket.bind(&endpoint.into()).is_ok())
    }

    fn authorize_peer(
        &self,
        addr: SocketAddr,
        server: &super::node_server::NodeServer,
    ) -> Result<(String, Option<Arc<tokio::net::TcpListener>>), String> {
        let (ip, port) = (addr.ip(), addr.port());
        let endpoint = self.endpoint.ok_or("EACCES: endpoint not granted")?;
        let paired = server.paired_ipv6(addr);
        let bound = if endpoint.port() == 0 && ip.is_loopback() && (ip == endpoint.ip() || paired) {
            Some(
                server
                    .own_listener(addr)
                    .or_else(|| {
                        #[cfg(target_os="linux")]
                        for (id,channel) in &self.channels {
                            if *id != 0 && !self.child_active(*id) { continue; }
                            if let Some(listener) = &channel.listener {
                                if listener.local_addr().ok()==Some(addr) {return Some(listener.clone());}
                            }
                        }
                        None
                    })
                    .ok_or("EACCES: not an owned listener")?,
            )
        } else if endpoint == addr && port != 0 {
            None
        } else {
            return Err("EACCES: endpoint not granted".into());
        };
        let scope = if paired { "[::1]:0".to_owned() } else { endpoint.to_string() };
        if !self
            .permissions
            .evaluate(&self.ctx, TCP_CAPABILITY, Some(&scope), None, false)
            .allowed
        {
            return Err("EACCES: endpoint not granted".into());
        }
        Ok((scope, bound))
    }

    pub fn connect(
        &mut self,
        host: &str,
        port: u16,
        tls: Option<String>,
        http2: bool,
        ca: Option<&str>,
        local_address: Option<&str>,
        allow_local_alias: bool,
        ws: Option<Value>,
        proxy: Option<&Value>,
        prebound: Option<socket2::Socket>,
        server: &super::node_server::NodeServer,
        protocols: Vec<Vec<u8>>,
        trace: bool,
        capture_session: bool,
        offered: Option<String>,
        version: Option<&str>,
        h2_options: &Value,
    ) -> Result<u64, String> {
        if self.metrics.event_overflow.load(Ordering::Acquire) {
            return Err("ENOBUFS: event queue exhausted".into());
        }
        let ip = host
            .parse()
            .map_err(|_| "ENOTSUP: DNS provider not installed")?;
        let addr = SocketAddr::new(ip, port);
        let (scope, bound) = self.authorize_peer(addr, server)?;
        let settings = http2.then(|| crate::node_hpack::settings::Settings::decode(h2_options, false)).transpose()?;
        if prebound.is_some() && (bound.is_none() || local_address.is_some() || proxy.is_some()) {
            return Err("EACCES: bound source requires an owned listener".into());
        }
        let mut proxy = proxy.map(proxy::Proxy::parse).transpose()?;
        if let Some(proxy) = &mut proxy {
            if http2 || ws.is_some() { return Err("EINVAL: unsupported proxy transport".into()); }
            let (target_scope, listener) = self.authorize_peer(proxy.target, server)?;
            if target_scope != scope { return Err("EACCES: proxy scope mismatch".into()); }
            proxy.listener = listener;
        }
        // An explicit source can only select a loopback address when the
        // destination is an owned listener. It never expands the peer grant.
        let source = local_address.map(|value| value.parse::<std::net::IpAddr>())
            .transpose().map_err(|_| "EINVAL: invalid localAddress")?;
        if let Some(local) = source {
            if bound.is_none() || !local.is_loopback() || local.is_ipv4() != ip.is_ipv4() {
                return Err("EACCES: source address not authorized".into());
            }
        }
        if self.sockets.len() >= MAX_SOCKETS {
            return Err("EMFILE: socket budget".into());
        }
        let trust = self.trust(ca);
        if let Some(pem) = ca {
            if tls.is_none() || http2 || pem.trim().is_empty() || pem.trim() != trust.bundle.trim() {
                return Err("EACCES: requested TLS trust roots do not match host configuration".into());
            }
        }
        let mut tls = tls.map(|name| TlsTarget {
            capture: None,
            #[cfg(target_os = "linux")]
            preconfigured: None,
            protocols: if http2 { Vec::new() } else { protocols },
            #[cfg(target_os = "linux")]
            // On Linux the supplied host trust bundle also applies when the
            // caller uses the default CA option. rustls validates DNS and IP
            // identities, including legacy certificates without SANs.
            explicit_ca: (!http2 && !trust.bundle.is_empty() && (ca.is_some() || bound.is_some()))
                .then(|| {
                    let alias = if bound.is_some() && allow_local_alias && !self.direct_identity {
                        self.local_aliases.get(&name.to_ascii_lowercase()).cloned()
                    } else {
                        None
                    };
                    (trust.bundle.clone(), bound.is_some() && self.direct_identity, alias)
                }),
            name,
        });
        let mut tls_config = trust.config.clone();
        // Bind sessions to the already-authorized destination, trust policy,
        // name and ALPN. Never use a handle as a connection or CA grant.
        let mut binding = None;
        if let Some(target) = &mut tls {
            if capture_session && !http2 && ws.is_none() && proxy.is_none() {
                use sha2::Digest;
                let mut mode = (false, false, false);
                #[cfg(target_os = "linux")]
                if let Some((ca, direct, alias)) = target.explicit_ca.take() {
                    mode = (true, direct, alias.is_some());
                    target.preconfigured = Some(alias.is_some());
                    let connector = explicit_ca::connector(&ca, direct, alias,
                        target.protocols.clone(), version)?;
                    tls_config = Some(connector.config().clone());
                }
                binding = Some(json!([scope, addr, target.name, target.protocols, mode,
                    allow_local_alias, version, sha2::Sha256::digest(trust.bundle.as_bytes()).as_slice()]).to_string());
            }
        }
        let (id,resource,commands,rx)=self.outbound(TCP_CAPABILITY,&scope,"tcp")?;
        if let (Some(binding), Some(target), Some(base)) =
            (binding, &mut tls, tls_config.clone())
        {
            let (config, capture) = self.sessions.prepare(
                binding, offered, base, id, resource.emitter.clone())?;
            target.capture = Some(capture);
            tls_config = Some(config);
        }
        if http2 {
            if let Some(config) = &mut tls_config {
                Arc::make_mut(config).alpn_protocols = vec![b"h2".to_vec()];
            }
        }
        if let Some(lease) = &resource.lease {
            lease.trace.store(trace, Ordering::Relaxed);
        }
        let observe_tickets = tls.as_ref().is_some_and(|target| target.capture.is_some());
        self.runtime.spawn(client_tickets::scope(observe_tickets, finished::scope(run_socket(
            resource, bound, ws, proxy, settings, addr, source, prebound, tls, tls_config, commands, rx,
        ))));
        Ok(id)
    }
    fn outbound(&mut self, capability:&str, scope:&str, kind:&str)
        ->Result<(u64, Resource, mpsc::Receiver<Command>, watch::Receiver<bool>), String> {
        let lease = SocketLease::admit(&self.metrics)?;
        let (cancel, rx) = watch::channel(false);
        let c = cancel.clone();
        let handle = self
            .permissions
            .register_host_locked_handle(
                capability,
                &self.ctx.generation_id,
                scope,
                kind,
                Arc::new(move || {
                    c.send_replace(true);
                }),
            )
            .map_err(|error| error.to_string())?;
        let id = self.next;
        self.next += 1;
        let (tx, commands) = mpsc::channel(MAX_QUEUE);
        let weak = Arc::downgrade(&lease);
        let resource = Resource {
            lease: Some(lease),
            id,
            handle: handle.clone(),
            generation: self.ctx.generation_id.clone(),
            permissions: self.permissions.clone(),
            metrics: self.metrics.clone(),
            emitter: self.emitter.clone(),
            error: String::new(),
        };
        self.sockets.insert(
            id,
            Socket {
                lease: weak,
                tx,
                cancel,
                handle,
                read_credit: false,
                http: None,
            },
        );
        Ok((id,resource,commands,rx))
    }

    #[cfg(target_os="linux")]
    pub(super) fn connect_unix(&mut self,path:&str,pin:Arc<super::node_server::unix::Pin>,source:Option<super::node_server::unix::Reservation>,tls:Option<String>,ca:Option<&str>)->Result<u64,String>{
        if self.sockets.len()>=MAX_SOCKETS || self.metrics.event_overflow.load(Ordering::Acquire) {
            return Err("ENOBUFS: Unix socket budget".into());
        }
        let trust = self.trust(ca);
        if tls.is_some() && (trust.bundle.is_empty() || ca.is_some_and(|pem|pem.trim()!=trust.bundle.trim())) {
            return Err("EACCES: Unix TLS requires host-approved trust roots".into());
        }
        let roots=trust.bundle.clone();
        let (id,mut resource,mut commands,mut cancel)=self.outbound(super::node_server::UNIX_LISTEN,path,"unix.connect")?;
        let direct=self.direct_identity;
        self.runtime.spawn(async move {
            let (socket,owner)=match source {
                Some(bound)=>(Some(bound.socket),Some(bound.source)),
                None=>(None,None),
            };
            let work=async {
                // Keep the source binding and destination pin until the OS has connected.
                let name=pin.target();
                let dial=async {
                    match socket {
                        Some(s)=>s.connect(name).await,
                        None=>tokio::net::UnixStream::connect(name).await,
                    }
                };
                let socket=tokio::time::timeout(Duration::from_secs(5),dial)
                    .await.map_err(|_|"Unix socket timeout")?.map_err(|e|e.to_string())?;
                drop(pin);
                let stream=if let Some(name)=tls {
                    explicit_ca::connect(socket,&name,&roots,direct,None,Vec::new()).await?
                }else{
                    resource.emitter.send(Event::Connected(id, Value::Null, None));
                    Stream::Accepted(Box::new(socket))
                };
                drive_socket(&resource,stream,None,&mut commands,None).await
            };
            let result=tokio::select! {
                biased;
                _=cancelled(&mut cancel)=>Err("EACCES: Unix socket revoked".into()),
                _=async {if let Some(src)=&owner {src.cancelled().await}}, if owner.is_some()=>Err("EACCES: Unix source revoked".into()),
                result=finished::scope(work)=>result,
            };
            if let Err(message)=result{resource.error=message}
            drop(resource);
        });
        Ok(id)
    }

    pub(super) fn acceptor(&self) -> Acceptor {
        Acceptor {
            emitter: self.emitter.clone(),
            permissions: self.permissions.clone(),
            generation: self.ctx.generation_id.clone(),
        }
    }
    pub fn contains(&self, id: u64) -> bool {
        self.sockets.contains_key(&id)
    }
    pub fn adopt_upgrade(
        &mut self,
        id: u64,
        upgrade: hyper::upgrade::OnUpgrade,
        scope: String,
        parent: watch::Receiver<bool>,
        lease: Arc<SocketLease>,
    ) -> Result<(), String> {
        if self.sockets.contains_key(&id)
            || self.metrics.event_overflow.load(Ordering::Acquire)
            || *parent.borrow()
        {
            return Err("EACCES: upgrade unavailable".into());
        }
        let (cancel, rx) = watch::channel(false);
        let signal = cancel.clone();
        let handle = self
            .permissions
            .register_host_locked_handle(
                super::node_server::LISTEN_CAPABILITY,
                &self.ctx.generation_id,
                &scope,
                "http.upgrade",
                Arc::new(move || {
                    signal.send_replace(true);
                }),
            )
            .map_err(|error| error.to_string())?;
        let (tx, commands) = mpsc::channel(MAX_QUEUE);
        let weak = Arc::downgrade(&lease);
        let resource = Resource {
            lease: Some(lease),
            id,
            handle: handle.clone(),
            generation: self.ctx.generation_id.clone(),
            permissions: self.permissions.clone(),
            metrics: self.metrics.clone(),
            emitter: self.emitter.clone(),
            error: String::new(),
        };
        self.sockets.insert(
            id,
            Socket {
                lease: weak,
                tx,
                cancel,
                handle,
                read_credit: false,
                http: None,
            },
        );
        self.runtime
            .spawn(run_upgrade(resource, upgrade, commands, rx, parent));
        Ok(())
    }
    pub fn bind_http(&mut self, id: u64, host: &str, origin: &str) -> Result<(), String> {
        let socket = self.valid(id).ok_or("EACCES: socket unavailable")?;
        if socket.http.is_some() {
            return if self.http_origin(id)?.eq_ignore_ascii_case(origin) {
                Ok(())
            } else {
                Err("EACCES: HTTP origin already bound".into())
            };
        }
        let cancel = socket.cancel.clone();
        let handle = self
            .permissions
            .register_host_locked_handle(
                CAP_NET_HTTP,
                &self.ctx.generation_id,
                host,
                "network.http",
                Arc::new(move || {
                    cancel.send_replace(true);
                }),
            )
            .map_err(|_| "EACCES: HTTP authorization unavailable")?;
        let socket = self.sockets.get_mut(&id).ok_or("EACCES: socket unavailable")?;
        socket.http = Some(HttpBinding {
            handle,
            origin: origin.to_owned(),
            permissions: self.permissions.clone(),
            generation: self.ctx.generation_id.clone(),
        });
        Ok(())
    }

    pub fn http_origin(&self, id: u64) -> Result<&str, String> {
        let socket = self
            .valid(id)
            .ok_or("EACCES: socket unavailable")?;
        let binding = socket
            .http
            .as_ref()
            .ok_or("EACCES: HTTP binding unavailable")?;
        if !self.permissions.is_handle_active(&binding.handle) {
            return Err("EACCES: HTTP binding revoked".into());
        }
        Ok(binding.origin.as_str())
    }

    pub fn write(&self, id: u64, cb: u64, bytes: &[u8]) -> bool {
        if let Some(session) = self.duplex.get(&id) {
            return session.feed(bytes);
        }
        self.write_to(id, cb, bytes, None)
    }
    pub(super) fn write_to(&self, id: u64, cb: u64, bytes: &[u8], port: Option<u16>) -> bool {
        // Hold the receiver open until send_to completes. An application
        // cannot redirect a queued write by closing and reusing a port.
        let peer = match (self.local_udp.contains_key(&id), port) {
            (true, Some(port)) => {
                // Equal ephemeral ports can exist in both address families.
                let Some(source) = self.local_udp.get(&id).and_then(|s| s.socket.local_addr().ok()) else {
                    return false;
                };
                let Some((_, socket)) = self.local_udp.iter().find(|(other, socket)| {
                    socket.socket.local_addr().is_ok_and(|a| a.port() == port && a.ip() == source.ip())
                        && self.valid(**other).is_some()
                }) else { return false };
                Some(socket.clone())
            }
            (false, None) => None,
            _ => return false,
        };
        if bytes.len() > 1024 * 1024
            || ((self.udp_id == Some(id) || peer.is_some()) && bytes.len() > datagram::MAX_PAYLOAD)
        {
            return false;
        }
        let Some(s) = self.valid(id) else {
            return false;
        };
        let n = bytes.len();
        if self
            .metrics
            .queued
            .try_update(Ordering::AcqRel, Ordering::Relaxed, |v| {
                v.checked_add(n).filter(|&x| x <= MAX_QUEUED_BYTES)
            })
            .is_err()
        {
            return false;
        }
        self.metrics
            .write_copy
            .fetch_add(n as u64, Ordering::Relaxed);
        let payload = Payload { data: bytes.to_vec(), metrics: self.metrics.clone() };
        s.tx.try_send(match peer {
            Some(dest) => Command::Datagram(cb, payload, dest),
            None => Command::Write(cb, payload),
        }).is_ok()
    }
    /// Synchronous keying-material export on a caller-authorized live TLS
    /// socket. Bounded by the caller's length and a short reply timeout; the
    /// async reactor is never blocked.
    pub fn export_keying_material(
        &self,
        id: u64,
        length: usize,
        label: &str,
        context: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        const MAX_LENGTH: usize = 1024 * 1024;
        const MAX_LABEL: usize = 249;
        const MAX_CONTEXT: usize = 65535;
        if length == 0 || length > MAX_LENGTH {
            return Err("ERR_OUT_OF_RANGE: keying material length".into());
        }
        if label.len() > MAX_LABEL {
            return Err("ERR_OUT_OF_RANGE: keying material label".into());
        }
        if context.as_ref().is_some_and(|v| v.len() > MAX_CONTEXT) {
            return Err("ERR_OUT_OF_RANGE: keying material context".into());
        }
        let socket = self
            .valid(id)
            .ok_or("ERR_TLS_INVALID_STATE: socket unavailable")?;
        let (reply, response) = std::sync::mpsc::sync_channel(1);
        socket
            .tx
            .try_send(Command::Export {
                length,
                label: label.to_owned(),
                context,
                reply,
            })
            .map_err(|_| "ERR_TLS_INVALID_STATE: socket busy".to_string())?;
        response
            .recv_timeout(Duration::from_millis(250))
            .map_err(|_| "ERR_TLS_INVALID_STATE: keying material timeout".to_string())?
    }
    pub fn upgrade_client(&mut self, id: u64, name: &str, protocols: Vec<Vec<u8>>) -> bool {
        if self.valid(id).is_none() {
            return false;
        }
        // ALPN belongs to this handshake, never to the shared trust store.
        let trust = self.default_trust.as_ref().unwrap_or(&self.host_trust);
        let mut config = trust.config.clone();
        if !protocols.is_empty() {
            if let Some(cfg) = &mut config {
                Arc::make_mut(cfg).alpn_protocols = protocols;
            }
        }
        let socket = self.sockets.get_mut(&id).unwrap();
        let cmd = Command::Upgrade(Upgrade::Client(name.into(), config));
        if socket.tx.try_send(cmd).is_err() {
            return false;
        }
        socket.read_credit = false;
        true
    }
    pub fn command(&mut self, id: u64, op: &str, name: &str) -> bool {
        if op == "close" {
            self.local_udp.remove(&id);
            if let Some(s) = self.sockets.remove(&id) {
                s.cancel.send_replace(true);
            }
            self.read_data.remove(&id);
            return true;
        }
        if self.valid(id).is_none() {
            return false;
        }
        let s = self.sockets.get_mut(&id).unwrap();
        if op == "tls_trace" {
            let Some(lease) = s.lease.upgrade() else {return false};
            lease.trace.store(true, Ordering::Relaxed);
            return true;
        }
        if op == "resume" {
            if s.read_credit || self.read_data.contains_key(&id) {
                return true;
            }
            if s.tx.try_send(Command::Resume).is_ok() {
                s.read_credit = true;
                return true;
            }
            return false;
        }
        let cmd = match op {
            "end" => Command::End(name.parse().ok()),
            _ => return false,
        };
        s.tx.try_send(cmd).is_ok()
    }
    pub fn timer(&mut self, id: u64, ms: u64, repeat: bool) -> bool {
        if self.metrics.event_overflow.load(Ordering::Acquire)
            || self.metrics.active_timers.load(Ordering::Acquire) >= 16384
            || (self.timers.len() >= 16384 && !self.timers.contains_key(&id))
        {
            return false;
        }
        self.clear_timer(id);
        let (t, mut c) = watch::channel(false);
        let seq = self.timer_seq;
        self.timer_seq += 1;
        let pending = Arc::new(AtomicBool::new(false));
        self.metrics.referenced_timers.fetch_add(1, Ordering::Relaxed);
        self.timers.insert(
            id,
            Timer {
                referenced: true,
                metrics: self.metrics.clone(),
                cancel: t,
                pending: pending.clone(),
                seq,
                repeat,
            },
        );
        // Immediate callbacks enter the next host poll in insertion order. No
        // clock tick or background task is needed, and clear still checks seq.
        if ms == 0 && !repeat {
            self.emitter.send(Event::Timer(id, seq));
            return true;
        }
        let emitter = self.emitter.clone();
        self.metrics.active_timers.fetch_add(1, Ordering::Relaxed);
        let guard = TimerGuard(self.metrics.clone());
        self.runtime.spawn(async move{let _guard=guard;loop{tokio::select!{biased;_=cancelled(&mut c)=>break,_=tokio::time::sleep(Duration::from_millis(ms.max(1)))=>{if !pending.swap(true,Ordering::AcqRel){emitter.send(Event::Timer(id,seq));}if !repeat{break}}}}});
        true
    }
    pub fn reference_timer(&mut self, id: u64, value: bool) {
        if let Some(timer) = self.timers.get_mut(&id) {
            timer.reference(value);
        }
    }
    pub fn clear_timer(&mut self, id: u64) {
        if let Some(t) = self.timers.remove(&id) {
            t.cancel.send_replace(true);
        }
    }
    pub fn drain(&mut self) -> Result<Vec<Value>, String> {
        if self.metrics.event_overflow.load(Ordering::Acquire) {
            // Completion delivery can no longer be guaranteed; fail closed.
            for (_, s) in self.sockets.drain() {
                s.cancel.send_replace(true);
            }
            for (_, t) in self.timers.drain() {
                t.cancel.send_replace(true);
            }
            self.duplex.clear();
            self.read_data.clear();
            self.rx.close();
            self.permissions
                .teardown_generation(&self.ctx.generation_id);
            return Err("ENOBUFS: event queue exhausted; generation I/O cancelled".into());
        }
        let mut out = vec![];
        for _ in 0..8192 {
            let Ok(e) = self.rx.try_recv() else { break };
            match e {
                #[cfg(target_os = "linux")]
                Event::Cluster(id, packet, _permit, listener) => {
                    if let (Some(channel), Some(socket))=(self.channels.get_mut(&id),listener) {
                        channel.listener=Some(socket);
                    }
                    if packet[0]=="peer" {continue;}
                    if packet[0] == "closed" {
                        self.channels.remove(&id);
                    }
                    if id == 0 || self.child_active(id) {
                        out.push(json!(["cluster", id, packet]));
                    }
                }
                #[cfg(target_os = "linux")]
                Event::Child(id, result) => {
                    self.channels.remove(&id);
                    if let Some(child) = self.children.remove(&id) {
                        out.push(json!(["child", id, child.finish(&self.launcher(), result)]));
                    }
                }
                Event::TlsTrace(line) => out.push(json!(["tls_trace", 0, line])),
                Event::Accepted(id, socket, info, _guard) => {
                    if self.permissions.is_handle_active(&socket.handle) && !*socket.cancel.borrow()
                    {
                        self.sockets.insert(id, socket);
                        out.push(json!(["tcp_accept", id, info]));
                    }
                }
                Event::Wire(id, data, ack) => self.wire_output(id, data, ack, &mut out),
                Event::Consumed(id) => {
                    if self.duplex.contains_key(&id) {
                        out.push(json!(["consumed",id]));
                    }
                }
                Event::DuplexClosed(id, error) => {
                    if self.duplex.remove(&id).is_some() {
                        self.read_data.remove(&id);
                        out.push(json!(["close",id,error]));
                    }
                }
                Event::Http2(id, message, _permit) => {
                    // A completed response can be queued immediately before
                    // a clean GOAWAY releases the transport handle. Preserve
                    // FIFO delivery, but never forward after cancellation.
                    if self.duplex.contains_key(&id) || self.sockets.get(&id).is_some_and(|s| !*s.cancel.borrow()) {
                        out.push(json!(["http2", id, message]));
                    }
                }
                Event::WebSocketClose(id, code, reason) => {
                    // Like EOF, this terminal event outlives the resource lease.
                    if self.sockets.get(&id).is_some_and(|s| !*s.cancel.borrow()) {
                        out.push(json!(["ws_close", id, [code, reason]]));
                    }
                }
                Event::Session(id, handle, ticket) => {
                    if self.valid(id).is_some() {
                        out.push(json!(["tls_session", id, [handle,ticket]]));
                    }
                }
                Event::Connected(id, tls, local) => {
                    if self.valid(id).is_some() || self.duplex.contains_key(&id) {
                        out.push(json!(["connect", id, tls, local.map(datagram::address)]));
                    }
                }
                Event::Packet(id, bytes, source) => {
                    if self.valid(id).is_none() { continue; }
                    if let Some(receiver) = self.sockets.get_mut(&id) {
                        receiver.read_credit = false;
                    }
                    if self.local_udp.get(&id).is_some_and(|peer| peer.take(source, &bytes)) {
                        let n = bytes.len();
                        self.read_data.insert(id, bytes);
                        out.push(json!(["packet", id, [n, source.port()]]));
                    } else {
                        self.command(id, "resume", "");
                    }
                }
                Event::Data(id, bytes) => {
                    if self.valid(id).is_some() {
                        self.sockets.get_mut(&id).unwrap().read_credit = false;
                        let n = bytes.len();
                        self.read_data.insert(id, bytes);
                        out.push(json!(["data", id, n]));
                    }
                }
                Event::Write(id, cb) => {
                    if self.valid(id).is_some() {
                        out.push(json!(["write", id, cb]));
                    }
                }
                // Closing the write half may finish the whole resource before
                // this drain. Report completion in order, ahead of Closed.
                Event::Shutdown(id, cb) => out.push(json!(["write", id, cb])),
                Event::End(id) => out.push(json!(["end", id])),
                Event::Closed(id, reason) => {
                    self.local_udp.remove(&id);
                    self.sockets.remove(&id);
                    self.read_data.remove(&id);
                    out.push(json!(["close", id, reason]));
                }
                Event::Timer(id, seq) => {
                    if let Some(t) = self.timers.get(&id).filter(|t| t.seq == seq) {
                        t.pending.store(false, Ordering::Release);
                        out.push(json!(["timer", id]));
                        if !t.repeat {
                            self.timers.remove(&id);
                        }
                    }
                }
            }
        }
        if !self.rx.is_empty() {
            self.wake.notify();
        }
        Ok(out)
    }
    pub fn take_read(&mut self, id: u64, n: usize) -> Option<Vec<u8>> {
        if self.valid(id).is_none() && !self.duplex.contains_key(&id) {
            return None;
        }
        self.read_data.remove(&id).filter(|v| v.len() == n)
    }
}
impl Drop for NodeIo {
    fn drop(&mut self) {
        for (_, s) in self.sockets.drain() {
            s.cancel.send_replace(true);
        }
        for (_, t) in self.timers.drain() {
            t.cancel.send_replace(true);
        }
        self.permissions
            .teardown_generation(&self.ctx.generation_id);
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;
    #[tokio::test]
    async fn shutdown_is_bounded_when_the_peer_stops_reading() {
        let (stream, mut peer) = tokio::io::duplex(1);
        let mut writer = tokio::io::BufWriter::new(stream);
        writer.write_all(b"ab").await.unwrap();
        let error = shutdown_writer(&mut writer, Duration::from_millis(20))
            .await
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        drop(writer);
        let mut received = Vec::new();
        peer.read_to_end(&mut received).await.unwrap();
        assert_eq!(received, b"a");
    }

    #[test]
    fn socket_reference_does_not_release_quota() {
        let metrics = Arc::new(Metrics::default());
        let lease = SocketLease::admit(&metrics).expect("first socket");
        for active in [false, false, true, true] {
            lease.reference.set(active);
            assert_eq!(metrics.referenced_network.load(Ordering::Acquire), usize::from(active));
            assert_eq!(metrics.live.load(Ordering::Acquire), 1);
        }
        drop(lease);
        assert_eq!(metrics.referenced_network.load(Ordering::Acquire), 0);
        assert_eq!(metrics.live.load(Ordering::Acquire), 0);
    }

    #[test]
    fn lease_quota_and_protocol_transfer() {
        let metrics = Arc::new(Metrics::default());
        let mut sockets = (0..MAX_SOCKETS)
            .map(|_| SocketLease::admit(&metrics).unwrap())
            .collect::<Vec<_>>();
        assert!(SocketLease::admit(&metrics).is_err());
        let transport = sockets.pop().unwrap();
        let upgraded = transport.clone();
        drop(transport);
        assert_eq!(metrics.live.load(Ordering::Acquire), MAX_SOCKETS);
        assert!(SocketLease::admit(&metrics).is_err());
        drop(upgraded);
        assert_eq!(metrics.live.load(Ordering::Acquire), MAX_SOCKETS - 1);
        sockets.push(SocketLease::admit(&metrics).unwrap());
        drop(sockets);
        assert_eq!(metrics.live.load(Ordering::Acquire), 0);
        assert_eq!(metrics.peak.load(Ordering::Acquire), MAX_SOCKETS);
    }
}
