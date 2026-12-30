//! Scoped native HTTP/1 and HTTP/2 listener. Hyper and h2 own wire framing;
//! the JS adapter owns Node request/response semantics. No JSAPI on reactor
//! threads. Native listener and response resources are bounded and cancellable.
use super::node_io::{NetworkRef, Acceptor, Metrics, SocketLease, Wake, MAX_QUEUED_BYTES, MAX_SOCKETS};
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
    collections::{HashMap, HashSet},
    convert::Infallible,
    net::SocketAddr,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf},
    runtime::Handle,
    sync::{mpsc, oneshot, watch},
};
use tokio_rustls::TlsAcceptor;

#[cfg(target_os = "linux")]
pub(super) mod unix;
mod bound;
pub(super) mod contexts;
mod tickets;
mod chunked;
mod validation;
mod field_case;
mod http2;
mod accepted;
mod hello;
pub const UNIX_LISTEN: &str = "network.unix.listen";
pub const LISTEN_CAPABILITY: &str = "network.tcp.listen";
pub const SERVER_ID_BASE: u64 = 1 << 40;
const REQUEST_LIMIT: usize = 1024 * 1024;
const UPLOAD_LIMIT: usize = 8 * 1024 * 1024;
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
        match self.tx.try_send(e) {
            Ok(()) => {}
            // Listener and request guards can outlive the application when
            // process.exit() drops its receiver. No live queue is full then.
            Err(mpsc::error::TrySendError::Closed(event)) => return Err(event),
            Err(mpsc::error::TrySendError::Full(event)) => {
                self.metrics.event_overflow.store(true, Ordering::Release);
                self.overflow.send_replace(true);
                self.wake.notify();
                return Err(event);
            }
        }
        self.metrics.events.fetch_add(1, Ordering::Relaxed);
        self.wake.notify();
        Ok(())
    }
}
struct ListenerGrant {
    // A Unix reservation shares this grant with the pinned path before
    // the HTTP server that owns the validation policy adopts the socket.
    validation: OnceLock<u64>,
    stop_accepting: watch::Sender<bool>,
    permissions: Arc<DynamicPermissionEngine>,
    handle: String,
    generation: String,
    scope: String,
    cancel: watch::Sender<bool>,
}
impl ListenerGrant {
    fn has_validation_flag(&self, flag: u64) -> bool {
        self.validation.get().is_some_and(|flags| *flags & flag != 0)
    }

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
// Fields drop in declaration order, including when Tokio cancels the task.
// A zero listener count or a close event must imply the OS socket is closed.
struct BoundListener {
    socket: Arc<tokio::net::TcpListener>,
    guard: Arc<ListenerGuard>,
}
pub(super) struct ListenerGuard {
    _reference: Arc<NetworkRef>,
    metrics: Arc<Metrics>,
    events: Events,
    listener: u64,
    grant: Arc<ListenerGrant>,
}
impl Drop for ListenerGuard {
    fn drop(&mut self) {
        // Normal server.close stops accepting while existing requests finish.
        // A permission revocation must still interrupt all of those requests.
        if !*self.grant.stop_accepting.borrow() {
            self.grant.cancel.send_replace(true);
            self.grant.permissions.release_generation_handle(
                &self.grant.handle, &self.grant.generation,
            );
        }
        self.metrics.active_listeners.fetch_sub(1, Ordering::AcqRel);
        let _ = self.events.send(Event::ListenerClosed(self.listener));
    }
}
type SharedInput = Arc<Mutex<Option<BodyInput>>>;
struct RequestGuard {
    // HTTP/2 can complete its response before the request EOF is polled.
    // The upload task orders pending read credits before the final Done.
    after_reads: Option<oneshot::Sender<RequestGuard>>,
    _busy: Arc<()>,
    id: u64,
    referenced: Option<Arc<Metrics>>,
    events: Events,
    finished: bool,
    input: SharedInput,
}
impl RequestGuard {
    fn finish(mut self) {
        self.finished = true;
        if let Some(upload) = self.after_reads.take() {
            if let Err(guard) = upload.send(self) {
                // Upload already ended or was cancelled. Release the request now.
                drop(guard);
            }
        }
    }
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.input.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(metrics) = &self.referenced {
            metrics.active_http_requests.fetch_sub(1, Ordering::AcqRel);
        }
        let _ = self.events.send(Event::Done(self.id, self.finished));
    }
}
struct BodyInput {
    bytes: Vec<u8>,
    metrics: Arc<Metrics>,
    consumed: Option<oneshot::Sender<()>>,
}
impl Drop for BodyInput {
    fn drop(&mut self) {
        self.metrics
            .queued
            .fetch_sub(self.bytes.len(), Ordering::AcqRel);
    }
}
impl BodyInput {
    fn take(mut self) -> Option<Vec<u8>> {
        let v = std::mem::take(&mut self.bytes);
        self.metrics.queued.fetch_sub(v.len(), Ordering::AcqRel);
        if let Some(consumed) = self.consumed.take() {
            // A concurrent abort or timeout can already have ended the upload.
            consumed.send(()).ok()?;
        }
        Some(v)
    }
}
// With an application Duplex, accepting a DATA frame into h2 is not a
// completed JS write. Wait until h2 has released the last Bytes slice and
// the underlying Duplex has acknowledged the flush.
#[derive(Clone, Default)]
pub(super) struct FlushQueue(Arc<Mutex<Vec<(Events, u64, u64)>>>);
impl FlushQueue {
    pub(super) fn complete(&self) {
        for (events, id, cb) in self.0.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            let _ = events.send(Event::Write(id, cb));
        }
    }
}
struct Chunk {
    flush: Option<(FlushQueue, Events, u64)>,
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
        if let Some((queue, events, id)) = self.flush.take() {
            queue.0.lock().unwrap_or_else(|e| e.into_inner()).push((events, id, self.cb));
        }
        self.metrics
            .queued
            .fetch_sub(self.bytes.len(), Ordering::AcqRel);
    }
}
struct ReplyHead {
    names: field_case::Names,
    status: StatusCode,
    headers: hyper::HeaderMap,
    rejection: Option<Chunk>,
}
struct Interim {
    bytes: Vec<u8>,
    status: u16,
    headers: hyper::HeaderMap,
}
type Trailers = Arc<Mutex<Option<hyper::HeaderMap>>>;
// A supplied Duplex has no listener, network grant or upgrade lease.
// All network requests keep the original grant and revalidate it on delivery.
#[derive(Clone)]
struct RequestGrant {
    idle: Option<Arc<HttpIdle>>,
    flush: Option<FlushQueue>,
    listener: Option<Arc<ListenerGrant>>,
    cancel: watch::Sender<bool>,
    stop_accepting: watch::Sender<bool>,
}
impl From<Arc<ListenerGrant>> for RequestGrant {
    fn from(listener: Arc<ListenerGrant>) -> Self {
        Self {
            cancel: listener.cancel.clone(),
            stop_accepting: listener.stop_accepting.clone(),
            listener: Some(listener),
            idle: None,
            flush: None,
        }
    }
}
impl RequestGrant {
    // In-process streams have no native handle. Like other JS streams they
    // inherit liveness from the supplied transport (if it has a handle).
    fn reference(&self, metrics: &Arc<Metrics>) -> Option<Arc<Metrics>> {
        self.listener.as_ref()?;
        metrics.active_http_requests.fetch_add(1, Ordering::AcqRel);
        Some(metrics.clone())
    }

    fn valid(&self) -> bool {
        !*self.cancel.borrow() && self.listener.as_ref().is_none_or(|grant| grant.valid())
    }
}
struct RequestSlot {
    h2: Option<Arc<http2::Parent>>,
    // HTTP/1 abort tears down the transport. HTTP/2 only cancels this stream.
    close_on_abort: Option<watch::Sender<bool>>,
    interim: Option<mpsc::Sender<Interim>>,
    reset: Option<Arc<AtomicU64>>,
    trailers: Trailers,
    raw_trailers: Option<chunked::Fields>,
    grant: RequestGrant,
    head: Option<oneshot::Sender<ReplyHead>>,
    pending_head: Option<ReplyHead>,
    output: Option<mpsc::Sender<Chunk>>,
    read_credit: Option<mpsc::Sender<()>>,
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
    RawConnection(u64, u64, Value, accepted::Gate),
    RawClosed(u64, u64),
    ClientHello(u64, u64, Value, hello::Reply),
    HelloFailed(u64, u64),
    Connection(u64, u64, Value, ConnectionControl),
    Http2Control(u64, u64, Value, RequestGrant),
    Trailers(u64, Vec<String>, Vec<String>),
    ConnectionClosed(u64, u64),
    Request(u64, Value, RequestSlot),
    Data(u64, usize),
    Write(u64, u64),
    Done(u64, bool),
    ListenerClosed(u64),
}
struct ReplyBody {
    trailers: Option<Trailers>,
    immediate: Option<Chunk>,
    rx: Option<mpsc::Receiver<Chunk>>,
    guard: Option<RequestGuard>,
    grant: Option<RequestGrant>,
    abort: Option<watch::Receiver<bool>>,
    events: Option<Events>,
    id: u64,
}
impl ReplyBody {
    fn empty() -> Self {
        Self {
            trailers: None,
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
        if let Some(guard) = self.guard.take() {
            guard.finish();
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
                self.rx = None;
                let trailers = self.trailers.take().and_then(|fields| {
                    fields.lock().unwrap_or_else(|e| e.into_inner()).take()
                });
                self.finish();
                if let Some(fields) = trailers {
                    return Poll::Ready(Some(Ok(Frame::trailers(fields))));
                }
                Poll::Ready(None)
            }
            Poll::Ready(Some(mut chunk)) => {
                let cb = chunk.cb;
                chunk
                    .metrics
                    .written
                    .fetch_add(chunk.bytes.len() as u64, Ordering::Relaxed);
                if let Some(events) = &self.events {
                    if let Some(queue) = self.grant.as_ref().and_then(|g| g.flush.as_ref()).filter(|_| !chunk.bytes.is_empty()) {
                        chunk.flush = Some((queue.clone(), events.clone(), self.id));
                    } else if events.send(Event::Write(self.id, cb)).is_err() {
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
// The same deadline covers the entire upload, including pauses in JS consumption.
async fn supervise_upload(
    upload: impl std::future::Future<Output = Result<(), ()>>,
    mut revoked: watch::Receiver<bool>,
    stop: watch::Sender<bool>,
    deadline: Duration,
) {
    let mut aborted = stop.subscribe();
    tokio::select! {
        biased;
        _ = cancelled(&mut revoked) => {},
        _ = cancelled(&mut aborted) => {},
        result = tokio::time::timeout(deadline, upload) => {
            if !matches!(result, Ok(Ok(()))) {
                stop.send_replace(true);
            }
        }
    }
}

// One frame per readable-stream demand. Do not drain an unbounded body into JS.
async fn read_upload<B: Body<Data = Bytes> + Unpin>(
    mut body: B,
    mut requests: mpsc::Receiver<()>,
    mut after_reads: Option<oneshot::Receiver<RequestGuard>>,
    id: u64,
    events: Events,
    output: SharedInput,
    original: Option<chunked::Request>,
    upload_limit: usize,
) -> Result<(), ()> {
    let mut received = 0usize;
    loop {
        // A completed HTTP/2 response may release an ignored body. Once the
        // application starts reading, the request half remains open until EOF,
        // cancellation or the upload deadline. Never read ahead of JS demand.
        let request = if let Some(done) = after_reads.as_mut().filter(|_| received == 0) {
            tokio::select! {
                biased;
                request = requests.recv() => request,
                _ = done => break,
            }
        } else {
            requests.recv().await
        };
        if request.is_none() {
            break;
        }
        let data = loop {
            let Some(frame) = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await else {
                return events.send(Event::Data(id, 0)).map_err(|_| ());
            };
            match frame.map_err(|_| ())?.into_data() {
                Ok(data) if !data.is_empty() => break data,
                Ok(_) => {}
                Err(frame) => {
                    if let Ok(fields) = frame.into_trailers() {
                        let raw = original.as_ref().and_then(|capture| capture.trailers(&fields))
                            .unwrap_or_else(|| flat_fields(&fields));
                        let sensitive=fields.iter().filter(|(_,v)|v.is_sensitive()).map(|(k,_)|k.to_string()).collect();
                        events.send(Event::Trailers(id, raw, sensitive)).map_err(|_| ())?;
                    }
                }
            }
        };
        let n = data.len();
        received = received.checked_add(n).ok_or(())?;
        if received > upload_limit || !reserve(&events.metrics, n) {
            return Err(());
        }
        events.metrics.read.fetch_add(n as u64, Ordering::Relaxed);
        // HTTP/2 may finish its response while a credited DATA frame is
        // still queued for JS. Keep the guard until take_read moves the bytes
        // out of the slot. The existing upload timeout and abort still apply.
        let (consumed, receipt) = after_reads.as_ref().map(|_| oneshot::channel()).unzip();
        let input = BodyInput {
            bytes: data.to_vec(),
            metrics: events.metrics.clone(),
            consumed,
        };
        *output.lock().unwrap_or_else(|e| e.into_inner()) = Some(input);
        events.send(Event::Data(id, n)).map_err(|_| ())?;
        if let Some(receipt) = receipt {
            receipt.await.map_err(|_| ())?;
        }
    }
    Ok(())
}

async fn service<B: Body<Data = Bytes> + Unpin + Send + 'static>(
    mut req: Request<B>,
    h2_reply: Option<Arc<http2::Parent>>,
    reset: Option<Arc<AtomicU64>>,
    close_on_abort: Option<watch::Sender<bool>>,
    busy: Arc<()>,
    mut writer: Option<Box<dyn AsyncWrite + Send + Unpin>>,
    mut original: Option<chunked::Request>,
    field_names: Option<field_case::PendingNames>,
    connection: u64,
    server: u64,
    local: Option<SocketAddr>,
    peer: Option<SocketAddr>,
    encrypted: bool,
    grant: RequestGrant,
    events: Events,
    metrics: Arc<Metrics>,
    lease: Weak<SocketLease>,
) -> Response<ReplyBody> {
    if !grant.valid() {
        return reject(StatusCode::FORBIDDEN);
    }
    // This is an origin HTTP server, not CONNECT/forward proxy.
    if req.version() != hyper::Version::HTTP_2
        && (req.method() == hyper::Method::CONNECT
            || req.uri().scheme().is_some() || req.uri().authority().is_some())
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
        if local.is_none() || !websocket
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
    // A complete small chunked request can already be buffered alongside
    // the head. Consume those frames before an immediate response can
    // release the upload slot. Partial requests still use read credits.
    let mut ready_trailers = Vec::new();
    let transfers = req.headers().get_all(hyper::header::TRANSFER_ENCODING);
    if transfers.iter().count() > 1 && !(grant.listener.as_ref()
        .is_some_and(|g| g.has_validation_flag(validation::LENIENT_TRANSFER))
        && transfers.iter().all(|value|value.as_bytes().eq_ignore_ascii_case(b"chunked"))) {
        return reject(StatusCode::BAD_REQUEST);
    }
    let streamed_body = (req.headers().contains_key(hyper::header::TRANSFER_ENCODING)
        && !original.as_ref().is_some_and(chunked::Request::complete))
        || (h2_reply.is_some() && !req.body().is_end_stream());
    // Only pull an Expect upload once the application grants read credit.
    // Keep buffered requests on their original, lower size budget.
    let expect_upload = req.version() == hyper::Version::HTTP_11
        && req.headers().contains_key(hyper::header::EXPECT)
        && !req.body().is_end_stream();
    if expect_upload && !streamed_body
        && req.body().size_hint().lower() > REQUEST_LIMIT as u64
    {
        return reject(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let native_continue = expect_upload
        && req.headers().get_all(hyper::header::EXPECT).iter().last()
            .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"100-continue"));
    let streaming = streamed_body || expect_upload;
    let (parts, mut body) = req.into_parts();
    let mut input = BodyInput {
        consumed: None,
        bytes: Vec::new(),
        metrics: metrics.clone(),
    };
    let mut cancel = grant.cancel.subscribe();
    if !streaming {
    let result = tokio::select! {biased; _=cancelled(&mut cancel)=>Err(StatusCode::FORBIDDEN),r=tokio::time::timeout(IO_TIMEOUT,async{
        loop{
            let frame=std::future::poll_fn(|cx|Pin::new(&mut body).poll_frame(cx)).await;
            match frame{
                Some(Ok(frame))=>match frame.into_data(){
                Ok(data)=>{
                    if input.bytes.len().saturating_add(data.len())>REQUEST_LIMIT{return Err(StatusCode::PAYLOAD_TOO_LARGE)}
                    if !reserve(&metrics,data.len()){return Err(StatusCode::SERVICE_UNAVAILABLE)}
                    metrics.read.fetch_add(data.len() as u64,Ordering::Relaxed);input.bytes.extend_from_slice(&data);
                },
                Err(frame)=>if let Ok(fields)=frame.into_trailers(){
                    ready_trailers=original.as_ref().and_then(|capture|capture.trailers(&fields))
                        .unwrap_or_else(||flat_fields(&fields));
                }},
                Some(Err(_))=>return Err(StatusCode::BAD_REQUEST),
                None=>return Ok(())
            }
        }
    })=>r.unwrap_or(Err(StatusCode::REQUEST_TIMEOUT))};
    if let Err(status) = result {
        return reject(status);
    }
    }
    if !grant.valid() {
        return reject(StatusCode::FORBIDDEN);
    }
    let rid = id();
    let input_len = input.bytes.len();
    let input = Arc::new(Mutex::new((!streaming).then_some(input)));
    let mut guard = RequestGuard {
        after_reads: None,
        _busy: busy,
        id: rid,
        referenced: grant.reference(&metrics),
        events: events.clone(),
        finished: false,
        input: input.clone(),
    };
    let (head_tx, mut head_rx) = oneshot::channel();
    let (interim_tx, mut notices) = mpsc::channel::<Interim>(16);
    let (tx, rx) = mpsc::channel(8);
    let (abort, mut aborted) = watch::channel(false);
    let raw = original.as_mut().and_then(|request| request.headers.take())
        .unwrap_or_else(|| flat_fields(&parts.headers));
    let stream_id = h2_reply.as_ref().map(|r| r.id);
    let mut meta = json!({"server":server,"connection":connection,"streamId":stream_id,"sensitive":h2_reply.as_ref().map(|r|&r.sensitive),"order":h2_reply.as_ref().map(|r|&r.order),"endAfterHeaders":h2_reply.as_ref().map(|r|r.ended),"method":parts.method.as_str(),"url":parts.uri.path_and_query().map_or("/", |p| p.as_str()),"authority":parts.uri.authority().map(|a|a.as_str()),"version":match parts.version {hyper::Version::HTTP_10=>"1.0",hyper::Version::HTTP_2=>"2.0",_=>"1.1"},"rawHeaders":raw,"rawTrailers":ready_trailers,"body":input_len,"streaming":streaming,"remoteAddress":peer.map(|addr|addr.ip().to_string()),"remotePort":peer.map(|addr|addr.port()),"localAddress":local.map(|addr|addr.ip().to_string()),"localPort":local.map(|addr|addr.port()),"encrypted":encrypted,"upgrade":upgrade.is_some()});
    if parts.version == hyper::Version::HTTP_11 {
        meta["nativeContinue"] = json!(native_continue);
        if let Some(idle) = &grant.idle {
            meta["headerDeadlineMs"] = json!(idle.header_deadline.as_millis());
        }
    }
    // h2 keeps :protocol in request extensions. For extended CONNECT,
    // retain the peer's URI scheme independently of the socket's TLS state.
    if h2_reply.is_some() && parts.method == hyper::Method::CONNECT {
        if let Some(protocol) = parts.extensions.get::<h2::ext::Protocol>() {
            meta["protocol"] = json!(protocol.as_str());
            meta["scheme"] = json!(parts.uri.scheme_str());
        }
    }
    let read_credit = if streaming {
        let (credit, requests) = mpsc::channel(1);
        let after_reads = h2_reply.as_ref().map(|_| {
            let (done, completion) = oneshot::channel();
            guard.after_reads = Some(done);
            completion
        });
        let upload = read_upload(
            body,
            requests,
            after_reads,
            rid,
            events.clone(),
            input.clone(),
            original,
            if streamed_body { UPLOAD_LIMIT } else { REQUEST_LIMIT },
        );
        tokio::spawn(supervise_upload(
            upload,
            grant.cancel.subscribe(),
            abort.clone(),
            IO_TIMEOUT,
        ));
        Some(credit)
    } else {
        None
    };
    let trailers = Arc::new(Mutex::new(None));
    let raw_trailers = (parts.version == hyper::Version::HTTP_11).then(chunked::Fields::default);
    let slot = RequestSlot {
        raw_trailers: raw_trailers.clone(),
        close_on_abort,
        h2: h2_reply.clone(),
        interim: (writer.is_some() || h2_reply.is_some()).then_some(interim_tx),
        reset,
        trailers: trailers.clone(),
        read_credit,
        grant: grant.clone(),
        head: Some(head_tx),
        pending_head: None,
        output: Some(tx),
        body: input,
        abort: abort.clone(),
        upgrade,
        lease,
    };
    if events.send(Event::Request(rid, meta, slot)).is_err() {
        return reject(StatusCode::SERVICE_UNAVAILABLE);
    }
    // Informational responses precede the final response. Drain
    // already accepted notices in order, under the same deadline and grant.
    let wait_head = async {
        loop {
            tokio::select! {
                biased;
                Some(notice) = notices.recv() => {
                    if let Some(reply) = &h2_reply {
                        let mut response = Response::builder().status(notice.status).body(()).ok()?;
                        *response.headers_mut() = notice.headers;
                        reply.sender.lock().unwrap_or_else(|e|e.into_inner()).send_informational(response).ok()?;
                    } else {
                        let output = writer.as_mut()?;
                        output.write_all(&notice.bytes).await.ok()?;
                        output.flush().await.ok()?;
                    }
                }
                head = &mut head_rx => return head.ok(),
            }
        }
    };
    let head = tokio::select! {
        biased;
        _ = cancelled(&mut cancel) => return reject(StatusCode::FORBIDDEN),
        _ = cancelled(&mut aborted) => return reject(StatusCode::SERVICE_UNAVAILABLE),
        result = tokio::time::timeout(IO_TIMEOUT, wait_head) => match result {
            Ok(Some(head)) => head,
            _ => return reject(StatusCode::GATEWAY_TIMEOUT),
        },
    };
    if !grant.valid() {
        return reject(StatusCode::FORBIDDEN);
    }
    let suppressed = head.status == StatusCode::SWITCHING_PROTOCOLS
        || parts.method == hyper::Method::HEAD
        || head.status == StatusCode::NO_CONTENT
        || head.status == StatusCode::NOT_MODIFIED;
    let mut response = if suppressed {
        guard.finish();
        Response::new(ReplyBody::empty())
    } else {
        Response::new(ReplyBody {
            trailers: Some(trailers),
            immediate: head.rejection,
            rx: Some(rx),
            guard: Some(guard),
            grant: Some(grant),
            abort: Some(abort.subscribe()),
            events: Some(events),
            id: rid,
        })
    };
    if let Some(names) = field_names {
        let mut spelling = head.names;
        if !suppressed && head.headers.contains_key(hyper::header::TRANSFER_ENCODING) {
            spelling.trailers = raw_trailers;
        }
        names.set(spelling);
    }
    *response.status_mut() = head.status;
    *response.headers_mut() = head.headers;
    response
}
// Hyper owns parsing. Retain access to the transport on a header deadline
// so the server can send a 408 after Hyper relinquishes the connection.
// The lock is never held across await or shared between concurrent writers.
type Prefix = Arc<Mutex<chunked::Capture>>;
#[derive(Default)]
struct HttpIdle {
    header_deadline: Duration,
    grant: Weak<ListenerGrant>,
    last_io: Mutex<Option<std::time::Instant>>,
    millis: AtomicU64,
    activity: AtomicU64,
    flushed: std::sync::atomic::AtomicBool,
    response_ready: std::sync::atomic::AtomicBool,
    response_drained: std::sync::atomic::AtomicBool,
    retiring: std::sync::atomic::AtomicBool,
}
impl HttpIdle {
    fn busy(&self) {
        self.flushed.store(false, Ordering::Release);
    }
    fn progress(&self) {
        self.activity.fetch_add(1, Ordering::Relaxed);
    }
    fn note_io(&self) {
        let mut last_io = self.last_io.lock().unwrap_or_else(|e| e.into_inner());
        *last_io = Some(std::time::Instant::now());
    }
}
struct HttpTransport<I> {
    io: Arc<Mutex<I>>,
    prefix: Prefix,
    relaxed: bool,
    active: Weak<()>,
    eof_deadline: Option<Pin<Box<tokio::time::Sleep>>>,
    idle_state: Option<Arc<HttpIdle>>,
    casing: Option<field_case::Writer>,
    output: chunked::Output,
}

impl<I> HttpTransport<I> {
    fn new(io: Arc<Mutex<I>>, prefix: Prefix) -> Self {
        Self { io, prefix, relaxed: false, active: Weak::new(), eof_deadline: None, idle_state: None, casing: None, output: chunked::Output::default() }
    }
}

fn flat_fields(headers: &hyper::HeaderMap) -> Vec<String> {
    headers.iter().flat_map(|(name, value)| {
        [name.as_str().to_owned(), latin1(value.as_bytes())]
    }).collect()
}

struct ConnectionControl {
    settings: Option<mpsc::Sender<crate::node_hpack::settings::Change>>,
    drain: watch::Sender<bool>,
    server: u64,
    active: Weak<()>,
    http_idle: Option<(Prefix, Arc<HttpIdle>)>,
    stop: watch::Sender<bool>,
}

impl<I: AsyncRead + Unpin> AsyncRead for HttpTransport<I> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, dst: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let before = dst.filled().len();
        // A manual idle close commits under this same lock. A read which
        // lost that race leaves the existing socket cancellation in charge.
        let prefix = self.prefix.clone();
        let mut capture = prefix.lock().unwrap_or_else(|e| e.into_inner());
        if self.idle_state.as_ref().is_some_and(|idle| idle.retiring.load(Ordering::Acquire)) {
            return Poll::Pending;
        }
        let result = Pin::new(&mut *self.io.lock().unwrap_or_else(|e| e.into_inner())).poll_read(cx, dst);
        if matches!(result, Poll::Ready(Ok(()))) {
            // Hyper normally treats EOF during a response as immediate
            // cancellation. If the peer half-closes after pipelining, the
            // last handler can still be queued in the JS event loop. Give
            // it a bounded drain window, without suppressing disconnect
            // notification indefinitely for a streaming response.
            if dst.remaining() != 0 && dst.filled().len() == before && self.active.strong_count() > 1 {
                use std::future::Future;
                let deadline = self.eof_deadline.get_or_insert_with(|| {
                    Box::pin(tokio::time::sleep(Duration::from_millis(100)))
                });
                if deadline.as_mut().poll(cx).is_pending() {
                    return Poll::Pending;
                }
            }
            if let Some(idle) = &self.idle_state {
                idle.busy();
                if dst.filled().len() > before {
                    idle.progress();
                    idle.note_io();
                }
            }
            capture.read(&mut dst.filled_mut()[before..],self.relaxed);
        }
        result
    }
}
struct HttpIdleWriter<'a, I> {
    io: &'a mut I,
    idle: Option<&'a HttpIdle>,
}
impl<I: AsyncWrite + Unpin> AsyncWrite for HttpIdleWriter<'_, I> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, src: &[u8]) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let result = Pin::new(&mut *this.io).poll_write(cx, src);
        if matches!(result, Poll::Ready(Ok(n)) if n > 0) {
            if let Some(idle) = this.idle { idle.note_io(); }
        }
        result
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut *self.get_mut().io).poll_flush(cx)
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut *self.get_mut().io).poll_shutdown(cx)
    }
}
impl<I: AsyncWrite + Unpin> AsyncWrite for HttpTransport<I> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, src: &[u8]) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let mut io = this.io.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(idle) = &this.idle_state { idle.busy(); }
        let mut writer = HttpIdleWriter { io: &mut *io, idle: this.idle_state.as_deref() };
        let result = if let Some(casing) = this.casing.as_mut() {
            let prepared = casing.prepare(src, &mut this.output);
            let result = this.output.write(&mut writer, cx, prepared);
            if let Poll::Ready(Ok(written)) = result {
                casing.advance(written);
            }
            result
        } else {
            Pin::new(&mut writer).poll_write(cx, src)
        };
        if matches!(result, Poll::Ready(Ok(n)) if n > 0) {
            if let Some(idle) = &this.idle_state { idle.progress(); }
        }
        result
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let mut io = this.io.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(idle) = &this.idle_state { idle.busy(); }
        let mut writer = HttpIdleWriter { io: &mut *io, idle: this.idle_state.as_deref() };
        std::task::ready!(this.output.drain(&mut writer, cx))?;
        std::task::ready!(Pin::new(&mut *io).poll_flush(cx))?;
        drop(io);
        // Interim replies use a separate writer. Only Hyper's main flush
        // proves its frame buffer and the casing adapter have both drained.
        if let Some(idle) = &this.idle_state {
            if this.casing.is_some() && this.active.strong_count() == 1
                && idle.response_ready.load(Ordering::Acquire)
            {
                idle.response_drained.store(true, Ordering::Release);
                idle.flushed.store(true, Ordering::Release);
            }
        }
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let mut io = this.io.lock().unwrap_or_else(|e| e.into_inner());
        let mut writer = HttpIdleWriter { io: &mut *io, idle: this.idle_state.as_deref() };
        std::task::ready!(this.output.drain(&mut writer, cx))?;
        Pin::new(&mut *io).poll_shutdown(cx)
    }
}

struct ConnectionGuard(Events, u64, u64);
impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        let _ = self.0.send(Event::ConnectionClosed(self.1, self.2));
    }
}

// Register HTTP/1 sockets in accept order. Spawning the worker first can
// let a later request reach JS before the earlier connection event.
struct AcceptedHttp {
    active: Arc<()>,
    prefix: Prefix,
    idle_state: Arc<HttpIdle>,
    stop_socket: watch::Sender<bool>,
    socket_cancel: watch::Receiver<bool>,
    ending: watch::Receiver<bool>,
    guard: ConnectionGuard,
}

fn register_http(
    events: &Events,
    grant: &Arc<ListenerGrant>,
    server: u64,
    local: Option<SocketAddr>,
    peer: Option<SocketAddr>,
    encrypted: bool,
    server_name: Option<String>,
    header_deadline: Duration,
) -> Option<AcceptedHttp> {
    let connection = id();
    let active = Arc::new(());
    let (stop_socket, socket_cancel) = watch::channel(false);
    let (drain, ending) = watch::channel(false);
    let meta = json!({
        "remoteAddress": peer.map(|addr| addr.ip().to_string()),
        "remotePort": peer.map(|addr| addr.port()),
        "localAddress": local.map(|addr| addr.ip().to_string()),
        "localPort": local.map(|addr| addr.port()),
        "encrypted": encrypted,
        "servername": server_name,
    });
    let prefix = Prefix::default();
    let idle_state = Arc::new(HttpIdle {
        header_deadline,
        grant: Arc::downgrade(grant),
        last_io: Mutex::new(Some(std::time::Instant::now())),
        ..HttpIdle::default()
    });
    let control = ConnectionControl {
        settings: None,
        drain,
        server,
        active: Arc::downgrade(&active),
        http_idle: Some((prefix.clone(), idle_state.clone())),
        stop: stop_socket.clone(),
    };
    if events.send(Event::Connection(server, connection, meta, control)).is_err() {
        return None;
    }
    let guard = ConnectionGuard(events.clone(), server, connection);
    Some(AcceptedHttp {
        active,
        prefix,
        idle_state,
        stop_socket,
        socket_cancel,
        ending,
        guard,
    })
}

async fn serve<I: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    stream: I,
    settings: Option<crate::node_hpack::settings::Settings>,
    server: u64,
    local: Option<SocketAddr>,
    peer: Option<SocketAddr>,
    encrypted: bool,
    accepted: Option<AcceptedHttp>,
    grant: Arc<ListenerGrant>,
    events: Events,
    metrics: Arc<Metrics>,
    lease: Arc<SocketLease>,
) {
    if let Some(settings) = settings {
        let connection = id();
        let _guard = ConnectionGuard(events.clone(), server, connection);
        http2::serve(stream, connection, server, local, peer, encrypted, grant.into(), events, metrics, Arc::downgrade(&lease), settings, None).await;
        return;
    }
    let Some(AcceptedHttp {
        active, prefix, idle_state, stop_socket, mut socket_cancel, mut ending, guard: connection_guard,
    }) = accepted else { return };
    let connection = connection_guard.2;
    let relaxed = grant.has_validation_flag(validation::RELAXED);
    let (serving, mut in_handler) = watch::channel(false);
    let first = prefix.clone();
    let header_deadline = idle_state.header_deadline;
    let response_state = idle_state.clone();
    let idle_prefix = prefix.clone();
    let idle_active = Arc::downgrade(&active);
    let mut cancel = grant.cancel.subscribe();
    let mut stop = grant.stop_accepting.subscribe();
    // An ordinary close drains in-flight replies. Revocation always wins.
    macro_rules! drive_connection {
        ($conn:ident) => {{
            use std::future::Future;
            tokio::pin!($conn);
            let mut idle_deadline: Option<(u64, u64, Pin<Box<tokio::time::Sleep>>)> = None;
            tokio::select! {
                biased;
                _ = cancelled(&mut cancel) => false,
                _ = cancelled(&mut socket_cancel) => false,
                _ = async {
                    tokio::select! {
                        _ = cancelled(&mut stop) => {},
                        _ = cancelled(&mut ending) => {},
                    }
                    // Node leaves the selected response headers intact when
                    // server.close() is called from inside its handler.
                    let _ = tokio::time::timeout(IO_TIMEOUT, in_handler.wait_for(|busy| !*busy)).await;
                } => {
                    $conn.as_mut().graceful_shutdown();
                    tokio::select! {
                        biased;
                        _ = cancelled(&mut cancel) => {},
                        _ = cancelled(&mut socket_cancel) => {},
                        _ = tokio::time::timeout(IO_TIMEOUT, &mut $conn) => {},
                    }
                    false
                },
                timed_out = std::future::poll_fn(|cx| {
                    if let Poll::Ready(result) = $conn.as_mut().poll(cx) {
                        let send_408 = result.is_err_and(|e| e.is_timeout())
                            && !(idle_state.response_drained.load(Ordering::Acquire)
                                && matches!(&*idle_prefix.lock().unwrap_or_else(|e| e.into_inner()),
                                    chunked::Capture::Start | chunked::Capture::Fixed(0)));
                        return Poll::Ready(send_408);
                    }
                    // Poll Hyper first so new input wins a deadline tie.
                    // Incomplete headers and bodies keep their normal limits.
                    let ms = idle_state.millis.load(Ordering::Acquire);
                    let generation = idle_state.activity.load(Ordering::Relaxed);
                    if ms == 0 || !idle_state.flushed.load(Ordering::Acquire)
                        || idle_active.strong_count() != 1
                        || !matches!(&*idle_prefix.lock().unwrap_or_else(|e| e.into_inner()),
                            chunked::Capture::Start | chunked::Capture::Fixed(0))
                    {
                        idle_deadline = None;
                        return Poll::Pending;
                    }
                    if !matches!(&idle_deadline, Some((g, duration, _)) if *g == generation && *duration == ms) {
                        idle_deadline = Some((generation, ms, Box::pin(tokio::time::sleep(Duration::from_millis(ms)))));
                    }
                    if let Some((_, _, deadline)) = &mut idle_deadline {
                        if deadline.as_mut().poll(cx).is_ready() {
                            return Poll::Ready(false);
                        }
                    }
                    Poll::Pending
                }) => timed_out,
            }
        }};
    }
    let weak = Arc::downgrade(&lease);
    let io = Arc::new(Mutex::new(stream));
    let response_io = io.clone();
    let activity = Arc::downgrade(&active);
    let casing = Some(field_case::Writer::default());
    let names = casing.as_ref().map(|writer| writer.names.clone());
    let request_idle = idle_state.clone();
    let svc = service_fn(move |req: Request<Incoming>| {
        let response_idle = request_idle.clone();
        response_idle.busy();
        response_idle.response_ready.store(false, Ordering::Release);
        response_idle.response_drained.store(false, Ordering::Release);
        let writer = if req.version() == hyper::Version::HTTP_11 {
            let mut stream = HttpTransport::new(response_io.clone(), Prefix::default());
            stream.idle_state = Some(response_state.clone());
            Some(Box::new(stream) as Box<dyn AsyncWrite + Send + Unpin>)
        } else {
            None
        };
        // Claim the request before returning the parser to an idle boundary.
        let busy = active.clone();
        let prefix = first.lock().unwrap_or_else(|e| e.into_inner()).request(req.headers(),relaxed);
        let serving = serving.clone();
        serving.send_replace(true);
        let field_names = names.clone();
        let close_on_abort = Some(stop_socket.clone());
        let mut grant: RequestGrant = grant.clone().into();
        grant.idle = Some(request_idle.clone());
        let events = events.clone();
        let metrics = metrics.clone();
        let lease = weak.clone();
        async move {
            let response = service(
                req, None, None, close_on_abort, busy, writer, prefix, field_names,
                connection, server, local, peer, encrypted, grant, events, metrics, lease,
            ).await;
            response_idle.response_ready.store(true, Ordering::Release);
            serving.send_replace(false);
            Ok::<_, Infallible>(response)
        }
    });
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(header_deadline)
        .keep_alive(true)
        .max_buf_size(16384)
        .title_case_headers(true)
        .half_close(false);
    let timed_out = {
        let mut transport = HttpTransport::new(io.clone(), prefix);
        transport.active = activity;
        transport.idle_state = Some(idle_state.clone());
        transport.relaxed = relaxed;
        transport.casing = casing;
        let conn = builder
            .serve_connection(TokioIo::new(transport), svc)
            .with_upgrades();
        drive_connection!(conn)
    };
    if timed_out {
        let mut stream = HttpTransport::new(io, Prefix::default());
        let reply = async {
            stream.write_all(b"HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n").await?;
            stream.shutdown().await
        };
        tokio::select! {
            biased;
            _ = cancelled(&mut cancel) => {},
            _ = tokio::time::timeout(IO_TIMEOUT, reply) => {},
        }
    }
}
struct Listener {
    reference: Weak<NetworkRef>,
    #[cfg(target_os = "linux")]
    unix: Option<Weak<unix::Pin>>,
    tcp: Option<(SocketAddr, Weak<tokio::net::TcpListener>)>,
    grant: Arc<ListenerGrant>,
    /// Dynamic SNI resolver for a raw TCP TLS listener. `None` for HTTP,
    /// plaintext and Unix listeners, which keep the single-identity config.
    resolver: Option<Arc<contexts::Resolver>>,
    tickets: Option<Arc<tickets::Switch>>,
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
    dual_stack: bool,
    listener_limit: usize,
    reserved: HashMap<u64, bound::Held<bound::TcpBinding>>,
    released: std::collections::VecDeque<SocketAddr>,
    #[cfg(target_os = "linux")]
    unix_reserved: HashMap<u64, bound::Held<unix::Reservation>>,
    listeners: HashMap<u64, Listener>,
    ticket_domains: tickets::Domains,
    hellos: HashMap<u64, hello::Reply>,
    raw_tls: HashMap<u64, accepted::Gate>,
    requests: HashMap<u64, RequestSlot>,
    connections: HashMap<u64, ConnectionControl>,
    draining: HashSet<u64>,
}
impl NodeServer {
    pub fn new(
        runtime: Handle,
        permissions: Arc<DynamicPermissionEngine>,
        ctx: ExecutionContext,
        endpoint: Option<SocketAddr>,
        self_dial: bool,
        dual_stack: bool,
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
            dual_stack,
            reserved: HashMap::new(),
            released: Default::default(),
            #[cfg(target_os = "linux")]
            unix_reserved: HashMap::new(),
            listener_limit: if self_dial { 16 } else { 1 },
            listeners: HashMap::new(),
            ticket_domains: tickets::Domains::default(),
            hellos: HashMap::new(),
            raw_tls: HashMap::new(),
            requests: HashMap::new(),
            connections: HashMap::new(),
            draining: HashSet::new(),
        }
    }
    pub(super) fn paired_ipv6(&self, addr: SocketAddr) -> bool {
        self.dual_stack && addr.is_ipv6() && addr.ip().is_loopback()
    }

    /// The standalone replacement may reclaim a single live loopback
    /// listener. Never derive a port grant from guest environment variables.
    #[cfg(target_os = "linux")]
    pub(super) fn replacement_listener(&self) -> Option<SocketAddr> {
        if self.listeners.len() != 1 {
            return None;
        }
        let addr = self.listeners.values().next()?.tcp.as_ref()?.0;
        if self.endpoint?.ip() != addr.ip() || !addr.ip().is_loopback() {
            return None;
        }
        self.own_listener(addr).map(|_| addr)
    }

    // Pin the actual bound socket through the connect handshake so another
    // process cannot replace it between checking ownership and dialing.
    pub(super) fn own_listener(&self, addr: SocketAddr) -> Option<Arc<tokio::net::TcpListener>> {
        self.listeners.values().find_map(|entry| {
            let (local, socket) = entry.tcp.as_ref()?;
            if *local == addr && !*entry.grant.stop_accepting.borrow() && entry.grant.valid() {
                socket.upgrade()
            } else {
                None
            }
        })
    }

    fn accept_tls(&self, tls: bool, raw: bool, h2: bool) -> Result<Option<TlsAcceptor>, String> {
        Ok(self.accept_tls_with(tls, raw, h2, Vec::new(), None, None)?.0)
    }

    pub(super) fn upgrade_acceptor(&self, protocols: Vec<Vec<u8>>) -> Result<TlsAcceptor, String> {
        let (acceptor, _) = self.accept_tls_with(true, true, false, protocols, None, None)?;
        acceptor.ok_or_else(|| "EACCES: TLS identity not installed".into())
    }

    /// Build the TLS acceptor and, for a raw TCP listener, the dynamic SNI
    /// resolver handle that `tls_context_set` mutates. The resolver keeps the
    /// original single-identity configuration as its fallback, so a listener
    /// with no installed contexts behaves exactly as before.
    fn accept_tls_with(
        &self,
        tls: bool,
        raw: bool,
        h2: bool,
        protocols: Vec<Vec<u8>>,
        tickets: Option<Arc<tickets::Switch>>,
        version: Option<&str>,
    ) -> Result<(Option<TlsAcceptor>, Option<Arc<contexts::Resolver>>), String> {
        if !tls {
            return Ok((None, None));
        }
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
        let mut cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
            super::node_io::finished::provider(),
        ))
        .with_protocol_versions(super::node_io::tls_versions(version))
        .map_err(|_| "EINVAL: TLS version")?
        .with_no_client_auth()
        .with_single_cert(cert, key)
        .map_err(|_| "EINVAL: TLS identity")?;
        if h2 {
            cfg.alpn_protocols = vec![b"h2".to_vec()];
        } else if !raw {
            cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        } else {
            cfg.alpn_protocols = protocols;
        }
        if let Some(provider) = tickets {
            cfg.ticketer = provider;
            cfg.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
        }
        let resolver = if raw {
            let fallback = cfg.cert_resolver.clone();
            let resolver = Arc::new(contexts::Resolver::new(fallback));
            cfg.cert_resolver = resolver.clone();
            Some(resolver)
        } else {
            None
        };
        Ok((Some(TlsAcceptor::from(Arc::new(cfg))), resolver))
    }

    /// Install or clear one SNI context on a raw TCP TLS listener. Only the
    /// host-resolved identity reaches this method; the application supplies a
    /// digest that `resolve_identity` already matched against host config.
    pub(super) fn set_tls_context(
        &self,
        listener: u64,
        pattern: Option<&str>,
        identity: Arc<rustls::sign::CertifiedKey>,
    ) -> Result<(), String> {
        let entry = self
            .listeners
            .get(&listener)
            .filter(|entry| entry.grant.valid() && !*entry.grant.stop_accepting.borrow())
            .ok_or("EACCES: listener unavailable")?;
        let resolver = entry
            .resolver
            .as_ref()
            .ok_or("EACCES: SNI contexts require a raw TCP TLS listener")?;
        // Do not accept resumptions across a change of identity or SNI routing.
        if let Some(switch) = &entry.tickets {
            switch.disable();
        }
        resolver.set(pattern, identity)
    }

    pub(super) fn raw_tls_decision(&mut self, token: u64, allow: bool) -> bool {
        let Some(gate) = self.raw_tls.get(&token) else { return false };
        if allow && gate.borrow().is_some() {return false;}
        gate.send(Some(allow)).is_ok()
    }

    pub(super) fn reply_hello(
        &mut self,
        token: u64,
        index: Option<usize>,
        identity: Option<Arc<rustls::sign::CertifiedKey>>,
    ) -> bool {
        let Some(reply) = self.hellos.remove(&token) else { return false };
        match index {
            Some(index) => reply.send(hello::Choice { index, identity }).is_ok(),
            None => true, // dropping the sender rejects this handshake
        }
    }

    pub(super) fn rotate_tickets(&mut self, listener: u64, keys: &[u8]) -> Result<(), String> {
        let switch = self
            .listeners
            .get(&listener)
            .filter(|entry| entry.grant.valid() && !*entry.grant.stop_accepting.borrow())
            .and_then(|entry| entry.tickets.as_ref())
            .ok_or("EACCES: no active raw TLS listener")?;
        switch.rotate(self.ticket_domains.select(keys)?)
    }

    pub fn listen(
        &mut self,
        host: &str,
        port: u16,
        tls: bool,
        raw: Option<Acceptor>,
        h2: bool,
        timeouts: [u64; 2],
        validation: u64,
        reservation: Option<u64>,
        protocols: Vec<Vec<u8>>,
        callback: bool,
        trace: bool,
        ticket_keys: Option<Vec<u8>>,
        version: Option<&str>,
        h2_options: &Value,
    ) -> Result<Value, String> {
        if callback && (!tls || raw.is_none() || h2 || !protocols.is_empty()) {
            return Err("EINVAL: ALPN callback requires raw TLS without protocol list".into());
        }
        let header_deadline = timeouts.into_iter().filter(|v| *v != 0)
            .map(Duration::from_millis).fold(IO_TIMEOUT, Duration::min);
        if self.metrics.event_overflow.load(Ordering::Acquire) {
            return Err("EIO: event queue failed".into());
        }
        let ip: std::net::IpAddr = host
            .parse()
            .map_err(|_| "EINVAL: numeric loopback listener required")?;
        let binding = reservation.map(|key| self.take_tcp(key)).transpose()?;
        let requested = binding.as_ref().map_or(SocketAddr::new(ip, port), |b| b.scope);
        let ip = requested.ip();
        let port = requested.port();
        if port != 0 && self.own_listener(requested).is_some() {
            return Err("EADDRINUSE: listener in use".into());
        }
        // Keep the IPv4 listener alive through bind. An ephemeral grant never
        // authorizes selecting a free, unrelated fixed port on the other family.
        let _mirror = if self.paired_ipv6(requested) && port != 0 {
            let v4 = SocketAddr::from(([127, 0, 0, 1], port));
            Some(self.own_listener(v4).ok_or("EACCES: no matching IPv4 listener")?)
        } else {
            None
        };
        let scope = if self.paired_ipv6(requested) {
            "[::1]:0".to_owned()
        } else if self.endpoint == Some(requested) {
            requested.to_string()
        } else {
            return Err("EACCES: listener endpoint not granted".into());
        };
        if !ip.is_loopback()
            || !self
                .permissions
                .evaluate(
                    &self.ctx,
                    LISTEN_CAPABILITY,
                    Some(&scope),
                    None,
                    false,
                )
                .allowed
        {
            return Err("EACCES: listener endpoint not granted".into());
        }
        if self.listeners.len() >= self.listener_limit {
            return Err("EMFILE: listener budget".into());
        }
        let settings = h2.then(|| crate::node_hpack::settings::Settings::decode(h2_options, true)).transpose()?;
        let tickets = if let Some(keys) = ticket_keys {
            if !tls || raw.is_none() || h2 {
                return Err("EINVAL: ticket keys require raw TLS".into());
            }
            Some(Arc::new(tickets::Switch::new(
                self.ticket_domains.select(&keys)?,
            )))
        } else {
            None
        };
        let (tls, resolver) =
            self.accept_tls_with(tls, raw.is_some(), h2, protocols, tickets.clone(), version)?;
        let kind = if raw.is_some() { "tcp.listener" } else { "http.listener" };
        let grant = self.tcp_grant(scope, validation, kind)?;
        // std::net::TcpListener uses a platform default backlog (128 on this
        // Linux baseline). Explicit backlog matches the audited admission cap.
        // OS may clamp it; never expands the active connection quota.
        let socket = if let Some(binding) = binding {
            binding.socket
        } else {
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
        };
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
        let listener = Arc::new(listener);
        let sid = id();
        let reference=Arc::new(NetworkRef::new(&self.metrics));
        self.listeners.insert(
            sid,
            Listener {
                reference:Arc::downgrade(&reference),
                #[cfg(target_os = "linux")]
                unix: None,
                tcp: Some((local, Arc::downgrade(&listener))),
                grant: grant.clone(),
                resolver,
                tickets,
            },
        );
        let events = self.events.clone();
        let metrics = self.metrics.clone();
        metrics.active_listeners.fetch_add(1, Ordering::AcqRel);
        let bound = BoundListener {
            socket: listener,
            guard: Arc::new(ListenerGuard {
                _reference:reference,
                metrics: metrics.clone(),
                events: events.clone(),
                listener: sid,
                grant: grant.clone(),
            }),
        };
        self.runtime.spawn(async move{
            let listener = bound;
            let mut stop = grant.stop_accepting.subscribe();
            let mut cancel=grant.cancel.subscribe();let mut overflow=events.overflow.subscribe();
            loop{
                let accepted=tokio::select!{biased;_=cancelled(&mut stop)=>break,_=cancelled(&mut cancel)=>break,_=cancelled(&mut overflow)=>{grant.cancel.send_replace(true);break},r=listener.socket.accept()=>r};
                let Ok((stream,peer))=accepted else{break};
                if !grant.valid(){break}
                metrics.accepted_sockets.fetch_add(1,Ordering::Relaxed);
                let Ok(lease)=SocketLease::admit(&metrics) else{drop(stream);continue};
                let grant=grant.clone();let events=events.clone();let metrics=metrics.clone();let tls=tls.clone();let raw=raw.clone().map(|r| (r, listener.guard.clone()));
                if stream.set_nodelay(true).is_err(){continue}
                let accepted = if !h2 && raw.is_none() && tls.is_none() {
                    register_http(&events, &grant, sid, Some(local), Some(peer), false, None, header_deadline)
                } else {
                    None
                };
                tokio::spawn(async move{
                    if raw.is_some(){lease.attach(&stream);}
                    let metadata = || json!({
                        "server": sid, "remoteAddress":peer.ip().to_string(), "remotePort":peer.port(),
                        "remoteFamily": if peer.is_ipv4(){"IPv4"}else{"IPv6"},
                        "localAddress":local.ip().to_string(), "localPort": local.port(),
                        "localFamily":if local.is_ipv4(){"IPv4"}else{"IPv6"},
                    });
                    if let Some(tls)=tls{
                        let mut c=grant.cancel.subscribe();
                        let stream = super::node_io::trace::Transport::incoming(
                            stream, raw.as_ref().map(|(acceptor,_)|acceptor), &lease, trace,
                        );
                        let handshake_started=std::time::Instant::now();
                        let mut connection = if raw.is_some() {
                            let Ok(mut tcp) = accepted::Guard::new(sid, metadata(), &events) else {return};
                            tokio::select! {
                                biased;
                                _ = cancelled(&mut c) => return,
                                allow = tokio::time::timeout(Duration::from_secs(5), tcp.accepted()) => {
                                    if !matches!(allow, Ok(true)) { return; }
                                }
                            }
                            Some(tcp)
                        } else { None };
                        let mut token = None;
                        let accepted = {
                            let handshake = async {
                                if callback {
                                    hello::accept(tls, stream, &events, sid, &mut token).await
                                } else {
                                    tls.accept(stream).await
                                }
                            };
                            tokio::select! {
                                biased;
                                _ = cancelled(&mut c) => None,
                                _ = accepted::cancelled(&mut connection) => None,
                                result = tokio::time::timeout(Duration::from_secs(5), super::node_io::finished::measure(contexts::with_leaf(handshake))) => result.ok(),
                            }
                        };
                        let Some(((Ok(stream), leaf, sigalgs), finished)) = accepted else {
                            if let Some(token) = token {
                                let _ = events.send(Event::HelloFailed(sid, token));
                            }
                            return;
                        };
                        if h2 && stream.get_ref().1.alpn_protocol() != Some(b"h2") { return; }
                        let handshake_ns=handshake_started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
                        metrics.tls_handshakes.fetch_add(1,Ordering::Relaxed);
                        metrics.tls_handshake_ns.fetch_add(handshake_ns,Ordering::Relaxed);
                        metrics.tls_handshake_max_ns.fetch_max(handshake_ns,Ordering::Relaxed);
                        if let Some((acceptor, guard)) = raw {
                            if grant.valid() {
                                let mut info = metadata();
                                let tls = stream.get_ref().1;
                                info["servername"] = json!(tls.server_name());
                                if let Some(tcp) = &connection {info["rawToken"] = json!(tcp.token);}
                                if let Some(token) = token { info["helloToken"] = json!(token); }
                                if let Some(leaf) = leaf {
                                    use base64::{engine::general_purpose::STANDARD, Engine};
                                    info["localLeaf"] = json!(STANDARD.encode(leaf.as_ref()));
                                }
                                info["sharedSigalgs"] = json!(sigalgs);
                                super::node_io::describe_tls(&mut info, tls);
                                finished.publish(&mut info);
                                acceptor.serve(guard, id(), stream, LISTEN_CAPABILITY, &grant.scope, lease, info).await;
                            }
                        } else {
                            let name = stream.get_ref().1.server_name().map(str::to_owned);
                            let accepted = if h2 { None } else {
                                register_http(&events, &grant, sid, Some(local), Some(peer), true, name, header_deadline)
                            };
                            serve(stream,settings,sid,Some(local),Some(peer),true,accepted,grant,events,metrics,lease).await;
                        }
                    } else if let Some((acceptor, guard)) = raw {
                        if grant.valid() {
                            acceptor.serve(guard, id(), stream, LISTEN_CAPABILITY, &grant.scope, lease, metadata()).await;
                        }
                    } else {
                        serve(stream,settings,sid,Some(local),Some(peer),false,accepted,grant,events,metrics,lease).await
                    }
                });
            }
        });
        Ok(
            json!({"id":sid,"address":local.ip().to_string(),"port":local.port(),"family":if local.is_ipv4(){"IPv4"}else{"IPv6"}}),
        )
    }
    pub fn reference(&self, id:u64, active:bool) {
        if let Some(guard)=self.listeners.get(&id).and_then(|s|s.reference.upgrade()) {
            guard.set(active);
        }
    }
    pub fn close(&mut self, id: u64) -> bool {
        if let Some(listener) = self.listeners.get(&id) {
            listener.grant.stop_accepting.send_replace(true);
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
        defer: bool,
        idle_ms: u64,
    ) -> Result<Option<UpgradeTicket>, String> {
        let slot = self
            .requests
            .get_mut(&id)
            .filter(|r| r.valid())
            .ok_or("EACCES: response unavailable")?;
        if slot.head.is_none() || slot.pending_head.is_some() {
            return Err("EINVAL: headers already sent".into());
        }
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
        let mut names = field_case::Names::default();
        let mut size = 0usize;
        for pair in pairs {
            let key = pair[0].as_str().ok_or("EINVAL: header name")?;
            let value = pair[1].as_str().ok_or("EINVAL: header value")?;
            size = size.saturating_add(key.len() + value.len() + 4);
            if size > 16384 {
                return Err("EFBIG: response headers".into());
            }
            let spelling = key;
            let key = hyper::header::HeaderName::from_bytes(key.as_bytes())
                .map_err(|_| "EINVAL: header name")?;
            let bytes = value
                .chars()
                .map(|c| u8::try_from(c as u32).map_err(|_| "EINVAL: header value"))
                .collect::<Result<Vec<_>, _>>()?;
            let mut bytes = bytes;
            let original = if slot.raw_trailers.is_some() && slot.grant.listener.as_ref()
                .is_some_and(|g| g.has_validation_flag(validation::RELAXED))
                && validation::ordinary(&key) && bytes.iter().copied().any(validation::extra) {
                let original = bytes.clone();
                for b in &mut bytes {
                    if validation::extra(*b) { *b=b'?'; }
                }
                Some(original)
            } else { None };
            names.push(spelling, original);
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
            let mut value = value;
            if slot.reset.is_some() { crate::node_hpack::mark(&key, &mut value, pair[2]==true); }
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
                flush: None,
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
                scope: slot.grant.listener.as_ref().ok_or("EINVAL: missing listener")?.scope.clone(),
                parent: slot.grant.cancel.subscribe(),
                lease: slot.lease.upgrade().ok_or("ECONNRESET: socket ended")?,
            })
        } else {
            None
        };
        if let Some(idle) = &slot.grant.idle {
            idle.millis.store(idle_ms, Ordering::Release);
        }
        // Queue a validated header until flushHeaders, the first write, or end.
        // Hyper can then transmit headers and the first payload in the same poll.
        let flush = !defer || ticket.is_some() || rejection.is_some();
        if let Some(parent) = &slot.h2 {
            let order=pairs.iter().filter_map(|pair|pair[0].as_str().map(str::to_ascii_lowercase)).collect::<Vec<_>>();
            parent.marks.send(parent.id,&order,&out,false);
        }
        slot.pending_head = Some(ReplyHead { names, status, headers: out, rejection });
        if flush {
            self.flush_head(id)?;
        }
        Ok(ticket)
    }
    pub fn flush_head(&mut self, id: u64) -> Result<(), String> {
        let slot = self.requests.get_mut(&id).filter(|r| r.valid())
            .ok_or("EACCES: response unavailable")?;
        if let Some(head) = slot.pending_head.take() {
            slot.head.take().ok_or("EINVAL: missing header sender")?
                .send(head).map_err(|_| "ECONNRESET: response ended")?;
        }
        Ok(())
    }
    pub fn active(&self, id: u64) -> bool {
        self.requests.get(&id).is_some_and(RequestSlot::valid)
    }
    pub fn write(&self, id: u64, cb: u64, bytes: &[u8]) -> bool {
        let Some(slot) = self
            .requests
            .get(&id)
            .filter(|r| r.valid() && (r.head.is_none() || r.pending_head.is_some()))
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
            flush: None,
            bytes: bytes.to_vec(),
            metrics: self.metrics.clone(),
            cb,
        })
        .is_ok()
    }
    pub fn information(&self, id: u64, status: u64, pairs: &Value) -> Result<(), String> {
        let slot = self.requests.get(&id).filter(|slot| slot.valid())
            .ok_or("EACCES: request unavailable")?;
        if slot.head.is_none() || slot.pending_head.is_some() {
            return Err("ERR_HTTP_HEADERS_SENT: final response already committed".into());
        }
        if !(100..200).contains(&status) || status == 101 {
            return Err("EINVAL: invalid informational status".into());
        }
        let reason = match status {
            100 => "Continue",
            102 => "Processing",
            103 => "Early Hints",
            _ => "unknown",
        };
        let mut headers = hyper::HeaderMap::new();
        let mut bytes = format!("HTTP/1.1 {status} {reason}\r\n").into_bytes();
        let pairs = pairs.as_array().ok_or("EINVAL: informational headers")?;
        if pairs.len() > 100 {
            return Err("EFBIG: informational header count".into());
        }
        for pair in pairs {
            let name = pair[0].as_str().ok_or("EINVAL: field name")?;
            let text = pair[1].as_str().ok_or("EINVAL: field value")?;
            if bytes.len() + name.len() + text.len() + 6 > 16384 {
                return Err("EFBIG: informational response".into());
            }
            let field = hyper::header::HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| "EINVAL: invalid informational name")?;
            if field == hyper::header::CONTENT_LENGTH || field == hyper::header::TRANSFER_ENCODING {
                return Err("EINVAL: informational response framing".into());
            }
            let value = text.chars().map(|c| u8::try_from(c as u32))
                .collect::<Result<Vec<_>, _>>().map_err(|_| "EINVAL: invalid field")?;
            let checked = hyper::header::HeaderValue::from_bytes(&value).map_err(|_| "EINVAL: invalid field")?;
            if slot.reset.is_some() {
                let mut checked = checked;
                crate::node_hpack::mark(&field, &mut checked, pair[2]==true);
                headers.append(field, checked);
            }
            bytes.extend_from_slice(name.as_bytes());
            bytes.extend_from_slice(b": ");
            bytes.extend_from_slice(&value);
            bytes.extend_from_slice(b"\r\n");
        }
        bytes.extend_from_slice(b"\r\n");
        let permit = slot.interim.as_ref().ok_or("ENOTSUP: HTTP/1.1 required")?
            .try_reserve().map_err(|_| "ENOBUFS: interim response queue")?;
        if let Some(parent) = &slot.h2 {
            parent.marks.interim(parent.id);
        }
        permit.send(Interim { bytes, status: status as u16, headers });
        Ok(())
    }
    pub fn destroy_connection(&self, id: u64) {
        if let Some(connection) = self.connections.get(&id) {
            // Flush stream cancellations before GOAWAY closes the transport.
            for parent in self.requests.values().filter_map(|r| r.h2.as_ref()) {
                if parent.connection == id {
                    parent.sender.lock().unwrap_or_else(|e| e.into_inner())
                        .send_reset(h2::Reason::CANCEL);
                }
            }
            connection.stop.send_replace(true);
        }
    }
    pub fn end_connection(&self, id: u64) {
        if let Some(connection) = self.connections.get(&id) {
            connection.drain.send_replace(true);
        }
    }
    pub fn http_inactivity(&self, connection_id: u64, server_id: u64) -> Option<u64> {
        let control = self.connections.get(&connection_id)?;
        if control.server != server_id {
            return None;
        }
        let (_, idle) = control.http_idle.as_ref()?;
        let grant = idle.grant.upgrade()?;
        if !grant.valid()
            || idle.retiring.load(Ordering::Acquire)
            || *control.stop.borrow()
            || control.stop.is_closed()
            || control.active.strong_count() == 0
        {
            return None;
        }
        let last_io = idle.last_io.lock().unwrap_or_else(|e| e.into_inner());
        Some(last_io.as_ref()?.elapsed().as_millis().min(u64::MAX as u128) as u64)
    }
    pub fn get_connections(&self, server: u64) -> usize {
        // The listener goes away before its last keep-alive connection.
        // Count transports in this host, including the drain interval.
        if !self.draining.contains(&server)
            && !self.listeners.get(&server).is_some_and(|entry| entry.grant.valid())
        {
            return 0;
        }
        self.connections.values().filter(|control| control.server == server).count()
    }
    pub fn close_connections(&self, server: u64, idle_only: bool) {
        for control in self.connections.values() {
            if control.server != server {
                continue;
            }
            if !idle_only {
                control.stop.send_replace(true);
                continue;
            }
            if let Some((prefix, idle)) = &control.http_idle {
                let capture = prefix.lock().unwrap_or_else(|e| e.into_inner());
                if control.active.strong_count() == 1
                    && matches!(&*capture, chunked::Capture::Start | chunked::Capture::Fixed(0))
                    && (idle.activity.load(Ordering::Acquire) == 0
                        || idle.flushed.load(Ordering::Acquire))
                {
                    idle.retiring.store(true, Ordering::Release);
                    control.stop.send_replace(true);
                }
            } else if control.active.strong_count() <= 1 {
                control.stop.send_replace(true);
            }
        }
    }
    pub fn end(&mut self, id: u64, fields: &Value) -> Result<bool, String> {
        if let Some(r) = self.requests.get_mut(&id).filter(|r| r.valid()) {
            if let Some(pairs) = fields.as_array().filter(|pairs| !pairs.is_empty()) {
                if pairs.len() > 100 {
                    return Err("EFBIG: trailer count".into());
                }
                let mut output = hyper::HeaderMap::new();
                let mut raw = Vec::new();
                let mut size = 0;
                for pair in pairs {
                    let name = pair[0].as_str().ok_or("EINVAL: trailer name")?;
                    let value = pair[1].as_str().ok_or("EINVAL: trailer value")?;
                    size += name.len() + value.len() + 4;
                    if size > 16384 {
                        return Err("EFBIG: trailer size".into());
                    }
                    let key = hyper::header::HeaderName::from_bytes(name.as_bytes())
                        .map_err(|_| "EINVAL: trailer name")?;
                    let bytes = value.chars().map(|c| u8::try_from(c as u32))
                        .collect::<Result<Vec<_>, _>>().map_err(|_| "EINVAL: trailer value")?;
                    let val = hyper::header::HeaderValue::from_bytes(&bytes)
                        .map_err(|_| "EINVAL: trailer value")?;
                    if r.raw_trailers.is_some() {
                        // Keep the same field exclusions as Hyper's H1 encoder.
                        use hyper::header::*;
                        if !matches!(key, AUTHORIZATION | CACHE_CONTROL | CONTENT_ENCODING
                            | CONTENT_LENGTH | CONTENT_RANGE | CONTENT_TYPE | HOST | MAX_FORWARDS
                            | SET_COOKIE | TRAILER | TRANSFER_ENCODING | TE | CONNECTION | UPGRADE) {
                            raw.extend_from_slice(name.as_bytes());
                            raw.extend_from_slice(b": ");
                            raw.extend_from_slice(val.as_bytes());
                            raw.extend_from_slice(b"\r\n");
                        }
                    } else {
                        let mut val=val;
                        if r.reset.is_some() { crate::node_hpack::mark(&key, &mut val, pair[2]==true); }
                        output.append(key, val);
                    }
                }
                if let Some(fields) = &r.raw_trailers {
                    *fields.lock().unwrap_or_else(|e| e.into_inner()) = raw;
                } else {
                    *r.trailers.lock().unwrap_or_else(|e| e.into_inner()) = Some(output);
                }
            }
            r.output.take();
            Ok(true)
        } else {
            Ok(false)
        }
    }
    pub fn abort(&mut self, id: u64, reason: u32) -> bool {
        if let Some(r) = self.requests.remove(&id) {
            if let Some(reset) = r.reset { reset.store(u64::from(reason) + 1, Ordering::Release); }
            if let Some(stop) = r.close_on_abort {
                stop.send_replace(true);
            }
            r.abort.send_replace(true);
            true
        } else {
            false
        }
    }
    pub fn read_upload(&self, id: u64) -> bool {
        self.requests.get(&id).filter(|slot| slot.valid())
            .and_then(|slot| slot.read_credit.as_ref())
            .is_some_and(|tx| tx.try_send(()).is_ok())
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
            .and_then(BodyInput::take)
    }
    pub fn drain(&mut self, out: &mut Vec<Value>) {
        self.prune_reservations();
        let first = out.len();
        for _ in 0..EVENT_LIMIT {
            let Ok(event) = self.rx.try_recv() else { break };
            match event {
                Event::RawConnection(server, token, info, gate) => {
                    if !gate.is_closed() && self.listeners.get(&server).is_some_and(|s| s.grant.valid()) {
                        self.raw_tls.insert(token, gate);
                        out.push(json!(["tls_raw", server, info]));
                    }
                }
                Event::RawClosed(server, token) => {
                    self.raw_tls.remove(&token);
                    out.push(json!(["tls_raw_closed", server, token]));
                }
                Event::ClientHello(server, token, info, reply) => {
                    if !reply.is_closed() && self.listeners.get(&server).is_some_and(|s| s.grant.valid()) {
                        self.hellos.insert(token, reply);
                        out.push(json!(["tls_hello", server, info]));
                    }
                }
                Event::HelloFailed(server, token) => {
                    self.hellos.remove(&token);
                    out.push(json!(["tls_hello_failed", server, token]));
                }
                Event::Connection(server, id, info, control) => {
                    self.connections.insert(id, control);
                    if !info.is_null() && self.listeners.get(&server).is_some_and(|s| s.grant.valid()) {
                        out.push(json!(["http_connection", server, [id, info]]));
                    }
                }
                Event::Http2Control(server, id, settings, grant) => {
                    if grant.valid() {
                        out.push(json!(["http2_control", server, [id, settings]]));
                    }
                }
                Event::ConnectionClosed(server, id) => {
                    self.connections.remove(&id);
                    out.push(json!(["http_disconnected", server, id]));
                    if self.draining.contains(&server)
                        && !self.connections.values().any(|c| c.server == server)
                    {
                        self.draining.remove(&server);
                        out.push(json!(["listener_closed", server, null]));
                    }
                }
                Event::Trailers(id, values, sensitive) => {
                    if self.requests.get(&id).is_some_and(RequestSlot::valid) {
                        out.push(json!(["http_trailers", id, {"raw":values,"sensitive":sensitive}]));
                    }
                }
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
                Event::Data(id, n) => {
                    if self.requests.get(&id).is_some_and(RequestSlot::valid) {
                        out.push(json!(["http_data", id, n]));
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
                    // server.close() stops accepting immediately but the
                    // JS server still owns its connections until they close.
                    if self.connections.values().any(|c| c.server == id) {
                        self.draining.insert(id);
                    } else {
                        out.push(json!(["listener_closed", id, null]));
                    }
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

#[cfg(test)]
mod event_tests {
    use super::*;

    #[tokio::test]
    async fn http2_response_keeps_credited_data_until_consumed_or_cancelled() {
        enum End {
            Eof,
            Abort,
            Revoke,
            Timeout,
        }
        // Interrupt both wait points: JS has not yet taken the bytes, or
        // it has consumed the first frame but has not asked for another.
        for (end, consumed) in [
            (End::Eof, true),
            (End::Abort, false),
            (End::Abort, true),
            (End::Revoke, false),
            (End::Revoke, true),
            (End::Timeout, false),
            (End::Timeout, true),
        ] {
            let (tx, mut rx) = mpsc::channel(2);
            let events = Events {
                tx,
                wake: Arc::new(Wake::default()),
                metrics: Arc::new(Metrics::default()),
                overflow: watch::channel(false).0,
            };
            let (credit, requests) = mpsc::channel(1);
            let (done, completion) = oneshot::channel();
            let input = Arc::new(Mutex::new(None));
            events
                .metrics
                .active_http_requests
                .store(1, Ordering::Release);
            let guard = RequestGuard {
                after_reads: Some(done),
                _busy: Arc::new(()),
                id: 7,
                referenced: Some(events.metrics.clone()),
                events: events.clone(),
                finished: false,
                input: input.clone(),
            };
            credit.try_send(()).unwrap();
            guard.finish();
            let body = http_body_util::Full::new(Bytes::from_static(b"body"));
            let read = read_upload(
                body,
                requests,
                Some(completion),
                7,
                events.clone(),
                input.clone(),
                None,
                UPLOAD_LIMIT,
            );
            let (grant, revoked) = watch::channel(false);
            let (stop, stopped) = watch::channel(false);
            let deadline = if matches!(end, End::Timeout) {
                Duration::from_millis(10)
            } else {
                IO_TIMEOUT
            };
            let mut upload = Box::pin(supervise_upload(read, revoked, stop.clone(), deadline));
            // Let the uploader run until blocked. The JS owner has not
            // drained the Data event or consumed its bytes yet.
            tokio::select! {
                biased;
                _ = &mut upload => panic!("completed before the application took the body"),
                event = rx.recv() => assert!(matches!(event, Some(Event::Data(7, 4)))),
            }
            assert!(rx.try_recv().is_err());
            assert_eq!(events.metrics.queued.load(Ordering::Acquire), 4);
            if consumed {
                let chunk = input.lock().unwrap().take().unwrap();
                assert_eq!(chunk.take().as_deref(), Some(&b"body"[..]));
                tokio::select! {
                    biased;
                    _ = &mut upload => panic!("response closed the request before the next read"),
                    _ = std::future::ready(()) => {}
                }
            }
            match end {
                End::Abort => {
                    stop.send_replace(true);
                }
                End::Revoke => {
                    grant.send_replace(true);
                }
                End::Timeout => {}
                End::Eof => credit.try_send(()).unwrap(),
            }
            tokio::time::timeout(Duration::from_secs(1), upload)
                .await
                .unwrap();
            assert_eq!(*stopped.borrow(), matches!(end, End::Abort | End::Timeout));
            assert_eq!(
                events.metrics.active_http_requests.load(Ordering::Acquire),
                0
            );
            if matches!(end, End::Eof) {
                assert!(matches!(rx.try_recv(), Ok(Event::Data(7, 0))));
            }
            assert!(matches!(rx.try_recv(), Ok(Event::Done(7, true))));
            assert!(input.lock().unwrap().is_none());
            assert_eq!(events.metrics.queued.load(Ordering::Acquire), 0);
        }
    }

    #[tokio::test]
    async fn http2_response_waits_for_credited_eof_only() {
        for (read, cancelled) in [(true, false), (false, false), (true, true)] {
            let (tx, mut rx) = mpsc::channel(2);
            let events = Events {
                tx,
                wake: Arc::new(Wake::default()),
                metrics: Arc::new(Metrics::default()),
                overflow: watch::channel(false).0,
            };
            let (credit, requests) = mpsc::channel(1);
            let (done, completion) = oneshot::channel();
            let input = Arc::new(Mutex::new(None));
            let guard = RequestGuard {
                after_reads: Some(done),
                _busy: Arc::new(()),
                id: 7,
                referenced: None,
                events: events.clone(),
                finished: false,
                input: input.clone(),
            };
            if read {
                assert!(credit.try_send(()).is_ok());
                assert!(credit.try_send(()).is_err());
            }
            // Deliberately finish before the upload task has been scheduled.
            if cancelled {
                drop(completion);
                guard.finish();
                assert!(matches!(rx.try_recv(), Ok(Event::Done(7, true))));
                continue;
            }
            guard.finish();
            assert!(rx.try_recv().is_err());
            let body = http_body_util::Empty::<Bytes>::new();
            let result = read_upload(
                body, requests, Some(completion), 7, events, input, None, UPLOAD_LIMIT,
            ).await;
            assert!(result.is_ok());
            if read {
                assert!(matches!(rx.try_recv(), Ok(Event::Data(7, 0))));
            }
            assert!(matches!(rx.try_recv(), Ok(Event::Done(7, true))));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn teardown_and_overflow_are_distinct() {
        for closed in [false, true] {
            let (tx, mut rx) = mpsc::channel(1);
            let events = Events {
                tx,
                wake: Arc::new(Wake::default()),
                metrics: Arc::new(Metrics::default()),
                overflow: watch::channel(false).0,
            };
            if closed {
                rx.close();
            } else {
                assert!(events.send(Event::ListenerClosed(1)).is_ok());
            }
            assert!(matches!(
                events.send(Event::ListenerClosed(2)),
                Err(Event::ListenerClosed(2))
            ));
            assert_eq!(events.metrics.event_overflow.load(Ordering::Acquire), !closed);
            assert_eq!(*events.overflow.borrow(), !closed);
            assert_eq!(events.metrics.events.load(Ordering::Relaxed), u64::from(!closed));
        }
    }
}
