//! Scoped native HTTP/1 listener. Hyper owns parsing, framing and persistence;
//! the JS adapter owns Node request/response semantics. No JSAPI on reactor
//! threads. Native listener and response resources are bounded and cancellable.
use super::node_io::{Metrics, SocketLease, Wake, MAX_QUEUED_BYTES, MAX_SOCKETS};
use bytes::Bytes;
use cavetto_capability_gateway::DynamicPermissionEngine;
use cavetto_evidence_store::ExecutionContext;
use http_body::{Body, Frame};
use hyper::{
    body::Incoming, server::conn::http1, service::service_fn, Request, Response, StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    convert::Infallible,
    net::SocketAddr,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    runtime::Handle,
    sync::{mpsc, oneshot, watch},
};
use tokio_rustls::TlsAcceptor;

pub const LISTEN_CAPABILITY: &str = "network.tcp.listen";
pub const SERVER_ID_BASE: u64 = 1 << 40;
const REQUEST_LIMIT: usize = 1024 * 1024;
const EVENT_LIMIT: usize = 8192;
const IO_TIMEOUT: Duration = Duration::from_secs(15);
static NEXT_ID: AtomicU64 = AtomicU64::new(SERVER_ID_BASE);

fn id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}
fn reserve(metrics: &Metrics, n: usize) -> bool {
    metrics
        .queued
        .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
            v.checked_add(n).filter(|x| *x <= MAX_QUEUED_BYTES)
        })
        .is_ok()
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
#[derive(Clone)]
struct Events {
    tx: mpsc::Sender<Event>,
    wake: Arc<Wake>,
    metrics: Arc<Metrics>,
    overflow: watch::Sender<bool>,
}
impl Events {
    fn send(&self, e: Event) -> Result<(), Event> {
        if let Err(e) = self.tx.try_send(e) {
            self.metrics.event_overflow.store(true, Ordering::Release);
            self.overflow.send_replace(true);
            self.wake.notify();
            return Err(e.into_inner());
        }
        self.metrics.events.fetch_add(1, Ordering::Relaxed);
        self.wake.notify();
        Ok(())
    }
}
struct ListenerGrant {
    permissions: Arc<DynamicPermissionEngine>,
    handle: String,
    generation: String,
    scope: String,
    cancel: watch::Sender<bool>,
}
impl ListenerGrant {
    fn valid(&self) -> bool {
        !*self.cancel.borrow() && self.permissions.is_handle_active(&self.handle)
    }
}
impl Drop for ListenerGrant {
    fn drop(&mut self) {
        self.permissions
            .release_generation_handle(&self.handle, &self.generation);
    }
}
struct ListenerGuard {
    metrics: Arc<Metrics>,
    events: Events,
    listener: u64,
    grant: Arc<ListenerGrant>,
}
impl Drop for ListenerGuard {
    fn drop(&mut self) {
        self.grant.cancel.send_replace(true);
        self.grant
            .permissions
            .release_generation_handle(&self.grant.handle, &self.grant.generation);
        self.metrics.active_listeners.fetch_sub(1, Ordering::AcqRel);
        let _ = self.events.send(Event::ListenerClosed(self.listener));
    }
}
type SharedInput = Arc<Mutex<Option<BodyInput>>>;
struct RequestGuard {
    id: u64,
    metrics: Arc<Metrics>,
    events: Events,
    finished: bool,
    input: SharedInput,
}
impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.input.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.metrics
            .active_http_requests
            .fetch_sub(1, Ordering::AcqRel);
        let _ = self.events.send(Event::Done(self.id, self.finished));
    }
}
struct BodyInput {
    bytes: Vec<u8>,
    metrics: Arc<Metrics>,
}
impl Drop for BodyInput {
    fn drop(&mut self) {
        self.metrics
            .queued
            .fetch_sub(self.bytes.len(), Ordering::AcqRel);
    }
}
impl BodyInput {
    fn take(mut self) -> Vec<u8> {
        let v = std::mem::take(&mut self.bytes);
        self.metrics.queued.fetch_sub(v.len(), Ordering::AcqRel);
        v
    }
}
struct Chunk {
    bytes: Vec<u8>,
    metrics: Arc<Metrics>,
    cb: u64,
}
impl AsRef<[u8]> for Chunk {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}
impl Drop for Chunk {
    fn drop(&mut self) {
        self.metrics
            .queued
            .fetch_sub(self.bytes.len(), Ordering::AcqRel);
    }
}
struct ReplyHead {
    status: StatusCode,
    headers: hyper::HeaderMap,
    rejection: Option<Chunk>,
}
struct RequestSlot {
    grant: Arc<ListenerGrant>,
    head: Option<oneshot::Sender<ReplyHead>>,
    output: Option<mpsc::Sender<Chunk>>,
    body: SharedInput,
    abort: watch::Sender<bool>,
    upgrade: Option<hyper::upgrade::OnUpgrade>,
    lease: Weak<SocketLease>,
}
impl RequestSlot {
    fn valid(&self) -> bool {
        self.grant.valid()
            && !*self.abort.borrow()
            && self.head.as_ref().is_none_or(|h| !h.is_closed())
    }
}
pub struct UpgradeTicket {
    pub upgrade: hyper::upgrade::OnUpgrade,
    pub scope: String,
    pub parent: watch::Receiver<bool>,
    pub lease: Arc<SocketLease>,
}
enum Event {
    Request(u64, Value, RequestSlot),
    Write(u64, u64),
    Done(u64, bool),
    ListenerClosed(u64),
}
struct ReplyBody {
    immediate: Option<Chunk>,
    rx: Option<mpsc::Receiver<Chunk>>,
    guard: Option<RequestGuard>,
    grant: Option<Arc<ListenerGrant>>,
    abort: Option<watch::Receiver<bool>>,
    events: Option<Events>,
    id: u64,
}
impl ReplyBody {
    fn empty() -> Self {
        Self {
            immediate: None,
            rx: None,
            guard: None,
            grant: None,
            abort: None,
            events: None,
            id: 0,
        }
    }
    fn finish(&mut self) {
        if let Some(mut guard) = self.guard.take() {
            guard.finished = true;
            drop(guard)
        }
    }
}
impl Body for ReplyBody {
    type Data = Bytes;
    type Error = std::io::Error;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        if self.grant.as_ref().is_some_and(|g| !g.valid())
            || self.abort.as_ref().is_some_and(|a| *a.borrow())
        {
            return Poll::Ready(Some(Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "response revoked",
            ))));
        }
        if let Some(chunk) = self.immediate.take() {
            chunk
                .metrics
                .written
                .fetch_add(chunk.bytes.len() as u64, Ordering::Relaxed);
            return Poll::Ready(Some(Ok(Frame::data(Bytes::from_owner(chunk)))));
        }
        let Some(rx) = self.rx.as_mut() else {
            self.finish();
            return Poll::Ready(None);
        };
        match Pin::new(rx).poll_recv(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(None) => {
                self.finish();
                Poll::Ready(None)
            }
            Poll::Ready(Some(chunk)) => {
                let cb = chunk.cb;
                chunk
                    .metrics
                    .written
                    .fetch_add(chunk.bytes.len() as u64, Ordering::Relaxed);
                if let Some(events) = &self.events {
                    if events.send(Event::Write(self.id, cb)).is_err() {
                        return Poll::Ready(Some(Err(std::io::Error::other(
                            "completion queue full",
                        ))));
                    }
                }
                Poll::Ready(Some(Ok(Frame::data(Bytes::from_owner(chunk)))))
            }
        }
    }
    fn is_end_stream(&self) -> bool {
        self.rx.is_none() && self.immediate.is_none()
    }
}
fn reject(status: StatusCode) -> Response<ReplyBody> {
    Response::builder()
        .status(status)
        .header("connection", "close")
        .body(ReplyBody::empty())
        .expect("fixed response")
}
fn latin1(v: &[u8]) -> String {
    v.iter().map(|x| char::from(*x)).collect()
}
async fn service(
    mut req: Request<Incoming>,
    server: u64,
    local: SocketAddr,
    peer: SocketAddr,
    encrypted: bool,
    grant: Arc<ListenerGrant>,
    events: Events,
    metrics: Arc<Metrics>,
    lease: Weak<SocketLease>,
) -> Response<ReplyBody> {
    if !grant.valid() {
        return reject(StatusCode::FORBIDDEN);
    }
    // This is an origin HTTP server, not CONNECT/forward proxy.
    if req.method() == hyper::Method::CONNECT
        || req.uri().scheme().is_some()
        || req.uri().authority().is_some()
    {
        return reject(StatusCode::BAD_REQUEST);
    }
    let upgrade = if req.headers().contains_key(hyper::header::UPGRADE) {
        let websocket = req.method() == hyper::Method::GET
            && req
                .headers()
                .get(hyper::header::UPGRADE)
                .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"))
            && req
                .headers()
                .get(hyper::header::CONNECTION)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| {
                    v.split(',')
                        .any(|x| x.trim().eq_ignore_ascii_case("upgrade"))
                });
        if !websocket
            || req.headers().contains_key(hyper::header::TRANSFER_ENCODING)
            || req
                .headers()
                .get(hyper::header::CONTENT_LENGTH)
                .is_some_and(|v| v != "0")
        {
            return reject(StatusCode::BAD_REQUEST);
        }
        Some(hyper::upgrade::on(&mut req))
    } else {
        None
    };
    // Hyper validates framing and normalizes TE+CL, forcing connection close
    // per RFC 9112. This origin server never forwards normalized requests.
    // Reject any ambiguity still visible after Hyper normalization.
    let lengths = req
        .headers()
        .get_all(hyper::header::CONTENT_LENGTH)
        .iter()
        .count();
    if lengths > 1 || lengths > 0 && req.headers().contains_key(hyper::header::TRANSFER_ENCODING) {
        return reject(StatusCode::BAD_REQUEST);
    }
    let (parts, mut body) = req.into_parts();
    let mut input = BodyInput {
        bytes: Vec::new(),
        metrics: metrics.clone(),
    };
    let mut cancel = grant.cancel.subscribe();
    let result = tokio::select! {biased; _=cancelled(&mut cancel)=>Err(StatusCode::FORBIDDEN),r=tokio::time::timeout(IO_TIMEOUT,async{
        loop{
            let frame=std::future::poll_fn(|cx|Pin::new(&mut body).poll_frame(cx)).await;
            match frame{
                Some(Ok(frame))=>if let Ok(data)=frame.into_data(){
                    if input.bytes.len().saturating_add(data.len())>REQUEST_LIMIT{return Err(StatusCode::PAYLOAD_TOO_LARGE)}
                    if !reserve(&metrics,data.len()){return Err(StatusCode::SERVICE_UNAVAILABLE)}
                    metrics.read.fetch_add(data.len() as u64,Ordering::Relaxed);input.bytes.extend_from_slice(&data);
                },
                Some(Err(_))=>return Err(StatusCode::BAD_REQUEST),
                None=>return Ok(())
            }
        }
    })=>r.unwrap_or(Err(StatusCode::REQUEST_TIMEOUT))};
    if let Err(status) = result {
        return reject(status);
    }
    if !grant.valid() {
        return reject(StatusCode::FORBIDDEN);
    }
    let rid = id();
    metrics.active_http_requests.fetch_add(1, Ordering::AcqRel);
    let input_len = input.bytes.len();
    let input = Arc::new(Mutex::new(Some(input)));
    let mut guard = RequestGuard {
        id: rid,
        metrics: metrics.clone(),
        events: events.clone(),
        finished: false,
        input: input.clone(),
    };
    let (head_tx, head_rx) = oneshot::channel();
    let (tx, rx) = mpsc::channel(8);
    let (abort, mut aborted) = watch::channel(false);
    let raw: Vec<_> = parts
        .headers
        .iter()
        .flat_map(|(k, v)| [k.as_str().to_string(), latin1(v.as_bytes())])
        .collect();
    let meta = json!({"server":server,"method":parts.method.as_str(),"url":parts.uri.to_string(),"version":if parts.version==hyper::Version::HTTP_10{"1.0"}else{"1.1"},"rawHeaders":raw,"body":input_len,"remoteAddress":peer.ip().to_string(),"remotePort":peer.port(),"localAddress":local.ip().to_string(),"localPort":local.port(),"encrypted":encrypted,"upgrade":upgrade.is_some()});
    let slot = RequestSlot {
        grant: grant.clone(),
        head: Some(head_tx),
        output: Some(tx),
        body: input,
        abort: abort.clone(),
        upgrade,
        lease,
    };
    if events.send(Event::Request(rid, meta, slot)).is_err() {
        return reject(StatusCode::SERVICE_UNAVAILABLE);
    }
    let head = tokio::select! {biased;_=cancelled(&mut cancel)=>return reject(StatusCode::FORBIDDEN),_=cancelled(&mut aborted)=>return reject(StatusCode::SERVICE_UNAVAILABLE),r=tokio::time::timeout(IO_TIMEOUT,head_rx)=>match r{Ok(Ok(v))=>v,_=>return reject(StatusCode::GATEWAY_TIMEOUT)}};
    if !grant.valid() {
        return reject(StatusCode::FORBIDDEN);
    }
    let suppressed = head.status == StatusCode::SWITCHING_PROTOCOLS
        || parts.method == hyper::Method::HEAD
        || head.status == StatusCode::NO_CONTENT
        || head.status == StatusCode::NOT_MODIFIED;
    let mut response = if suppressed {
        guard.finished = true;
        drop(guard);
        Response::new(ReplyBody::empty())
    } else {
        Response::new(ReplyBody {
            immediate: head.rejection,
            rx: Some(rx),
            guard: Some(guard),
            grant: Some(grant),
            abort: Some(abort.subscribe()),
            events: Some(events),
            id: rid,
        })
    };
    *response.status_mut() = head.status;
    *response.headers_mut() = head.headers;
    response
}
async fn serve<I: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    stream: I,
    server: u64,
    local: SocketAddr,
    peer: SocketAddr,
    encrypted: bool,
    grant: Arc<ListenerGrant>,
    events: Events,
    metrics: Arc<Metrics>,
    lease: Arc<SocketLease>,
) {
    let mut cancel = grant.cancel.subscribe();
    let weak = Arc::downgrade(&lease);
    let svc = service_fn(|req| {
        let grant = grant.clone();
        let events = events.clone();
        let metrics = metrics.clone();
        let lease = weak.clone();
        async move {
            Ok::<_, Infallible>(
                service(
                    req, server, local, peer, encrypted, grant, events, metrics, lease,
                )
                .await,
            )
        }
    });
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(IO_TIMEOUT)
        .keep_alive(true)
        .max_buf_size(16384)
        .half_close(false);
    let conn = builder
        .serve_connection(TokioIo::new(stream), svc)
        .with_upgrades();
    tokio::select! {biased;_=cancelled(&mut cancel)=>{},_=conn=>{}}
}
struct Listener {
    grant: Arc<ListenerGrant>,
}
pub struct NodeServer {
    runtime: Handle,
    permissions: Arc<DynamicPermissionEngine>,
    ctx: ExecutionContext,
    endpoint: Option<SocketAddr>,
    identity: Option<(String, String)>,
    events: Events,
    rx: mpsc::Receiver<Event>,
    metrics: Arc<Metrics>,
    listeners: HashMap<u64, Listener>,
    requests: HashMap<u64, RequestSlot>,
}
impl NodeServer {
    pub fn new(
        runtime: Handle,
        permissions: Arc<DynamicPermissionEngine>,
        ctx: ExecutionContext,
        endpoint: Option<SocketAddr>,
        identity: Option<(String, String)>,
        wake: Arc<Wake>,
        metrics: Arc<Metrics>,
    ) -> Self {
        let (tx, rx) = mpsc::channel(EVENT_LIMIT);
        let (overflow, _) = watch::channel(false);
        Self {
            runtime,
            permissions,
            ctx,
            endpoint,
            identity,
            events: Events {
                tx,
                wake,
                metrics: metrics.clone(),
                overflow,
            },
            rx,
            metrics,
            listeners: HashMap::new(),
            requests: HashMap::new(),
        }
    }
    pub fn listen(&mut self, host: &str, port: u16, tls: bool) -> Result<Value, String> {
        if self.metrics.event_overflow.load(Ordering::Acquire) {
            return Err("EIO: event queue failed".into());
        }
        let ip: std::net::IpAddr = host
            .parse()
            .map_err(|_| "EINVAL: numeric loopback listener required")?;
        let requested = SocketAddr::new(ip, port);
        if !ip.is_loopback()
            || self.endpoint != Some(requested)
            || !self
                .permissions
                .evaluate(
                    &self.ctx,
                    LISTEN_CAPABILITY,
                    Some(&requested.to_string()),
                    None,
                    false,
                )
                .allowed
        {
            return Err("EACCES: listener endpoint not granted".into());
        }
        if self.listeners.len() >= 1 {
            return Err("EMFILE: one listener per generation".into());
        }
        let tls = if tls {
            let (cert, key) = self
                .identity
                .as_ref()
                .ok_or("EACCES: trusted TLS identity not installed")?;
            let cert = rustls_pemfile::certs(&mut std::io::BufReader::new(cert.as_bytes()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "EINVAL: certificate")?;
            let key = rustls_pemfile::private_key(&mut std::io::BufReader::new(key.as_bytes()))
                .map_err(|_| "EINVAL: key")?
                .ok_or("EINVAL: private key")?;
            // Keep the upstream security preference ranking. The TLS trace
            // experiment showed P-384 causes a HelloRetryRequest for clients
            // offering only an initial X25519 share; reordering kx_groups
            // does not override rustls 0.23.49 NamedGroup::rank().
            let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
                super::node_crypto::tls_provider(),
            ))
            .with_safe_default_protocol_versions()
            .map_err(|_| "EINVAL: TLS version")?
            .with_no_client_auth()
            .with_single_cert(cert, key)
            .map_err(|_| "EINVAL: TLS identity")?;
            Some(TlsAcceptor::from(Arc::new(cfg)))
        } else {
            None
        };
        let (cancel, _) = watch::channel(false);
        let signal = cancel.clone();
        let handle = self
            .permissions
            .register_host_locked_handle(
                LISTEN_CAPABILITY,
                &self.ctx.generation_id,
                &requested.to_string(),
                "http.listener",
                Arc::new(move || {
                    signal.send_replace(true);
                }),
            )
            .map_err(|error| error.to_string())?;
        let grant = Arc::new(ListenerGrant {
            permissions: self.permissions.clone(),
            handle,
            generation: self.ctx.generation_id.clone(),
            scope: requested.to_string(),
            cancel,
        });
        // std::net::TcpListener uses a platform default backlog (128 on this
        // Linux baseline). Explicit backlog matches the audited admission cap.
        // OS may clamp it; never expands the active connection quota.
        let socket = socket2::Socket::new(
            socket2::Domain::for_address(requested),
            socket2::Type::STREAM,
            Some(socket2::Protocol::TCP),
        )
        .map_err(|_| "EIO: listener socket")?;
        socket.bind(&requested.into()).map_err(|e| match e.kind() {
            std::io::ErrorKind::AddrInUse => "EADDRINUSE: listener in use",
            std::io::ErrorKind::PermissionDenied => "EACCES: listener denied",
            _ => "EIO: listener bind failed",
        })?;
        socket
            .listen(MAX_SOCKETS as i32)
            .map_err(|_| "EIO: listener backlog")?;
        let socket: std::net::TcpListener = socket.into();
        socket
            .set_nonblocking(true)
            .map_err(|_| "EIO: listener nonblocking")?;
        let local = socket.local_addr().map_err(|_| "EIO: bound address")?;
        if !grant.valid() {
            return Err("EACCES: listener revoked".into());
        }
        let listener = {
            let _entered = self.runtime.enter();
            tokio::net::TcpListener::from_std(socket).map_err(|_| "EIO: listener registration")?
        };
        let sid = id();
        self.listeners.insert(
            sid,
            Listener {
                grant: grant.clone(),
            },
        );
        let events = self.events.clone();
        let metrics = self.metrics.clone();
        metrics.active_listeners.fetch_add(1, Ordering::AcqRel);
        self.runtime.spawn(async move{
            let _guard=ListenerGuard{metrics:metrics.clone(),events:events.clone(),listener:sid,grant:grant.clone()};
            let mut cancel=grant.cancel.subscribe();let mut overflow=events.overflow.subscribe();
            loop{
                let accepted=tokio::select!{biased;_=cancelled(&mut cancel)=>break,_=cancelled(&mut overflow)=>{grant.cancel.send_replace(true);break},r=listener.accept()=>r};
                let Ok((stream,peer))=accepted else{break};
                if !grant.valid(){break}
                metrics.accepted_sockets.fetch_add(1,Ordering::Relaxed);
                let Ok(lease)=SocketLease::admit(&metrics) else{drop(stream);continue};
                let grant=grant.clone();let events=events.clone();let metrics=metrics.clone();let tls=tls.clone();
                tokio::spawn(async move{
                    if stream.set_nodelay(true).is_err(){return}
                    if let Some(tls)=tls{
                        let mut c=grant.cancel.subscribe();
                        let handshake_started=std::time::Instant::now();
                        let stream=tokio::select!{biased;_=cancelled(&mut c)=>return,r=tokio::time::timeout(Duration::from_secs(5),tls.accept(stream))=>match r{Ok(Ok(s))=>s,_=>return}};
                        let handshake_ns=handshake_started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
                        metrics.tls_handshakes.fetch_add(1,Ordering::Relaxed);
                        metrics.tls_handshake_ns.fetch_add(handshake_ns,Ordering::Relaxed);
                        metrics.tls_handshake_max_ns.fetch_max(handshake_ns,Ordering::Relaxed);
                        serve(stream,sid,local,peer,true,grant,events,metrics,lease).await;
                    }else{serve(stream,sid,local,peer,false,grant,events,metrics,lease).await}
                });
            }
        });
        Ok(
            json!({"id":sid,"address":local.ip().to_string(),"port":local.port(),"family":if local.is_ipv4(){"IPv4"}else{"IPv6"}}),
        )
    }
    pub fn close(&mut self, id: u64) -> bool {
        if let Some(listener) = self.listeners.get(&id) {
            listener.grant.cancel.send_replace(true);
            true
        } else {
            false
        }
    }
    pub fn head(
        &mut self,
        id: u64,
        status: u16,
        headers: &Value,
        rejection: Option<&str>,
    ) -> Result<Option<UpgradeTicket>, String> {
        let slot = self
            .requests
            .get_mut(&id)
            .filter(|r| r.valid())
            .ok_or("EACCES: response unavailable")?;
        let status = StatusCode::from_u16(status).map_err(|_| "EINVAL: HTTP status")?;
        if status.is_informational()
            && !(status == StatusCode::SWITCHING_PROTOCOLS && slot.upgrade.is_some())
        {
            return Err("ENOTSUP: informational response".into());
        }
        let pairs = headers.as_array().ok_or("EINVAL: HTTP headers")?;
        if pairs.len() > 100 {
            return Err("EFBIG: response header count".into());
        }
        let mut out = hyper::HeaderMap::new();
        let mut size = 0usize;
        for pair in pairs {
            let key = pair[0].as_str().ok_or("EINVAL: header name")?;
            let value = pair[1].as_str().ok_or("EINVAL: header value")?;
            size = size.saturating_add(key.len() + value.len() + 4);
            if size > 16384 {
                return Err("EFBIG: response headers".into());
            }
            let key = hyper::header::HeaderName::from_bytes(key.as_bytes())
                .map_err(|_| "EINVAL: header name")?;
            let bytes = value
                .chars()
                .map(|c| u8::try_from(c as u32).map_err(|_| "EINVAL: header value"))
                .collect::<Result<Vec<_>, _>>()?;
            let value = hyper::header::HeaderValue::from_bytes(&bytes)
                .map_err(|_| "EINVAL: header value")?;
            if key == hyper::header::CONTENT_LENGTH
                && (out.contains_key(&key)
                    || value
                        .to_str()
                        .ok()
                        .and_then(|s| s.parse::<u64>().ok())
                        .is_none())
            {
                return Err("EINVAL: content length".into());
            }
            if key == hyper::header::TRANSFER_ENCODING
                && (out.contains_key(&key) || value != "chunked")
            {
                return Err("EINVAL: transfer encoding".into());
            }
            out.append(key, value);
        }
        if out.contains_key(hyper::header::CONTENT_LENGTH)
            && out.contains_key(hyper::header::TRANSFER_ENCODING)
        {
            return Err("EINVAL: ambiguous response framing".into());
        }
        let rejection = if let Some(body) = rejection {
            if slot.upgrade.is_none()
                || !(status.is_client_error() || status.is_server_error())
                || body.len() > 16384
                || out.contains_key(hyper::header::TRANSFER_ENCODING)
            {
                return Err("EINVAL: invalid upgrade refusal".into());
            }
            let bytes = body
                .chars()
                .map(|c| u8::try_from(c as u32).map_err(|_| "EINVAL: refusal body"))
                .collect::<Result<Vec<_>, _>>()?;
            if out
                .get(hyper::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<usize>().ok())
                != Some(bytes.len())
            {
                return Err("EINVAL: refusal content length".into());
            }
            out.insert(
                hyper::header::CONNECTION,
                hyper::header::HeaderValue::from_static("close"),
            );
            if !reserve(&self.metrics, bytes.len()) {
                return Err("ENOBUFS: refusal budget".into());
            }
            slot.output.take();
            Some(Chunk {
                bytes,
                metrics: self.metrics.clone(),
                cb: 0,
            })
        } else {
            None
        };
        let ticket = if status == StatusCode::SWITCHING_PROTOCOLS {
            if !out
                .get(hyper::header::UPGRADE)
                .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"))
                || !out
                    .get(hyper::header::CONNECTION)
                    .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"upgrade"))
                || out.contains_key(hyper::header::CONTENT_LENGTH)
                || out.contains_key(hyper::header::TRANSFER_ENCODING)
            {
                return Err("EINVAL: invalid WebSocket upgrade response".into());
            }
            Some(UpgradeTicket {
                upgrade: slot.upgrade.take().ok_or("EINVAL: not an upgrade")?,
                scope: slot.grant.scope.clone(),
                parent: slot.grant.cancel.subscribe(),
                lease: slot.lease.upgrade().ok_or("ECONNRESET: socket ended")?,
            })
        } else {
            None
        };
        slot.head
            .take()
            .ok_or("EINVAL: headers already sent")?
            .send(ReplyHead {
                status,
                headers: out,
                rejection,
            })
            .map_err(|_| "ECONNRESET: response ended")?;
        Ok(ticket)
    }
    pub fn active(&self, id: u64) -> bool {
        self.requests.get(&id).is_some_and(RequestSlot::valid)
    }
    pub fn write(&self, id: u64, cb: u64, bytes: &[u8]) -> bool {
        let Some(slot) = self
            .requests
            .get(&id)
            .filter(|r| r.valid() && r.head.is_none())
        else {
            return false;
        };
        let Some(tx) = &slot.output else { return false };
        if bytes.len() > 1024 * 1024 || !reserve(&self.metrics, bytes.len()) {
            return false;
        }
        self.metrics
            .write_copy
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        tx.try_send(Chunk {
            bytes: bytes.to_vec(),
            metrics: self.metrics.clone(),
            cb,
        })
        .is_ok()
    }
    pub fn end(&mut self, id: u64) -> bool {
        if let Some(r) = self.requests.get_mut(&id).filter(|r| r.valid()) {
            r.output.take();
            true
        } else {
            false
        }
    }
    pub fn abort(&mut self, id: u64) -> bool {
        if let Some(r) = self.requests.remove(&id) {
            r.abort.send_replace(true);
            true
        } else {
            false
        }
    }
    pub fn take_read(&mut self, id: u64, n: usize) -> Option<Vec<u8>> {
        self.requests
            .get_mut(&id)
            .filter(|r| r.valid())?
            .body
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .filter(|b| b.bytes.len() == n)
            .map(BodyInput::take)
    }
    pub fn drain(&mut self, out: &mut Vec<Value>) {
        let first = out.len();
        for _ in 0..EVENT_LIMIT {
            let Ok(event) = self.rx.try_recv() else { break };
            match event {
                Event::Request(id, meta, slot) => {
                    if slot.valid() {
                        self.requests.insert(id, slot);
                        out.push(Value::Array(vec![
                            Value::from("http_request"),
                            Value::from(id),
                            meta,
                        ]));
                    }
                }
                Event::Write(id, cb) => {
                    if self.requests.contains_key(&id) {
                        out.push(json!(["http_write", id, cb]));
                    }
                }
                Event::Done(id, finished) => {
                    self.requests.remove(&id);
                    out.push(json!(["http_done", id, finished]));
                }
                Event::ListenerClosed(id) => {
                    self.listeners.remove(&id);
                    out.push(json!(["listener_closed", id, null]));
                }
            }
        }
        if !self.rx.is_empty() {
            self.events.wake.notify();
        }
        // A request can time out while the JS engine is suspended. Never
        // deliver a stale request into the app after removing its native slot.
        let mut i = 0usize;
        out.retain(|e| {
            let keep = i < first
                || e[0] != "http_request"
                || e[1]
                    .as_u64()
                    .is_some_and(|id| self.requests.contains_key(&id));
            i += 1;
            keep
        });
    }
}
impl Drop for NodeServer {
    fn drop(&mut self) {
        for (_, listener) in self.listeners.drain() {
            listener.grant.cancel.send_replace(true);
        }
        for (_, request) in self.requests.drain() {
            request.abort.send_replace(true);
        }
    }
}
