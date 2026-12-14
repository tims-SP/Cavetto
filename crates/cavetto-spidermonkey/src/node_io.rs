//! Native TCP provider for an opt-in Node adapter. A shared Tokio reactor owns
//! sockets; no JS engine calls occur on an I/O thread.
use cavetto_capability_gateway::DynamicPermissionEngine;
use cavetto_evidence_store::ExecutionContext;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    io::{BufReader, Result as IoResult},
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
pub const TCP_CAPABILITY: &str = "network.tcp.client";
pub(super) const MAX_SOCKETS: usize = 1200;
const MAX_QUEUE: usize = 32;
pub(super) const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;
const MAX_EXTERNAL: usize = 32 * 1024 * 1024;
const MAX_EVENTS: usize = 32768;

#[derive(Default)]
pub struct Wake {
    ready: Mutex<bool>,
    cv: Condvar,
}
impl Wake {
    pub fn notify(&self) {
        let mut ready = self.ready.lock().unwrap();
        if !*ready {
            *ready = true;
            self.cv.notify_one();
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
#[derive(Default)]
pub struct Metrics {
    pub live: AtomicUsize,
    pub peak: AtomicUsize,
    pub active_timers: AtomicUsize,
    pub active_tasks: AtomicUsize,
    pub active_files: AtomicUsize,
    pub active_listeners: AtomicUsize,
    pub active_http_requests: AtomicUsize,
    pub peak_files: AtomicUsize,
    pub file_read_bytes: AtomicU64,
    pub file_written_bytes: AtomicU64,
    pub file_input_copied: AtomicU64,
    pub crypto_input_borrowed: AtomicU64,
    pub crypto_input_copied: AtomicU64,
    pub active_crypto_states: AtomicUsize,
    pub active_crypto_keys: AtomicUsize,
    pub peak_crypto_keys: AtomicUsize,
    pub crypto_pressure_gc: AtomicU64,
    pub queued: AtomicUsize,
    pub written: AtomicU64,
    pub read: AtomicU64,
    pub external_capacity: AtomicUsize,
    pub external_peak: AtomicUsize,
    pub external_bytes: AtomicU64,
    pub external_freed: AtomicU64,
    pub copied_reads: AtomicU64,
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
}
impl Metrics {
    pub fn snapshot(&self) -> Value {
        macro_rules! get {
            ($k:ident) => {
                self.$k.load(Ordering::Relaxed)
            };
        }
        json!({"active_sockets":get!(live),"active_timers":get!(active_timers),"active_tasks":get!(active_tasks),"active_files":get!(active_files),"active_listeners":get!(active_listeners),"active_http_requests":get!(active_http_requests),"peak_files":get!(peak_files),"file_read_bytes":get!(file_read_bytes),"file_written_bytes":get!(file_written_bytes),"file_input_copied":get!(file_input_copied),"crypto_input_borrowed":get!(crypto_input_borrowed),"crypto_input_copied":get!(crypto_input_copied),"active_crypto_states":get!(active_crypto_states),"active_crypto_keys":get!(active_crypto_keys),"peak_crypto_keys":get!(peak_crypto_keys),"crypto_pressure_gc":get!(crypto_pressure_gc),"peak_sockets":get!(peak),"queued_bytes":get!(queued),"bytes_written":get!(written),"bytes_read":get!(read),"external_capacity":get!(external_capacity),"external_peak":get!(external_peak),"external_bytes":get!(external_bytes),"external_freed":get!(external_freed),"copied_reads":get!(copied_reads),"write_copy":get!(write_copy),"events":get!(events),"waits":get!(waits),"pump_calls":get!(pump_calls),"pump_ns":get!(pump_ns),"accepted_sockets":get!(accepted_sockets),"tls_handshakes":get!(tls_handshakes),"tls_handshake_ns":get!(tls_handshake_ns),"tls_handshake_max_ns":get!(tls_handshake_max_ns),"event_overflow":get!(event_overflow)})
    }
    pub fn reserve_external(&self, n: usize, len: usize) -> bool {
        let mut x = self.external_capacity.load(Ordering::Relaxed);
        loop {
            if x.saturating_add(n) > MAX_EXTERNAL {
                self.copied_reads.fetch_add(len as u64, Ordering::Relaxed);
                return false;
            }
            match self.external_capacity.compare_exchange_weak(
                x,
                x + n,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    self.external_peak.fetch_max(x + n, Ordering::Relaxed);
                    self.external_bytes.fetch_add(len as u64, Ordering::Relaxed);
                    return true;
                }
                Err(v) => x = v,
            }
        }
    }
}
/// One admission per physical socket, shared across protocol ownership transfer.
/// Only native transport actors hold strong references (request slots use Weak).
pub(super) struct SocketLease(Arc<Metrics>);
impl SocketLease {
    pub(super) fn admit(metrics: &Arc<Metrics>) -> Result<Arc<Self>, String> {
        let previous = metrics
            .live
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                (v < MAX_SOCKETS).then_some(v + 1)
            })
            .map_err(|_| "EMFILE: socket budget")?;
        metrics.peak.fetch_max(previous + 1, Ordering::Relaxed);
        Ok(Arc::new(Self(metrics.clone())))
    }
}
impl Drop for SocketLease {
    fn drop(&mut self) {
        self.0.live.fetch_sub(1, Ordering::AcqRel);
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
enum Command {
    Write(u64, Payload),
    Resume,
    Upgrade(String),
    End,
}
struct Timer {
    cancel: watch::Sender<bool>,
    pending: Arc<AtomicBool>,
    seq: u64,
    repeat: bool,
}
struct TimerGuard(Arc<Metrics>);
impl Drop for TimerGuard {
    fn drop(&mut self) {
        self.0.active_timers.fetch_sub(1, Ordering::Relaxed);
    }
}
struct Socket {
    tx: mpsc::Sender<Command>,
    cancel: watch::Sender<bool>,
    handle: String,
    read_credit: bool,
}
pub enum Event {
    Connected(u64, Value),
    Data(u64, Vec<u8>),
    Write(u64, u64),
    End(u64),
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
    _lease: Arc<SocketLease>,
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
        self.emitter
            .send(Event::Closed(self.id, std::mem::take(&mut self.error)));
    }
}
enum Stream {
    Tcp(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
    Upgraded(Box<hyper_util::rt::TokioIo<hyper::upgrade::Upgraded>>),
}
impl Stream {
    fn tls_info(&self) -> Value {
        match self {
            Self::Tcp(_) | Self::Upgraded(_) => Value::Null,
            Self::Tls(s) => {
                let c = s.get_ref().1;
                json!({"resumed":c.handshake_kind()==Some(rustls::HandshakeKind::Resumed),"protocol":match c.protocol_version(){Some(rustls::ProtocolVersion::TLSv1_3)=>"TLSv1.3",Some(rustls::ProtocolVersion::TLSv1_2)=>"TLSv1.2",_=>"unknown"}})
            }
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
            Self::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, b),
            Self::Upgraded(s) => Pin::new(s.as_mut()).poll_read(cx, b),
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
            Self::Upgraded(s) => Pin::new(s.as_mut()).poll_write(cx, b),
        }
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_flush(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
            Self::Upgraded(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
            Self::Upgraded(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}
async fn handshake(
    tcp: TcpStream,
    config: Option<Arc<rustls::ClientConfig>>,
    name: String,
) -> Result<Stream, String> {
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
async fn run_socket(
    mut resource: Resource,
    addr: SocketAddr,
    tls: Option<String>,
    tls_config: Option<Arc<rustls::ClientConfig>>,
    mut commands: mpsc::Receiver<Command>,
    mut cancel: watch::Receiver<bool>,
) {
    let result = async {
        let tcp = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
            .await
            .map_err(|_| "TCP timeout")?
            .map_err(|e| e.to_string())?;
        tcp.set_nodelay(true).map_err(|e| e.to_string())?;
        let stream = if let Some(name) = tls {
            handshake(tcp, tls_config.clone(), name).await?
        } else {
            Stream::Tcp(tcp)
        };
        drive_socket(&resource, stream, tls_config, &mut commands).await
    };
    let result = tokio::select! {biased;_=cancelled(&mut cancel)=>Err("EACCES: capability revoked or closed".into()),r=result=>r};
    if let Err(e) = result {
        resource.error = e;
    }
}
async fn drive_socket(
    resource: &Resource,
    stream: Stream,
    tls_config: Option<Arc<rustls::ClientConfig>>,
    commands: &mut mpsc::Receiver<Command>,
) -> Result<(), String> {
    let id = resource.id;
    resource
        .emitter
        .send(Event::Connected(id, stream.tls_info()));
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut capacity = 4096usize;
    let mut resume = false;
    let mut eof = false;
    let mut ending = false;
    let mut ended = false;
    let mut pending: VecDeque<(u64, Payload, usize)> = VecDeque::new();
    let mut completed = vec![];
    let mut flush_needed = false;
    let mut upgrade: Option<String> = None;
    enum Written {
        Bytes(usize),
        Flushed,
    }
    loop {
        if pending.is_empty() && !flush_needed {
            if let Some(name) = upgrade.take() {
                let stream = reader.unsplit(writer);
                let Stream::Tcp(tcp) = stream else {
                    return Err("already encrypted".into());
                };
                let stream = handshake(tcp, tls_config.clone(), name).await?;
                let info = stream.tls_info();
                (reader, writer) = tokio::io::split(stream);
                resource.emitter.send(Event::Connected(id, info));
            }
            if ending && !ended {
                writer.shutdown().await.map_err(|e| e.to_string())?;
                ended = true;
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
          Some(Command::Upgrade(name))=>{upgrade=Some(name);resume=false;}
          Some(Command::End)=>ending=true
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
        )
        .await
    };
    let result = tokio::select! {biased;_=cancelled(&mut cancel)=>Err("EACCES: upgraded socket revoked".into()),_=cancelled(&mut parent)=>Err("EACCES: listener closed".into()),r=result=>r};
    if let Err(e) = result {
        resource.error = e;
    }
}
pub struct NodeIo {
    pub(super) runtime: Handle,
    permissions: Arc<DynamicPermissionEngine>,
    ctx: ExecutionContext,
    endpoint: Option<SocketAddr>,
    tls: Option<Arc<rustls::ClientConfig>>,
    pub wake: Arc<Wake>,
    pub metrics: Arc<Metrics>,
    emitter: Emitter,
    rx: mpsc::Receiver<Event>,
    sockets: HashMap<u64, Socket>,
    timers: HashMap<u64, Timer>,
    next: u64,
    timer_seq: u64,
    read_data: HashMap<u64, Vec<u8>>,
}
impl NodeIo {
    pub fn new(
        runtime: Handle,
        permissions: Arc<DynamicPermissionEngine>,
        ctx: ExecutionContext,
        endpoint: Option<SocketAddr>,
        ca: &str,
    ) -> Result<Self, String> {
        let tls = if ca.is_empty() {
            None
        } else {
            let mut roots = rustls::RootCertStore::empty();
            for c in rustls_pemfile::certs(&mut BufReader::new(ca.as_bytes())) {
                roots
                    .add(c.map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            }
            if roots.is_empty() {
                return Err("empty trust root".into());
            }
            Some(Arc::new(
                rustls::ClientConfig::builder_with_provider(Arc::new(
                    super::node_crypto::tls_provider(),
                ))
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth(),
            ))
        };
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
            tls,
            wake,
            metrics,
            emitter,
            rx,
            sockets: HashMap::new(),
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
    pub fn connect(&mut self, host: &str, port: u16, tls: Option<String>) -> Result<u64, String> {
        if self.metrics.event_overflow.load(Ordering::Acquire) {
            return Err("ENOBUFS: event queue exhausted".into());
        }
        let ip = host
            .parse()
            .map_err(|_| "ENOTSUP: DNS provider not installed")?;
        let addr = SocketAddr::new(ip, port);
        if self.endpoint != Some(addr)
            || !self
                .permissions
                .evaluate(
                    &self.ctx,
                    TCP_CAPABILITY,
                    Some(&addr.to_string()),
                    None,
                    false,
                )
                .allowed
        {
            return Err("EACCES: endpoint not granted".into());
        }
        if self.sockets.len() >= MAX_SOCKETS {
            return Err("EMFILE: socket budget".into());
        }
        let lease = SocketLease::admit(&self.metrics)?;
        let (cancel, rx) = watch::channel(false);
        let c = cancel.clone();
        let handle = self.permissions.register_host_locked_handle(
            TCP_CAPABILITY,
            &self.ctx.generation_id,
            &addr.to_string(),
            "tcp",
            Arc::new(move || {
                c.send_replace(true);
            }),
        )?;
        let id = self.next;
        self.next += 1;
        let (tx, commands) = mpsc::channel(MAX_QUEUE);
        let resource = Resource {
            _lease: lease,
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
                tx,
                cancel,
                handle,
                read_credit: false,
            },
        );
        self.runtime.spawn(run_socket(
            resource,
            addr,
            tls,
            self.tls.clone(),
            commands,
            rx,
        ));
        Ok(id)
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
        let handle = self.permissions.register_host_locked_handle(
            super::node_server::LISTEN_CAPABILITY,
            &self.ctx.generation_id,
            &scope,
            "http.upgrade",
            Arc::new(move || {
                signal.send_replace(true);
            }),
        )?;
        let (tx, commands) = mpsc::channel(MAX_QUEUE);
        let resource = Resource {
            _lease: lease,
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
                tx,
                cancel,
                handle,
                read_credit: false,
            },
        );
        self.runtime
            .spawn(run_upgrade(resource, upgrade, commands, rx, parent));
        Ok(())
    }
    pub fn write(&self, id: u64, cb: u64, bytes: &[u8]) -> bool {
        if bytes.len() > 1024 * 1024 {
            return false;
        }
        let Some(s) = self.valid(id) else {
            return false;
        };
        let n = bytes.len();
        if self
            .metrics
            .queued
            .fetch_update(Ordering::AcqRel, Ordering::Relaxed, |v| {
                v.checked_add(n).filter(|&x| x <= MAX_QUEUED_BYTES)
            })
            .is_err()
        {
            return false;
        }
        self.metrics
            .write_copy
            .fetch_add(n as u64, Ordering::Relaxed);
        s.tx.try_send(Command::Write(
            cb,
            Payload {
                data: bytes.to_vec(),
                metrics: self.metrics.clone(),
            },
        ))
        .is_ok()
    }
    pub fn command(&mut self, id: u64, op: &str, name: &str) -> bool {
        if op == "close" {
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
            "upgrade" => {
                s.read_credit = false;
                Command::Upgrade(name.into())
            }
            "end" => Command::End,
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
        self.timers.insert(
            id,
            Timer {
                cancel: t,
                pending: pending.clone(),
                seq,
                repeat,
            },
        );
        let emitter = self.emitter.clone();
        self.metrics.active_timers.fetch_add(1, Ordering::Relaxed);
        let guard = TimerGuard(self.metrics.clone());
        self.runtime.spawn(async move{let _guard=guard;loop{tokio::select!{biased;_=cancelled(&mut c)=>break,_=tokio::time::sleep(Duration::from_millis(ms.max(1)))=>{if !pending.swap(true,Ordering::AcqRel){emitter.send(Event::Timer(id,seq));}if !repeat{break}}}}});
        true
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
                Event::Connected(id, tls) => {
                    if self.valid(id).is_some() {
                        out.push(json!(["connect", id, tls]));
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
                Event::End(id) => out.push(json!(["end", id])),
                Event::Closed(id, reason) => {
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
        if self.valid(id).is_none() {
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
