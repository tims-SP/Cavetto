//! HTTP/2 keeps its SendResponse handle until all informational heads drain.
//! Each stream uses the same scoped request slots and credit pump as HTTP/1.
use super::*;
use crate::node_hpack::settings::Change;
use futures_util::{stream::FuturesUnordered, StreamExt};
use h2::{Reason, RecvStream, SendStream};
use std::future::poll_fn;

struct Upload(RecvStream,crate::node_hpack::Marks);

impl Body for Upload {
    type Data = Bytes;
    type Error = h2::Error;

    fn is_end_stream(&self) -> bool {
        self.0.is_end_stream()
    }
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        match std::task::ready!(self.0.poll_data(cx)) {
            Some(Ok(data)) => {
                // read_upload polls only with an outstanding JS read credit.
                self.0.flow_control().release_capacity(data.len())?;
                Poll::Ready(Some(Ok(Frame::data(data))))
            }
            Some(Err(e)) => Poll::Ready(Some(Err(e))),
            None => {
                let trailers = std::task::ready!(self.0.poll_trailers(cx))?;
                Poll::Ready(trailers.map(|mut fields| {
                    let names=self.1.take(self.0.stream_id().as_u32(),crate::node_hpack::Kind::Trailers,&fields);
                    for (name,value) in fields.iter_mut(){
                        if names.iter().any(|n| n==name.as_str()){value.set_sensitive(true);}
                    }
                    Ok(Frame::trailers(fields))
                }))
            }
        }
    }
}

fn reason(reset: &AtomicU64) -> Option<Reason> {
    reset
        .load(Ordering::Acquire)
        .checked_sub(1)
        .map(|code| Reason::from(code as u32))
}

async fn send_body(mut output: SendStream<Bytes>, mut body: ReplyBody, reset: Arc<AtomicU64>) {
    loop {
        let frame = tokio::select! {
            _ = poll_fn(|cx| output.poll_reset(cx)) => return,
            next = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)) => next,
        };
        if let Some(code) = reason(&reset) {
            output.send_reset(code);
            return;
        }
        match frame {
            Some(Ok(frame)) => match frame.into_data() {
                Ok(mut data) => {
                    while !data.is_empty() {
                        output.reserve_capacity(data.len());
                        let Some(Ok(n)) = poll_fn(|cx| output.poll_capacity(cx)).await else {
                            return;
                        };
                        let chunk = data.split_to(n.min(data.len()));
                        if output.send_data(chunk, false).is_err() {
                            return;
                        }
                    }
                }
                Err(frame) => {
                    if let Ok(fields) = frame.into_trailers() {
                        let _ = output.send_trailers(fields);
                    }
                    return;
                }
            },
            Some(Err(_)) => {
                output.send_reset(Reason::INTERNAL_ERROR);
                return;
            }
            None => {
                let _ = output.send_data(Bytes::new(), true);
                return;
            }
        }
    }
}

pub(super) async fn serve<I: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    stream: I,
    connection: u64,
    server: u64,
    local: Option<SocketAddr>,
    peer: Option<SocketAddr>,
    encrypted: bool,
    grant: RequestGrant,
    events: Events,
    metrics: Arc<Metrics>,
    lease: Weak<SocketLease>,
    settings: crate::node_hpack::settings::Settings,
    supplied_changes: Option<mpsc::Receiver<Change>>,
) {
    let mut cancel = grant.cancel.subscribe();
    let mut stop = grant.stop_accepting.subscribe();
    let (mut stream,marks) = crate::node_hpack::observe(stream,true);
    let updates = events.clone();
    let owner = grant.clone();
    let capture = stream.on_control(true, move |settings| {
        let _ = updates.send(Event::Http2Control(server, connection, settings, owner.clone()));
    });
    let builder = settings.server();
    let mut conn = tokio::select! {
        _=cancelled(&mut cancel)=>return,
        _=cancelled(&mut stop)=>return,
        handshake=tokio::time::timeout(IO_TIMEOUT,builder.handshake::<_,Bytes>(stream))=>match handshake {
            Ok(Ok(conn))=>conn, _=>return,
        },
    };
    let mut pings = crate::node_hpack::ping::Pings::new(conn.ping_pong(), capture);
    let (drain, mut session_close)=watch::channel(false);
    let (stop_socket, mut session_destroy)=watch::channel(false);
    let active=Arc::new(());
    // Supplied duplexes already have their own control channel.
    let supplied=grant.listener.is_none();
    let mut changes = if let Some(changes) = supplied_changes {
        changes
    } else {
        let (tx, changes) = mpsc::channel(16);
        let control=ConnectionControl {server,active:Arc::downgrade(&active),http_idle:None,drain,stop:stop_socket,settings:Some(tx)};
        let info = json!({
            "localAddress": local.map(|addr| addr.ip().to_string()),
            "localPort": local.map(|addr| addr.port()),
            "remoteAddress": peer.map(|addr| addr.ip().to_string()),
            "remotePort": peer.map(|addr| addr.port()),
            "encrypted": encrypted,
        });
        if events.send(Event::Connection(server,connection,info,control)).is_err(){return;}
        changes
    };
    let mut draining = false;
    let mut tasks = FuturesUnordered::new();
    let deadline = tokio::time::sleep(IO_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            biased;
            _=cancelled(&mut cancel)=>return,
            _=cancelled(&mut session_destroy), if !supplied=>{
                // Reset in-flight requests too. poll_closed alone will never
                // drain streams that arrived before the peer saw GOAWAY.
                drop(tasks);
                conn.graceful_shutdown();
                let _=tokio::time::timeout(IO_TIMEOUT, async {
                    while let Some(Ok((_, mut reply))) = conn.accept().await {
                        reply.send_reset(Reason::CANCEL);
                    }
                }).await;
                return;
            },
            _=async {
                tokio::select! {
                    _=cancelled(&mut stop)=>{},
                    _=cancelled(&mut session_close), if !supplied=>{},
                }
            }, if !draining=>{
                draining=true;
                deadline.as_mut().reset(tokio::time::Instant::now()+IO_TIMEOUT);
                conn.graceful_shutdown();
            },
            _=&mut deadline, if draining=>return,
            pong=pings.complete()=>{
                let _ = events.send(Event::Http2Control(server, connection, pong, grant.clone()));
            },
            Some(update)=changes.recv()=>{
                let result = match update {
                    Change::Ping => {
                        if !pings.start() {
                            let _ = events.send(Event::Http2Control(server, connection,
                                json!({"pong":null}), grant.clone()));
                        }
                        Ok(())
                    }
                    Change::StreamWindow(size) => conn.set_initial_window_size(size),
                    Change::ExtendedConnect => conn.enable_connect_protocol(),
                    Change::ConnectionWindow(size) => {
                        conn.set_target_window_size(size);
                        Ok(())
                    }
                };
                if result.is_err() {
                    let _ = events.send(Event::Http2Control(server, connection,
                        json!({"settingsError":true}), grant.clone()));
                }
            },
            Some(_)=tasks.next(), if !tasks.is_empty()=>{},
            item=conn.accept()=>{
                let Some(Ok((req,mut reply)))=item else {return};
                if tasks.len()>=32 {
                    reply.send_reset(Reason::REFUSED_STREAM);
                    continue;
                }
                if let Some(protocol) = req.extensions().get::<h2::ext::Protocol>() {
                    // h2 validates the method and SETTINGS. Reject missing
                    // routing metadata and non-token protocol names here.
                    if req.uri().authority().is_none_or(|a| a.host().is_empty() || a.as_str().contains('@'))
                        || req.uri().scheme().is_none()
                        || !req.uri().path().starts_with('/')
                        || hyper::header::HeaderName::from_bytes(protocol.as_ref()).is_err()
                    {
                        reply.send_reset(Reason::PROTOCOL_ERROR);
                        continue;
                    }
                }
                let grant=grant.clone();
                let events=events.clone();
                let metrics=metrics.clone();
                let weak=lease.clone();
                let ended=marks.ended(reply.stream_id().as_u32(),crate::node_hpack::Kind::Request).unwrap_or_else(||req.body().is_end_stream());
                let order=marks.order(reply.stream_id().as_u32(),crate::node_hpack::Kind::Request);
                let marks=marks.clone();
                let sensitive=marks.take(reply.stream_id().as_u32(),crate::node_hpack::Kind::Request,req.headers());
                let busy=active.clone();
                tasks.push(async move {
                    let reply=Arc::new(Parent{
                        connection,
                        id:reply.stream_id().as_u32(),
                        uri:req.uri().clone(),
                        sensitive, order, ended, marks,
                        sender:Mutex::new(reply)
                    });
                    let reset=Arc::new(AtomicU64::new(0));
                    let response=service(req.map(|body|Upload(body,reply.marks.clone())),Some(reply.clone()),Some(reset.clone()),None,busy,
                        None,None,None,connection,server,local,peer,encrypted,grant,events,metrics,weak).await;
                    if let Some(code)=reason(&reset) {
                        reply.sender.lock().unwrap_or_else(|e|e.into_inner()).send_reset(code);
                        return;
                    }
                    let (mut parts,body)=response.into_parts();
                    parts.headers.remove(hyper::header::CONNECTION);
                    let end=body.is_end_stream();
                    let result=reply.sender.lock().unwrap_or_else(|e|e.into_inner())
                        .send_response(Response::from_parts(parts,()),end);
                    if let Ok(out)=result {
                        if !end { let _=tokio::time::timeout(IO_TIMEOUT,send_body(out,body,reset)).await; }
                    }
                });
            }
        }
    }
}

// h2 permits PUSH_PROMISE both before and after the final response head.
// Only synchronous calls on the sender are made under the lock.
pub(super) struct Parent {
    pub(super) connection: u64,
    pub(super) id: u32,
    pub(super) sensitive: Vec<String>,
    pub(super) order: Vec<String>,
    pub(super) ended: bool,
    pub(super) marks:crate::node_hpack::Marks,
    uri: hyper::Uri,
    pub(super) sender: Mutex<h2::server::SendResponse<Bytes>>,
}

impl NodeServer {
    pub fn h2_update(&self, id: u64, change: Change) -> Result<(), String> {
        let session = self.connections.get(&id).ok_or("ERR_HTTP2_INVALID_SESSION: closed")?;
        if !self.listeners.get(&session.server).is_some_and(|listener| listener.grant.valid()) {
            return Err("EACCES: HTTP/2 listener unavailable".into());
        }
        session.settings.as_ref().ok_or("ERR_HTTP2_INVALID_SESSION: not HTTP/2")?
            .try_send(change)
            .map_err(|_| "ENOBUFS: HTTP/2 session unavailable".into())
    }

    pub fn serve_duplex<I: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
        &self,
        stream: I,
        id: u64,
        encrypted: bool,
        cancel: watch::Sender<bool>,
        stop_accepting: watch::Sender<bool>,
        flush: FlushQueue,
        settings: crate::node_hpack::settings::Settings,
        changes: mpsc::Receiver<Change>,
    ) -> impl std::future::Future<Output = ()> + Send + 'static {
        let grant = RequestGrant { listener: None, cancel, stop_accepting, flush: Some(flush), idle: None };
        serve(stream, id, id, None, None, encrypted, grant, self.events.clone(), self.metrics.clone(), Weak::new(), settings, Some(changes))
    }

    pub fn push(&mut self, parent: u64, request: &Value) -> Result<Value, String> {
        let slot = self
            .requests
            .get(&parent)
            .filter(|s| s.valid())
            .ok_or("ERR_HTTP2_INVALID_STREAM")?;
        let original = slot.h2.as_ref().ok_or("ERR_HTTP2_PUSH_DISABLED")?;
        if self
            .requests
            .values()
            .filter(|s| s.reset.is_some() && s.h2.is_none())
            .count()
            >= 16
        {
            return Err("ERR_HTTP2_OUT_OF_STREAMS".into());
        }
        let method = request[":method"].as_str().unwrap_or("GET");
        let path = request[":path"].as_str().unwrap_or("/");
        if !matches!(method, "GET" | "HEAD")
            || !path.starts_with('/')
            || request.to_string().len() > 16384
        {
            return Err("ERR_HTTP2_INVALID_PSEUDOHEADER".into());
        }
        let mut uri = original.uri.clone().into_parts();
        uri.path_and_query = Some(path.parse().map_err(|_| "ERR_HTTP2_INVALID_PSEUDOHEADER")?);
        let uri = hyper::Uri::from_parts(uri).map_err(|_| "ERR_HTTP2_INVALID_PSEUDOHEADER")?;
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .version(hyper::Version::HTTP_2);
        for (key, value) in request.as_object().ok_or("ERR_INVALID_ARG_TYPE")? {
            if !key.starts_with(':') {
                builder =
                    builder.header(key, value.as_str().ok_or("ERR_HTTP2_INVALID_HEADER_VALUE")?);
            }
        }
        let promise = builder
            .body(())
            .map_err(|_| "ERR_HTTP2_INVALID_HEADER_VALUE")?;
        let mut sender = original
            .sender
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_request(promise)
            .map_err(|_| "ERR_HTTP2_PUSH_DISABLED")?;
        let stream = sender.stream_id().as_u32();
        let rid = id();
        let (head, rx) = oneshot::channel::<ReplyHead>();
        let (output, data) = mpsc::channel(8);
        let (abort, mut stopped) = watch::channel(false);
        let reset = Arc::new(AtomicU64::new(0));
        let trailers = Arc::new(Mutex::new(None));
        let input = Arc::new(Mutex::new(None));
        let grant = slot.grant.clone();
        let mut cancel = grant.cancel.subscribe();
        let guard = RequestGuard {
            after_reads: None,
            _busy: Arc::new(()),
            id: rid,
            referenced: grant.reference(&self.metrics),
            events: self.events.clone(),
            finished: false,
            input: input.clone(),
        };
        let body = ReplyBody {
            trailers: Some(trailers.clone()),
            immediate: None,
            rx: Some(data),
            guard: Some(guard),
            grant: Some(grant.clone()),
            abort: Some(stopped.clone()),
            events: Some(self.events.clone()),
            id: rid,
        };
        self.requests.insert(
            rid,
            RequestSlot {
                raw_trailers: None,
                h2: None,
                close_on_abort: None,
                interim: None,
                reset: Some(reset.clone()),
                trailers,
                grant,
                head: Some(head),
                pending_head: None,
                output: Some(output),
                read_credit: None,
                body: input,
                abort,
                upgrade: None,
                lease: slot.lease.clone(),
            },
        );
        self.runtime.spawn(async move {
            let serve=async {
                let head=tokio::select!{
                    _=cancelled(&mut stopped)=>{sender.send_reset(reason(&reset).unwrap_or(Reason::CANCEL));return;}
                    _=poll_fn(|cx|sender.poll_reset(cx))=>return,
                    ready=rx=>match ready {Ok(h)=>h,Err(_)=>return},
                };
                let mut response=Response::new(());
                *response.status_mut()=head.status;
                *response.headers_mut()=head.headers;
                if let Ok(out)=sender.send_response(response,false) {send_body(out,body,reset).await;}
            };
            tokio::select! {
                _=cancelled(&mut cancel)=>{},
                _=tokio::time::timeout(IO_TIMEOUT,serve)=>{},
            }
        });
        Ok(json!([rid, stream]))
    }
}
