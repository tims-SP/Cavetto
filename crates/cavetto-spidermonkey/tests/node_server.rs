#![cfg(all(feature = "node-compat", not(target_os = "wasi")))]
use cavetto_spidermonkey::{Bundle, Runtime, NodeConfig, Target};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpStream,
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
};
const BOOT: &str = include_str!("../../../tools/node-compat/dist/bootstrap.js");
fn bundle(name: &str, source: &str) -> Bundle {
    Bundle::from_trusted_manifest(&serde_json::json!({"artifact_id":name,"artifact_digest":format!("{:x}",Sha256::digest(source.as_bytes()))}).to_string(),source.into()).unwrap()
}
fn config(allowed: bool) -> NodeConfig {
    NodeConfig {
        bootstrap: BOOT.into(),
        endpoint: None,
        ca_pem: String::new(),
        env: BTreeMap::new(),
        app_files: false,
        dns_hosts: vec![],
        listen: allowed.then(|| "127.0.0.1:0".parse().unwrap()),
        entry: None,
        commands: BTreeMap::new(),
        dual_stack_loopback: false,
        unix_listen: None,
        unix_bindings: Vec::new(),
        udp: None,
        local_tls_aliases: Default::default(),
        allow_thread_priority: false,
        server_identity: None,
    }
}
fn port(core: &mut Runtime, t: Target) -> Result<u16, String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let s = core.scene(t)?.text_content(1);
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if v["status"] == "LISTENING" {
                return Ok(v["port"].as_u64().unwrap() as u16);
            }
            if v["status"] == "ERROR" {
                return Err(v.to_string());
            }
        }
        if Instant::now() > deadline {
            return Err(format!("listener readiness: {s}"));
        }
        core.node_wait(t, Duration::from_millis(20))?;
    }
}
trait TestIo: Read + Write + Send {}
impl<T: Read + Write + Send> TestIo for T {}
fn socket(port: u16, tls: bool) -> Box<dyn TestIo> {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
    s.set_write_timeout(Some(Duration::from_secs(8))).unwrap();
    if !tls {
        return Box::new(s);
    }
    Box::new(tls_client(s))
}

fn tls_client<S: Read + Write>(s: S) -> rustls::StreamOwned<rustls::ClientConnection, S> {
    let mut roots = rustls::RootCertStore::empty();
    for c in rustls_pemfile::certs(&mut std::io::BufReader::new(
        include_bytes!("fixtures/node-tls/ca.pem").as_slice(),
    )) {
        roots.add(c.unwrap()).unwrap();
    }
    #[expect(deprecated, reason = "test client uses the same process-default rustls ring provider hook as production crypto setup")]
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    let conn = rustls::ClientConnection::new(
        Arc::new(cfg),
        rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap(),
    )
    .unwrap();
    rustls::StreamOwned::new(conn, s)
}
fn headers(s: &mut impl Read) -> Vec<u8> {
    let mut b = vec![];
    while !b.ends_with(b"\r\n\r\n") {
        let mut x = [0];
        s.read_exact(&mut x).unwrap();
        b.push(x[0]);
        assert!(b.len() <= 16384)
    }
    b
}
fn closed(s: &mut impl Read) {
    let mut b = [0; 4096];
    loop {
        match s.read(&mut b) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                        | std::io::ErrorKind::BrokenPipe
                        | std::io::ErrorKind::UnexpectedEof
                ) =>
            {
                break
            }
            Err(e) => panic!("not closed: {e}"),
        }
    }
}
fn bad_request(port: u16, tls: bool, request: &[u8]) {
    let mut s = socket(port, tls);
    s.write_all(request).unwrap();
    let mut data = vec![];
    if let Err(e) = s.read_to_end(&mut data) {
        assert!(
            matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::BrokenPipe
            ) || tls && e.kind() == std::io::ErrorKind::UnexpectedEof,
            "invalid frame not terminated: {e}"
        );
    }
    assert!(
        !String::from_utf8_lossy(&data).starts_with("HTTP/1.1 200"),
        "invalid framing reached handler"
    );
}
#[test]
fn real_frameworks_and_scoped_revoke() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(20))?;
    let denied=core.activate_node_compat(bundle("listener-denied",r#"
 cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
 let result='unexpected';try{__cavettoNodeModules.http.createServer().listen(0,'127.0.0.1')}catch(e){result=e.code}
 cavettoEmit(JSON.stringify([['text',2,result]]));
 "#),config(false))?;
    assert_eq!(core.scene(denied)?.text_content(1), "EACCES");
    core.close(denied)?;
    // Fastify 5.6 (`find-my-way` / `fast-json-stringify` / `ajv`) invokes `new Function()` at
    // route registration and must remain blocked under strict APPLICATION_POLICY CSP.
    let fastify_err = core
        .activate_node_compat(
            bundle(
                "fastify-csp",
                include_str!("../../../tools/node-compat/dist/r5-fastify.js"),
            ),
            config(true),
        )
        .err()
        .expect("Fastify 5.6 runtime codegen must be blocked by CSP");
    assert!(
        fastify_err.contains("EvalError") && fastify_err.contains("blocked by CSP"),
        "unexpected Fastify error: {fastify_err}"
    );
    for tls in [false, true] {
        for (name, source) in [
            (
                "express",
                include_str!("../../../tools/node-compat/dist/r5-express.js"),
            ),
            (
                "koa",
                include_str!("../../../tools/node-compat/dist/r5-koa.js"),
            ),
            (
                "ws",
                include_str!("../../../tools/node-compat/dist/r5-ws.js"),
            ),
        ] {
            let mut cfg = config(true);
            if tls {
                cfg.env.insert("BENCH_TLS".into(), "1".into());
                cfg.server_identity = Some((
                    include_str!("fixtures/node-tls/server.pem").into(),
                    include_str!("fixtures/node-tls/server-key.pem").into(),
                ));
            }
            let t = core.activate_node_compat(bundle(name, source), cfg)?;
            let p = port(&mut core, t)?;
            let observer = core.node_observer(t)?;
            let (tx, rx) = mpsc::channel();
            let worker = thread::spawn(move || {
                if name == "ws" {
                    let mut clients = vec![];
                    let mut invalid = socket(p, tls);
                    invalid.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: invalid\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
                    let h = String::from_utf8(headers(&mut invalid)).unwrap();
                    assert!(h.starts_with("HTTP/1.1 400"), "{h}");
                    closed(&mut invalid);
                    for _ in 0..8 {
                        let mut s = socket(p, tls);
                        s.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
                        let h = String::from_utf8(headers(&mut s)).unwrap();
                        assert!(
                            h.starts_with("HTTP/1.1 101")
                                && h.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
                            "{h}"
                        );
                        // RFC6455 client frame, masked bytes "abc".
                        s.write_all(&[0x82, 0x83, 1, 2, 3, 4, b'a' ^ 1, b'b' ^ 2, b'c' ^ 3])
                            .unwrap();
                        let mut echo = [0u8; 5];
                        s.read_exact(&mut echo).unwrap();
                        assert_eq!(&echo, b"\x82\x03abc");
                        clients.push(s);
                    }
                    tx.send(clients).unwrap();
                } else {
                    let mut clients = vec![];
                    for i in 0..8 {
                        let mut s = socket(p, tls);
                        s.write_all(
                            format!("GET /probe?n={i} HTTP/1.1\r\nHost: localhost\r\n\r\n")
                                .as_bytes(),
                        )
                        .unwrap();
                        let h = String::from_utf8(headers(&mut s)).unwrap();
                        assert!(h.starts_with("HTTP/1.1 200"), "{h}");
                        let n = h
                            .lines()
                            .find_map(|x| {
                                x.to_ascii_lowercase()
                                    .strip_prefix("content-length: ")
                                    .and_then(|s| s.parse::<usize>().ok())
                            })
                            .unwrap();
                        let mut data = vec![0; n];
                        s.read_exact(&mut data).unwrap();
                        let v: serde_json::Value = serde_json::from_slice(&data).unwrap();
                        assert_eq!(v["framework"], name);
                        assert_eq!(v["n"], i.to_string());
                        clients.push(s)
                    }
                    bad_request(p,tls,b"POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 1\r\nContent-Length: 2\r\nConnection: close\r\n\r\na");
                    // Hyper follows RFC 9112: TE wins, CL is stripped and the connection
                    // MUST close. Assert pipelined bytes cannot become a second request.
                    let mut mixed = socket(p, tls);
                    mixed.write_all(b"POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\nContent-Type: application/octet-stream\r\n\r\n1\r\na\r\n0\r\n\r\nGET /probe?n=smuggled HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
                    let mut data = Vec::new();
                    if let Err(e) = mixed.read_to_end(&mut data) {
                        assert!(tls && e.kind() == std::io::ErrorKind::UnexpectedEof, "{e}");
                    }
                    let text = String::from_utf8_lossy(&data);
                    assert_eq!(text.matches("HTTP/1.1 ").count(), 1, "{text}");
                    assert!(!text.contains("smuggled"), "{text}");
                    let mut hold = socket(p, tls);
                    hold.write_all(b"GET /hold HTTP/1.1\r\nHost: localhost\r\n\r\n")
                        .unwrap();
                    assert!(String::from_utf8(headers(&mut hold))
                        .unwrap()
                        .starts_with("HTTP/1.1 200"));
                    clients.push(hold);
                    tx.send(clients).unwrap();
                }
            });
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut clients = loop {
                match rx.try_recv() {
                    Ok(v) => break v,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        worker.join().unwrap();
                        return Err("fixture disconnected".into());
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                if Instant::now() > deadline {
                    return Err(format!("fixture timeout: {name}"));
                }
                core.node_wait(t, Duration::from_millis(20))?;
            };
            worker.join().unwrap();
            let settle = Instant::now();
            while observer.snapshot()["active_sockets"].as_u64().unwrap() > clients.len() as u64
                && settle.elapsed() < Duration::from_secs(2)
            {
                core.node_wait(t, Duration::from_millis(5))?;
            }
            assert_eq!(
                observer.snapshot()["active_sockets"],
                clients.len() as u64,
                "physical sockets counted once after HTTP upgrade"
            );
            let start = Instant::now();
            core.revoke_node_capability(t, "network.tcp.listen")?;
            // No engine turn during revocation.
            loop {
                let s = observer.snapshot();
                if [
                    "active_sockets",
                    "active_listeners",
                    "active_http_requests",
                    "queued_bytes",
                    "permission_handles",
                ]
                .iter()
                .all(|k| s[*k] == 0)
                {
                    break;
                }
                if start.elapsed() > Duration::from_secs(5) {
                    return Err(format!("{name} leaked resources: {s}"));
                }
                thread::sleep(Duration::from_millis(2));
            }
            // Native zero-resource witness is independent of the OS/client
            // delay when a fresh dial is rejected (Windows can take seconds).
            let native_revoke_ms = start.elapsed().as_secs_f64() * 1000.;
            let witness = observer.snapshot();
            let peer_check_start = Instant::now();
            for s in &mut clients {
                closed(s)
            }
            assert!(TcpStream::connect(("127.0.0.1", p)).is_err());
            println!(
                "{name} tls={tls} native revocation {:.3}ms peer_close_and_refusal_ms={:.3} {}",
                native_revoke_ms,
                peer_check_start.elapsed().as_secs_f64() * 1000.,
                witness
            );
            for _ in 0..4 {
                core.node_wait(t, Duration::from_millis(5))?;
            }
            core.close(t)?;
            let s = observer.snapshot();
            assert_eq!(
                s["external_capacity"], 0,
                "{name}: external buffers after Core close: {s}"
            );
        }
    }
    revoke_buffered_request_without_engine_turn(&mut core)?;
    revoke_buffered_response_without_engine_turn(&mut core)?;
    Ok(())
}

fn revoke_buffered_request_without_engine_turn(core: &mut Runtime) -> Result<(), String> {
    let target = core.activate_node_compat(
        bundle(
            "pending-request",
            include_str!("../../../tools/node-compat/dist/r5-express.js"),
        ),
        config(true),
    )?;
    let port = port(core, target)?;
    let observer = core.node_observer(target)?;
    let mut client = socket(port, false);
    client.write_all(b"POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/octet-stream\r\nContent-Length: 65536\r\n\r\n").unwrap();
    client.write_all(&vec![42; 65536]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    // Intentionally suspend JS before the native request event is delivered.
    while observer.snapshot()["active_http_requests"] != 1 {
        if Instant::now() > deadline {
            return Err("native body was not admitted".into());
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(observer.snapshot()["queued_bytes"], 65536);
    core.revoke_node_capability(target, "network.tcp.listen")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let s = observer.snapshot();
        if [
            "active_sockets",
            "active_listeners",
            "active_http_requests",
            "queued_bytes",
            "permission_handles",
        ]
        .iter()
        .all(|k| s[*k] == 0)
        {
            break;
        }
        if Instant::now() > deadline {
            return Err(format!("buffered request retained: {s}"));
        }
        thread::sleep(Duration::from_millis(1));
    }
    closed(&mut client);
    for _ in 0..4 {
        core.node_wait(target, Duration::from_millis(5))?;
    }
    core.close(target)?;
    assert_eq!(observer.snapshot()["external_capacity"], 0);
    Ok(())
}

fn revoke_buffered_response_without_engine_turn(core: &mut Runtime) -> Result<(), String> {
    let source = r#"
    cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
    const state=v=>cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));
    const http=__cavettoNodeModules.http,Buffer=__cavettoNodeModules.buffer.Buffer;
    const ids=new Set();let errors=0,closes=0;const report=()=>state({status:'CALLBACKS',count:ids.size,errors,closes});
    const server=http.createServer((req,res)=>{
       res.flushHeaders();res.on('close',()=>{closes++;report()});
       // Intentionally no error listener. A transport close is not a fatal
       // app exception; each accepted/queued callback must settle once.
       for(let i=0;i<4;i++)res.write(Buffer.alloc(1024*1024,i),e=>{
          if(ids.has(i))throw Error('duplicate write callback');
          ids.add(i);if(e){if(!['ECONNRESET','ERR_STREAM_DESTROYED'].includes(e.code))throw e;errors++}report()
       });
       state({status:'WRITES_QUEUED'});
    });
    server.listen(0,'127.0.0.1',()=>state({status:'LISTENING',port:server.address().port}));
    "#;
    let t = core.activate_node_compat(bundle("pending-response", source), config(true))?;
    let p = port(core, t)?;
    let observer = core.node_observer(t)?;
    let mut client = socket(p, false);
    client
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let s = core.scene(t)?.text_content(1);
        if s.contains("WRITES_QUEUED") {
            break;
        }
        if Instant::now() > deadline {
            return Err(format!("response fixture did not queue: {s}"));
        }
        core.node_wait(t, Duration::from_millis(20))?;
    }
    // No JS pump after handing off the first write. Others are buffered
    // in Writable; the native actor may acknowledge zero or one write.
    core.revoke_node_capability(t, "network.tcp.listen")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let snap = observer.snapshot();
        if [
            "active_sockets",
            "active_listeners",
            "active_http_requests",
            "queued_bytes",
            "permission_handles",
        ]
        .iter()
        .all(|k| snap[*k] == 0)
        {
            break;
        }
        if Instant::now() > deadline {
            return Err(format!("queued response leaked: {snap}"));
        }
        thread::sleep(Duration::from_millis(1));
    }
    closed(&mut client);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        core.node_wait(t, Duration::from_millis(10))?;
        let s = core.scene(t)?.text_content(1);
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if v["status"] == "CALLBACKS" && v["count"] == 4 && v["closes"] == 1 {
                assert!(
                    v["errors"].as_u64().unwrap() >= 3,
                    "queued writes falsely acknowledged: {v}"
                );
                println!("queued_response_revoke={v}");
                break;
            }
        }
        if Instant::now() > deadline {
            return Err(format!("write callbacks not settled exactly once: {s}"));
        }
    }
    for _ in 0..4 {
        core.node_wait(t, Duration::from_millis(5))?;
    }
    core.close(t)?;
    assert_eq!(observer.snapshot()["external_capacity"], 0);
    Ok(())
}

#[test]
fn raw_listeners_dns_and_tcp_permissions() {
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10)).unwrap();
    let server = r#"
      const api = __cavettoNodeModules[process.env.PROTOCOL];
      const state = value => cavettoEmit(JSON.stringify([['text',2,JSON.stringify(value)]]));
      cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
      const server = api.createServer(socket => {
        if (socket.remoteAddress !== '127.0.0.1' || socket.address().port !== server.address().port) throw Error('bad endpoint');
        if (process.env.PROTOCOL === 'tls' && !socket.getProtocol()) throw Error('missing TLS negotiation');
        socket.on('error', e => state({status:'ERROR', error:e.message}));
        socket.once('data', data => {
          server.close(() => state({status:'CLOSED'}));
          socket.end(Buffer.concat([Buffer.from('reply:'), data]));
        });
      });
      server.listen(0,'127.0.0.1',() => state({status:'LISTENING',port:server.address().port}));
    "#;
    let client = r#"
      const state = value => cavettoEmit(JSON.stringify([['text',2,value]]));
      cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
      const socket = __cavettoNodeModules[process.env.PROTOCOL].connect({
        host:'localhost',family:4,port:Number(process.env.PORT),servername:'127.0.0.1'
      });
      let data='';
      socket.on('data', bytes => {data+=bytes.toString()});
      socket.on('error', e => state(e.code || String(e)));
      socket.once('end', () => state(data));
      socket.write('ping');
    "#;
    for protocol in ["net", "tls"] {
        let mut listener = config(true);
        listener.env.insert("PROTOCOL".into(), protocol.into());
        if protocol == "tls" {
            listener.server_identity = Some((
                include_str!("fixtures/node-tls/server.pem").into(),
                include_str!("fixtures/node-tls/server-key.pem").into(),
            ));
        }
        let target = core
            .activate_node_compat(bundle("raw-server", server), listener)
            .unwrap();
        let bound = port(&mut core, target).unwrap();
        let server_stats = core.node_observer(target).unwrap();
        // A :0 self-dial grant cannot connect to another generation's listener.
        for (dns, tcp, own_only) in [
            (false, true, false),
            (true, false, false),
            (true, false, true),
            (true, true, false),
        ] {
            let mut cfg = config(own_only);
            if own_only {
                cfg.endpoint = cfg.listen;
            }
            cfg.env.insert("PROTOCOL".into(), protocol.into());
            cfg.env.insert("PORT".into(), bound.to_string());
            cfg.ca_pem = include_str!("fixtures/node-tls/ca.pem").into();
            if dns {
                cfg.dns_hosts.push("localhost".into());
            }
            if tcp {
                cfg.endpoint = Some(([127, 0, 0, 1], bound).into());
            }
            let peer = core
                .activate_node_compat(bundle("raw-client", client), cfg)
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                core.node_wait(peer, Duration::from_millis(5)).unwrap();
                core.node_wait(target, Duration::from_millis(5)).unwrap();
                if core.scene(peer).unwrap().text_content(1) != "pending" {
                    break;
                }
            }
            assert_eq!(
                core.scene(peer).unwrap().text_content(1),
                if dns && tcp { "reply:ping" } else { "EACCES" },
                "{protocol} dns={dns} tcp={tcp} own_only={own_only} server={}",
                core.scene(target).unwrap().text_content(1)
            );
            core.close(peer).unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline
            && !core
                .scene(target)
                .unwrap()
                .text_content(1)
                .contains("CLOSED")
        {
            core.node_wait(target, Duration::from_millis(50)).unwrap();
        }
        assert!(core
            .scene(target)
            .unwrap()
            .text_content(1)
            .contains("CLOSED"));
        assert_eq!(server_stats.snapshot()["active_sockets"], 0);
        assert_eq!(server_stats.snapshot()["permission_handles"], 0);
        core.close(target).unwrap();
    }
}

#[test]
fn scoped_udp_datagrams() {
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10)).unwrap();
    let peer = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    let address = peer.local_addr().unwrap();
    let source = r#"
      const {dgram} = __cavettoNodeModules;
      const state = value => cavettoEmit(JSON.stringify([['text',2,value]]));
      cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
      const udp = dgram.createSocket('udp4');
      const port = Number(process.env.PORT);
      let denied = false;
      try { udp.bind(0,'127.0.0.1') } catch (e) {
        if (e.code !== 'EACCES') throw e;
        denied = true;
      }
      if (denied) state('DENIED');
      else {
        udp.on('error', error => state(error.code));
        udp.on('message', (bytes, info) => {
          if (info.port !== port || info.address !== '127.0.0.1') throw Error('unexpected peer');
          if (bytes.toString() !== 'pong') throw Error('unexpected payload');
          state('RECEIVED');
        });
        udp.setRecvBufferSize(10000);
        udp.setSendBufferSize(15000);
        if (udp.getRecvBufferSize() < 10000 || udp.getSendBufferSize() < 15000 || udp.setTTL(16) !== 16) {
          throw Error('fixed-peer UDP options');
        }
        let wrongPeer=false, budget=false;
        try { udp.send('wrong peer', port, '127.0.0.2') } catch (e) { wrongPeer = e.code === 'EACCES'; }
        try { udp.send(Buffer.alloc(65508),port) } catch (e) { budget = e.code === 'EMSGSIZE'; }
        if (!wrongPeer || !budget) throw Error('missing datagram bounds');
        udp.connect(port, '127.0.0.1');
        udp.send(['pi',Buffer.from('ng')], (err,size) => {
          if (err || size !== 4 || udp.getSendQueueCount() !== 0) throw Error('missing UDP ack');
        });
      }
    "#;
    let mut cfg = config(true);
    cfg.endpoint = Some(address);
    cfg.env.insert("PORT".into(), address.port().to_string());
    let denied = core
        .activate_node_compat(bundle("udp-denied", source), cfg)
        .unwrap();
    assert_eq!(core.scene(denied).unwrap().text_content(1), "DENIED");
    core.close(denied).unwrap();

    let mut cfg = config(false);
    cfg.udp = Some((([127, 0, 0, 1], 0).into(), address));
    cfg.env.insert("PORT".into(), address.port().to_string());
    let target = core
        .activate_node_compat(bundle("udp", source), cfg)
        .unwrap();
    let observer = core.node_observer(target).unwrap();
    let mut bytes = [0u8; 64];
    let (used, sender) = peer.recv_from(&mut bytes).unwrap();
    assert_eq!(&bytes[..used], b"ping");
    let unrelated = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    unrelated.send_to(b"wrong peer", sender).unwrap();
    peer.send_to(b"pong", sender).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && core.scene(target).unwrap().text_content(1) == "pending" {
        core.node_wait(target, Duration::from_millis(100)).unwrap();
    }
    assert_eq!(core.scene(target).unwrap().text_content(1), "RECEIVED");
    core.revoke_node_capability(target, "network.udp.datagram")
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && core.scene(target).unwrap().text_content(1) != "EACCES" {
        core.node_wait(target, Duration::from_millis(100)).unwrap();
    }
    assert_eq!(core.scene(target).unwrap().text_content(1), "EACCES");
    assert_eq!(observer.snapshot()["active_sockets"], 0);
    assert_eq!(observer.snapshot()["permission_handles"], 0);
    core.close(target).unwrap();
}

#[test]
fn http2_multiplexed_sessions() {
    const LISTENER: &str = r#"
        const api = require("node:http2");
        const server = process.env.TLS ? api.createSecureServer() : api.createServer();
        server.on("stream", (stream, headers) => {
            const chunks = [];
            stream.on("data", chunk => chunks.push(chunk));
            stream.on("end", () => {
                stream.respond({":status": 201, "x-echo": headers[":path"]});
                stream.end(Buffer.concat(chunks));
            });
        });
        server.listen(0, "127.0.0.1", () => {
            const state = JSON.stringify({status:"LISTENING",port:server.address().port});
            cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",state],["insert",1,2,null]]));
        });
    "#;
    const CLIENT: &str = r#"
        cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","","pending"],["insert",1,2,null]]));
        const state = text => cavettoEmit(JSON.stringify([["text",2,text]]));
        const session = require("node:http2").connect(process.env.ORIGIN);
        session.on("error", error => state(String(error)));
        let n = 0;
        for (let i=0; i<3; i++) {
            const path = "/" + i;
            const req = session.request({":path":path,":method":"POST"});
            req.on("error", error => state(String(error)));
            let ok = false, data = "";
            req.on("response", headers => {ok = headers[":status"] === 201 && headers["x-echo"] === path});
            req.on("data", chunk => data += chunk);
            req.on("end", () => {
                if (!ok || data !== "payload" + i) return state("bad response " + data);
                if (++n === 3) { state("ok"); session.close(); }
            });
            req.end("payload" + i);
        }
    "#;
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(5)).unwrap();
    for tls in [false, true] {
        let mut listener = config(true);
        if tls {
            listener.env.insert("TLS".into(), "1".into());
            listener.server_identity = Some((
                include_str!("fixtures/node-tls/server.pem").into(),
                include_str!("fixtures/node-tls/server-key.pem").into(),
            ));
        }
        let server = core
            .activate_node_compat(bundle("h2-server", LISTENER), listener)
            .unwrap();
        let bound = port(&mut core, server).unwrap();
        let mut client = config(false);
        client.endpoint = Some(([127, 0, 0, 1], bound).into());
        client.ca_pem = include_str!("fixtures/node-tls/ca.pem").into();
        let scheme = if tls { "https" } else { "http" };
        client
            .env
            .insert("ORIGIN".into(), format!("{scheme}://127.0.0.1:{bound}"));
        let target = core
            .activate_node_compat(bundle("h2-client", CLIENT), client)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.scene(target).unwrap().text_content(1) == "pending" {
            assert!(
                Instant::now() < deadline,
                "HTTP/2 session timed out, TLS={tls}"
            );
            for next in [target, server] {
                core.node_wait(next, Duration::from_millis(10)).unwrap();
            }
        }
        assert_eq!(core.scene(target).unwrap().text_content(1), "ok");
        core.close(target).unwrap();
        core.close(server).unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn scoped_child_process() {
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10)).unwrap();
    let source = r#"
      const cp = __cavettoNodeModules.child_process;
      const {spawn,execFile,spawnSync,execFileSync,execSync} = cp;
      const {promisify} = __cavettoNodeModules.util;
      const assert = __cavettoNodeModules.assert.strict;
      cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
      const state = value => cavettoEmit(JSON.stringify([['text',2,value]]));
      const check = (value,label) => { if (!value) throw Error(label) };
      const exec = (name, args, opts={}) => new Promise(resolve => {
         try { execFile(name,args,opts,(err,out,stderr)=>resolve({code:err?.code,out,stderr})); }
         catch (err) { resolve({code:err.code}); }
      });
      (async()=>{
        const message = ['cavetto $HOME'];
        assert.equal(spawnSync(process.execPath,['/unapproved.js']).error.code,'EACCES');
        const sync = spawnSync('greet',message);
        const echo = await exec('greet',message);
        if (process.env.DENIED) {
          assert.equal(sync.error.code,'EACCES');
          assert.equal(sync.status,null);
          assert.equal(sync.pid,0);
          assert.throws(()=>execFileSync('greet',message),{code:'EACCES'});
        }
        if (process.env.DENIED) {check(echo.code==='EACCES','default deny');state('DENIED');return}
        check(echo.out==='cavetto $HOME\n' && echo.stderr==='', 'fixed command output '+JSON.stringify(echo));
        assert.equal(sync.status,0);
        assert.equal(sync.signal,null);
        assert.ok(sync.pid>0);
        assert.ok(Buffer.isBuffer(sync.stdout));
        assert.deepEqual(sync.output,[null,sync.stdout,sync.stderr]);
        assert.equal(sync.stdout.toString(),echo.out);
        const fs = __cavettoNodeModules.fs;
        const outputFd = fs.openSync('/stdout','w');
        const stdio = ['ignore',outputFd,'pipe'];
        try {
          assert.equal(spawnSync('greet',['unexpected'],{stdio}).error.code,'EACCES');
          assert.equal(fs.fstatSync(outputFd).size,0);
          const redirected=spawnSync('greet',message,{stdio});
          assert.equal(redirected.status,0);
          assert.equal(redirected.stdout,null);
          assert.equal(fs.readFileSync('/stdout','utf8'),echo.out);
        } finally { fs.closeSync(outputFd); }
        assert.equal(spawnSync('greet',message,{stdio}).error.code,'EBADF');
        assert.equal(execFileSync('greet',message,{encoding:'utf8'}),echo.out);
        assert.equal(execSync("greet 'cavetto $HOME'",{encoding:'utf8'}),echo.out);
        assert.throws(()=>execSync('greet ; environment'),{code:'EACCES'});
        assert.throws(()=>execSync('greet "$HOME"'),{code:'EACCES'});
        assert.throws(()=>spawnSync('greet',['a\0b']),{code:'ERR_INVALID_ARG_VALUE'});
        assert.throws(()=>execFileSync('greet',message,{shell:true}),{code:'EACCES'});
        assert.equal(spawnSync('greet',['unexpected']).error.code,'EACCES');
        assert.equal(spawnSync('long',['30'],{timeout:20}).error.code,'ETIMEDOUT');
        assert.equal(spawnSync('greet',message,{maxBuffer:1}).error.code,'ENOBUFS');
        assert.equal(spawnSync('fail').status,1);
        assert.throws(()=>execFileSync('fail'),{status:1});
        const raw=new cp.ChildProcess();
        assert.throws(()=>raw.spawn({file:'greet',args:null}),{code:'ERR_INVALID_ARG_TYPE'});
        assert.equal(raw.spawn({file:'greet',args:['greet',...message]}),0);
        assert.ok(raw.pid>0);
        await new Promise((resolve,reject)=>{raw.once('error',reject);raw.once('close',resolve);});
        const command=promisify(cp.exec)("greet 'cavetto $HOME'");
        assert.ok(command.child.pid>0);
        assert.equal((await command).stdout,echo.out);
        assert.equal((await promisify(execFile)('greet',message)).stdout,echo.out);
        assert.deepEqual(spawnSync('greet',message,{stdio:'ignore'}).output,[null,null,null]);
        check((await exec('greet',['different'])).code==='EACCES','different args');
        check((await exec('greet',message,{shell:true})).code==='EACCES','shell');
        check((await exec('/usr/bin/echo',message)).code==='EACCES','absolute path');
        check((await exec('environment',[])).out==='', 'empty environment');
        check((await exec('greet',message,{maxBuffer:2})).code==='ERR_CHILD_PROCESS_STDIO_MAXBUFFER','pipe limit');
        check((await exec('long',['30'],{timeout:25})).code==='ETIMEDOUT','timeout');
        const text=await new Promise((resolve,reject)=>{
          let output='';
          const child=spawn('greet',message);
          const live=()=>process.getActiveResourcesInfo().includes('ProcessWrap');
          check(live(),'referenced child');
          child.unref();child.unref();
          check(!live(),'unreferenced child');
          child.ref();child.ref();
          check(live(),'referenced again');
          child.stdout.on('data',bytes=>output+=bytes.toString());
          child.on('error',reject);
          child.once('close',code=>resolve([code,output]));
        });
        check(text[0]===0 && text[1]==='cavetto $HOME\n','spawn output '+JSON.stringify(text));
        const sleeper=spawn('long',['30']);
        assert.throws(()=>sleeper.kill('not-a-signal'),{code:'ERR_UNKNOWN_SIGNAL'});
        const closed = new Promise((resolve,reject)=>{
          sleeper.once('close',(code,signal)=>resolve([code,signal]));
          sleeper.once('error',reject);
        });
        assert.equal(sleeper.kill(),true);
        assert.deepEqual(await closed,[null,'SIGTERM']);
        assert.equal(sleeper.kill(),false);
        const active=exec('long',['30']);
        state('REVOKE');
        check((await active).code==='EACCES','revoked in flight');
        check((await exec('greet',message)).code==='EACCES','revoked new command');
        assert.equal(spawnSync('greet',message).error.code,'EACCES');
        state('PASS');
      })().catch(e=>state('FAIL: '+e.message+' '+e.stack));
    "#;
    for denied in [true, false] {
        let mut cfg = config(false);
        cfg.app_files = true;
        if denied {
            cfg.env.insert("DENIED".into(), "1".into());
        } else {
            cfg.entry = Some(cavetto_spidermonkey::NodeEntry::Parent {
                argv: vec!["/approved.js".into()],
                source: source.to_string(),
            });
            cfg.commands = BTreeMap::from([
                (
                    "greet".into(),
                    ("/usr/bin/echo".into(), vec!["cavetto $HOME".into()]),
                ),
                ("long".into(), ("/usr/bin/sleep".into(), vec!["30".into()])),
                ("fail".into(), ("/usr/bin/false".into(), vec![])),
                ("environment".into(), ("/usr/bin/env".into(), vec![])),
            ]);
        }
        let target = core
            .activate_node_compat(bundle("child-process", source), cfg)
            .unwrap();
        let observer = core.node_observer(target).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut revoked = false;
        loop {
            let status = core.scene(target).unwrap().text_content(1);
            if !matches!(status.as_str(), "pending" | "REVOKE") || Instant::now() >= deadline {
                assert_eq!(status, if denied { "DENIED" } else { "PASS" });
                break;
            }
            if status == "REVOKE" && !revoked {
                assert_eq!(observer.snapshot()["permission_handles"], 1);
                core.revoke_node_capability(target, "process.exec.fixed")
                    .unwrap();
                revoked = true;
            }
            core.node_wait(target, Duration::from_millis(100)).unwrap();
        }
        assert_eq!(observer.snapshot()["permission_handles"], 0);
        core.close(target).unwrap();
    }
}

#[test]
fn instance_local_udp_and_unreferenced_timers() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10))?;
    let cfg = || {
        let mut cfg = config(false);
        let addr = ([127, 0, 0, 1], 0).into();
        cfg.udp = Some((addr, addr));
        cfg
    };
    let a = core.activate_node_compat(bundle("udp-a", r#"
        const s = __cavettoNodeModules.dgram.createSocket('udp4');
        s.bind(0);
        cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',String(s.address().port)],['insert',1,2,null]]));
        const t = setInterval(()=>{}, 60000);
        t.unref(); t.ref(); t.unref(); t.refresh();
    "#), cfg())?;
    let obs = core.node_observer(a)?;
    assert_eq!(obs.snapshot()["referenced_timers"], 0);
    // refresh cancels the previous schedule synchronously, but the reactor
    // drops its task guard asynchronously after observing cancellation.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && obs.snapshot()["active_timers"] != 1 {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(obs.snapshot()["active_timers"], 1);
    let mut other = cfg();
    other.env.insert("PORT".into(), core.scene(a)?.text_content(1));
    let b = core.activate_node_compat(bundle("udp-b", r#"
        const s = __cavettoNodeModules.dgram.createSocket('udp4');
        s.bind(0);
        const assert = __cavettoNodeModules['assert/strict'];
        const port = Number(process.env.PORT);
        assert.throws(()=>s.send('outside',port,'127.0.0.1'),{code:'EACCES'});
        const other = __cavettoNodeModules.dgram.createSocket('udp4');
        other.connectSync(port,'127.0.0.1');
        assert.throws(()=>other.send('outside'),{code:'EACCES'});
        other.disconnect();
        other.connectSync(s.address().port,'127.0.0.2');
        assert.throws(()=>other.send('wrong address'),{code:'EACCES'});
        other.close();
        const v6 = __cavettoNodeModules.dgram.createSocket('udp6');
        assert.throws(()=>v6.bindSync(),{code:'EACCES'});
        v6.close();
        process.exit();
    "#), other)?;
    assert_eq!(core.node_exit_code(b)?, Some(0));
    core.close(b)?;
    assert_eq!(obs.snapshot()["active_sockets"], 1);
    core.close(a)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let snapshot = obs.snapshot();
        if snapshot["active_sockets"] == 0 && snapshot["active_timers"] == 0
            && snapshot["permission_handles"] == 0
        {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    for key in ["active_timers", "active_sockets", "permission_handles"] {
        assert_eq!(obs.snapshot()[key], 0, "{key}");
    }
    Ok(())
}

#[test]
fn listener_revocation_cancels_a_pending_tls_handshake_without_js(
) -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10))?;
    let mut cfg = config(true);
    cfg.server_identity = Some((
        include_str!("fixtures/node-tls/server.pem").into(),
        include_str!("fixtures/node-tls/server-key.pem").into(),
    ));
    let app = bundle(
        "pending-tls",
        r#"
        const {tls} = __cavettoNodeModules;
        cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","","waiting"],["insert",1,2,null]]));
        const server = tls.createServer({}, () => { throw Error("unverified connection"); });
        server.listen(0, "127.0.0.1", () => {
            const value = JSON.stringify({status: "LISTENING", port: server.address().port});
            cavettoEmit(JSON.stringify([["text", 2, value]]));
        });
        "#,
    );
    let target = core.activate_node_compat(app, cfg)?;
    let bound = port(&mut core, target)?;
    let observer = core.node_observer(target)?;
    // Connect TCP, but withhold ClientHello so TLS cannot complete on its own.
    let mut peer = socket(bound, false);
    let admitted = Instant::now() + Duration::from_secs(2);
    while observer.snapshot()["active_sockets"] != 1 {
        assert!(Instant::now() < admitted, "socket was never admitted");
        thread::sleep(Duration::from_millis(2));
    }
    core.revoke_node_capability(target, "network.tcp.listen")?;
    // Require cleanup before the independent five-second handshake timeout.
    let released = Instant::now() + Duration::from_secs(2);
    loop {
        let metrics = observer.snapshot();
        if [
            "active_sockets",
            "active_listeners",
            "queued_bytes",
            "permission_handles",
        ]
        .iter()
        .all(|key| metrics[*key] == 0)
        {
            break;
        }
        assert!(
            Instant::now() < released,
            "pending TLS resources retained: {metrics}"
        );
        thread::sleep(Duration::from_millis(2));
    }
    closed(&mut peer);
    assert!(TcpStream::connect(("127.0.0.1", bound)).is_err());
    core.close(target)?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn unix_tls_reports_the_leaf_used_by_the_accepted_socket() -> Result<(), Box<dyn std::error::Error>>
{
    use std::os::{fd::AsRawFd, unix::net::UnixStream};
    let root = tempfile::tempdir()?;
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10))?;
    let run = bundle(
        "unix-tls",
        r#"
        const {fs, tls} = __cavettoNodeModules;
        fs.mkdirSync("/run", {recursive: true});
        const state = value => cavettoEmit(JSON.stringify([["text", 2, value]]));
        cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","","waiting"],["insert",1,2,null]]));
        const server = tls.createServer({}, socket => {
            const leaf = socket.getX509Certificate();
            socket.end(leaf.raw);
            server.close(() => state("closed"));
        });
        server.listen({path: "/run/leaf.sock"}, () => state("ready"));
        "#,
    );
    let dir = core.app_sandbox_dir(&run).join("storage/node-files/run");
    let mut cfg = config(false);
    cfg.app_files = true;
    cfg.unix_listen = Some("/run/leaf.sock".into());
    cfg.server_identity = Some((
        include_str!("fixtures/node-tls/server.pem").into(),
        include_str!("fixtures/node-tls/server-key.pem").into(),
    ));
    let target = core.activate_node_compat(run, cfg)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while core.scene(target)?.text_content(1) != "ready" {
        assert!(Instant::now() < deadline, "TLS listener did not start");
        core.node_wait(target, Duration::from_millis(20))?;
    }
    let directory = std::fs::File::open(&dir)?;
    let path = format!("/proc/self/fd/{}/leaf.sock", directory.as_raw_fd());
    let socket = UnixStream::connect(path)?;
    socket.set_read_timeout(Some(Duration::from_secs(8)))?;
    socket.set_write_timeout(Some(Duration::from_secs(8)))?;
    let client = thread::spawn(move || {
        let mut peer = tls_client(socket);
        let mut leaf = Vec::new();
        peer.read_to_end(&mut leaf).unwrap();
        peer.conn.send_close_notify();
        peer.flush().unwrap();
        assert_eq!(leaf, peer.conn.peer_certificates().unwrap()[0].as_ref());
    });
    while core.scene(target)?.text_content(1) != "closed" {
        assert!(Instant::now() < deadline, "TLS listener did not close");
        core.node_wait(target, Duration::from_millis(20))?;
    }
    client.join().unwrap();
    core.close(target)?;
    assert!(!dir.join("leaf.sock").exists());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn app_private_unix_socket_lifetime() -> Result<(), String> {
    use std::os::unix::{fs::FileTypeExt, net::UnixStream};
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10))?;
    let run = bundle("unix-server", r#"
        const {fs,net} = __cavettoNodeModules;
        const assert = __cavettoNodeModules['assert/strict'];
        fs.mkdirSync('/run', {recursive:true});
        assert.throws(()=>net.createServer().listen('/other.sock'), {code:'EACCES'});
        const server = net.createServer(client => {
          client.once('data', bytes => client.end(bytes));
        });
        const state = s => cavettoEmit(JSON.stringify([['text',2,s]]));
        cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','waiting'],['insert',1,2,null]]));
        server.listen({path:'/run/echo.sock'},()=>{
            assert.equal(server.address(),'/run/echo.sock');
            assert(fs.statSync(server.address()).isSocket());
            const entries = fs.readdirSync('/run',{recursive:true,withFileTypes:true});
            assert.equal(entries.length,1);
            assert(entries[0].isSocket()&&!entries[0].isDirectory());
            state('ready');
        });
        globalThis.__cavettoReceive = replace => {
            if(replace) {
                fs.unlinkSync(server.address());
                fs.writeFileSync(server.address(),'replacement');
            }
            server.close(()=>state('closed'));
            return true;
        };
    "#);
    let dir = core.app_sandbox_dir(&run).join("storage/node-files/run");
    let path = dir.join("echo.sock");
    for replace in [false,true] {
        let mut cfg = config(false);
        cfg.app_files = true;
        cfg.unix_listen = Some("/run/echo.sock".into());
        let t = core.activate_node_compat(run.clone(),cfg)?;
        let deadline = Instant::now()+Duration::from_secs(5);
        while core.scene(t)?.text_content(1)!="ready" {
            assert!(Instant::now()<deadline);
            core.node_wait(t,Duration::from_millis(20))?;
        }
        assert!(path.symlink_metadata().unwrap().file_type().is_socket());
        let file = std::fs::File::open(&dir).unwrap();
        use std::os::fd::AsRawFd;
        let name = format!("/proc/self/fd/{}/echo.sock",file.as_raw_fd());
        let mut peer = UnixStream::connect(name).unwrap();
        peer.write_all(b"pong").unwrap();
        peer.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
        let mut reply = [0;4];
        let mut offset = 0;
        while offset<4 {
            assert!(Instant::now()<deadline);
            core.node_wait(t,Duration::from_millis(5))?;
            match peer.read(&mut reply[offset..]) {
                Ok(0)=>panic!("premature socket EOF"),
                Ok(n)=>offset+=n,
                Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>{},
                Err(e)=>panic!("{e}"),
            }
        }
        assert_eq!(&reply,b"pong");
        drop(peer);
        core.message(t,&serde_json::json!(replace))?;
        while core.scene(t)?.text_content(1)!="closed" {
            assert!(Instant::now()<deadline);
            core.node_wait(t,Duration::from_millis(20))?;
        }
        if replace { assert_eq!(std::fs::read(&path).unwrap(),b"replacement"); }
        else { assert!(!path.exists()); }
        core.close(t)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn verified_https_streams_with_bound_source() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10))?;
    let mut cfg = config(true);
    cfg.endpoint = cfg.listen;
    cfg.ca_pem = include_str!("fixtures/node-tls/ca.pem").into();
    cfg.server_identity = Some((
        include_str!("fixtures/node-tls/server.pem").into(),
        include_str!("fixtures/node-tls/server-key.pem").into(),
    ));
    let run = bundle("verified-echo", r#"
        const {https} = __cavettoNodeModules;
        const assert = __cavettoNodeModules['assert/strict'];
        cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','waiting'],['insert',1,2,null]]));
        let requests = 0;
        const server = https.createServer((req,res)=>{
            assert.equal(++requests,1);
            assert.equal(req.socket.remoteAddress,'127.0.0.2');
            req.pipe(res);
        });
        server.listen(0,'127.0.0.1',()=>{
            const opts = {agent:false,host:'127.0.0.1',port:server.address().port,localAddress:'127.0.0.2'};
            const bad = https.get({...opts,servername:'wrong.example',rejectUnauthorized:false},
                ()=>assert.fail('accepted wrong certificate name'));
            bad.once('error',()=>{
                const body = Buffer.alloc(65536,42);
                const req = https.request({...opts,method:'POST'}, res=>{
                    assert(req.socket.authorized);
                    const chunks = [];
                    let received = 0;
                    res.pause();
                    res.on('data',chunk=>{
                        chunks.push(chunk);
                        received += chunk.length;
                        if(received===body.length+1) req.end();
                    });
                    res.on('end',()=>{
                        assert.deepEqual(Buffer.concat(chunks),Buffer.concat([Buffer.from('a'),body]));
                        server.close(()=>cavettoEmit(JSON.stringify([['text',2,'done']])));
                    });
                    assert.equal(req.write(body),false);
                    res.resume();
                });
                req.write('a');
            });
        });
    "#);
    let t = core.activate_node_compat(run, cfg)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while core.scene(t)?.text_content(1) != "done" {
        assert!(Instant::now() < deadline);
        core.node_wait(t, Duration::from_millis(20))?;
    }
    core.close(t)?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn loopback_alias_keeps_sni_and_checks_the_host_identity() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10))?;
    let mut cfg = config(true);
    cfg.endpoint = cfg.listen;
    cfg.ca_pem = include_str!("fixtures/node-tls/ca.pem").into();
    cfg.server_identity = Some((
        include_str!("fixtures/node-tls/server.pem").into(),
        include_str!("fixtures/node-tls/server-key.pem").into(),
    ));
    cfg.local_tls_aliases.insert("service.test".into(), "127.0.0.1".into());
    cfg.local_tls_aliases.insert("bad.test".into(), "other.test".into());
    let app = bundle("loopback-alias", r#"
        const {https} = __cavettoNodeModules;
        const assert = __cavettoNodeModules['assert/strict'];
        cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','waiting'],['insert',1,2,null]]));
        const server = https.createServer((req,res)=>{
            assert.equal(req.socket.servername,'service.test');
            res.end('ok');
        });
        server.listen(0,'127.0.0.1',()=>{
            const opts = {agent:false,host:'127.0.0.1',port:server.address().port,servername:'service.test'};
            const forbidden = () => assert.fail('accepted invalid name');
            https.get(opts,forbidden).once('error',()=>{
                https.get({...opts,servername:'bad.test',rejectUnauthorized:false},forbidden).once('error',()=>{
                    https.get({...opts,rejectUnauthorized:false},res=>{
                        assert.equal(res.socket.authorized,false);
                        assert.equal(res.socket.authorizationError,'ERR_TLS_CERT_ALTNAME_INVALID');
                        res.on('end',()=>server.close(()=>cavettoEmit(JSON.stringify([['text',2,'done']]))));
                        res.resume();
                    });
                });
            });
        });
    "#);
    let target = core.activate_node_compat(app, cfg)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while core.scene(target)?.text_content(1) != "done" {
        assert!(Instant::now() < deadline);
        core.node_wait(target, Duration::from_millis(20))?;
    }
    core.close(target)?;
    Ok(())
}

#[test]
fn managed_http2_scoped_requests_and_revocation() {
    const LISTENER: &str = r#"
        const api = require("node:http2");
        const server = process.env.TLS ? api.createSecureServer() : api.createServer();
        server.on("stream", (stream, headers) => {
            stream.on("error", ()=>{});
            if (headers[":path"] === "/ok/hold") {
                cavettoEmit(JSON.stringify([["text",2,"holding"]]));
                return;
            }
            if (headers[":path"] !== "/ok" || headers[":method"] !== "GET") {
                stream.respond({ ":status": 400 });
                stream.end();
                return;
            }
            stream.respond({ ":status": 200, "x-echo": headers[":path"] });
            stream.end("ok");
        });
        server.listen(0, "127.0.0.1", () => {
            const state = JSON.stringify({status:"LISTENING",port:server.address().port});
            cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",state],["insert",1,2,null]]));
        });
    "#;
    const CLIENT: &str = r#"
        const api = __cavettoNodeModules.http2;
        const origin = process.env.ORIGIN;
        const attempts = [
            {name:"ok",input:{":method":"GET",":path":"/ok"}},
            {name:"path",input:{":method":"GET",":path":"/other"}},
            {name:"post",input:{":method":"POST",":path":"/ok"}},
            {name:"authority",input:{":method":"GET",":path":"/ok",":authority":"evil.example"}},
            {name:"scheme",input:{":method":"GET",":path":"/ok",":scheme":origin.startsWith("https:")?"http":"https"}},
            {name:"host",input:{":method":"GET",":path":"/ok",host:"evil.example"}},
        ];
        cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","","pending"],["insert",1,2,null]]));
        const state = value => cavettoEmit(JSON.stringify([["text",2,value]]));
        const session = api.connect(origin);
        session.on("error", error => {
            if(error.code!=="EACCES") state("session-error:"+error);
        });
        async function run(){
            const results=[];
            for (const {name,input} of attempts) {
                const code=await new Promise(resolve=>{
                    const req=session.request(input);
                    req.on("error", error=>resolve(error.code || error.message));
                    req.on("response", headers=>resolve(headers[":status"]));
                    req.resume();
                    if(!req.writableEnded)req.end();
                });
                results.push([name,code]);
            }
            const pending=session.request({":path":"/ok/hold"});
            pending.on("error",error=>state(JSON.stringify([results,error.code])));
            pending.on("response",()=>state("unexpected response"));
            if(origin.startsWith("https:")) session.close();
        }
        run().catch(error=>state("request-error:"+error));
    "#;
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10)).unwrap();
    for tls in [false, true] {
        let mut listener = config(true);
        if tls {
            listener.env.insert("TLS".into(), "1".into());
            listener.server_identity = Some((
                include_str!("fixtures/node-tls/server.pem").into(),
                include_str!("fixtures/node-tls/server-key.pem").into(),
            ));
        }
        let server = core
            .activate_node_compat(bundle("managed-h2-server", LISTENER), listener)
            .unwrap();
        let bound = port(&mut core, server).unwrap();
        let scheme = if tls { "https" } else { "http" };
        let origin = format!("{scheme}://127.0.0.1:{bound}");
        let ca_pem = include_str!("fixtures/node-tls/ca.pem").to_string();
        let endpoint = ([127, 0, 0, 1], bound).into();
        let client_bundle = Bundle::from_trusted_manifest(
            &serde_json::json!({
                "artifact_id":"managed-h2-client",
                "node_compat":true,
                "artifact_digest":format!("{:x}", Sha256::digest(CLIENT.as_bytes())),
            })
            .to_string(),
            CLIENT.into(),
        )
        .unwrap();
        core.configure_node_apps_with_http(
            move |_| {
                let mut client = config(false);
                client.endpoint = Some(endpoint);
                client.ca_pem = ca_pem.clone();
                client.env.insert("ORIGIN".into(), origin.clone());
                let scope = cavetto_capability_gateway::network::HttpScope::new(
                    "GET",
                    &format!("{origin}/ok"),
                )
                .unwrap();
                Some((client, vec![scope]))
            },
            |_| {},
        );
        let target = core.activate(client_bundle, &["network.http"]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut revoked = false;
        while core.scene(target).unwrap().text_content(1) == "pending" {
            let state = core.scene(server).unwrap().text_content(1);
            assert!(
                Instant::now() < deadline,
                "HTTP/2 TLS={tls} stalled, listener={state}"
            );
            if !revoked && state == "holding" {
                core.revoke_node_capability(target, "network.http").unwrap();
                revoked = true;
            }
            for next in [target, server] {
                core.node_wait(next, Duration::from_millis(10)).unwrap();
            }
        }
        let text = core.scene(target).unwrap().text_content(1);
        assert!(revoked, "{text}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap(),
            serde_json::json!([
                [
                    ["ok", 200],
                    ["path", "EACCES"],
                    ["post", "EACCES"],
                    ["authority", "EACCES"],
                    ["scheme", "EACCES"],
                    ["host", "EACCES"]
                ],
                "EACCES"
            ])
        );
        core.close(target).unwrap();
        core.close(server).unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn self_signed_tls_trust_and_paired_loopback() -> Result<(), Box<dyn std::error::Error>> {
    let identity = rcgen::generate_simple_self_signed(vec!["echo.test".to_owned()])?;
    let pem = identity.cert.pem();
    let root = tempfile::tempdir()?;
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10))?;
    let mut cfg = config(true);
    cfg.endpoint = cfg.listen;
    cfg.dual_stack_loopback = std::net::TcpListener::bind("[::1]:0").is_ok();
    cfg.ca_pem = pem.clone();
    cfg.server_identity = Some((
        pem.clone(),
        identity.key_pair.serialize_pem(),
    ));
    cfg.env.insert("ECHO_CA".to_owned(), pem);
    cfg.env
        .insert("V6".to_owned(), cfg.dual_stack_loopback.to_string());
    let app = bundle(
        "paired-https",
        r#"
        const {https} = __cavettoNodeModules;
        const assert = __cavettoNodeModules['assert/strict'];
        const ipv6 = process.env.V6==='true';
        cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','waiting'],['insert',1,2,null]]));
        const seen = [];
        const server = () => https.createServer((req,res)=>{
            assert.equal(req.socket.servername,'echo.test');
            seen.push(req.socket.localAddress);
            res.end('ok');
        });
        assert.throws(()=>server().listen(443,'::1'),{code:'EACCES'});
        const v4=server(),v6=server();
        v4.listen(0,'127.0.0.1',()=>{
            const port=v4.address().port;
            const opts={host:'echo.test',port,lookup(host,options,cb){
                assert.equal(host,'echo.test');
                assert.equal(options.all,true);
                cb(null,[{address:'::1',family:6},{address:'127.0.0.1',family:4}]);
            }};
            function checkCA(){
                const req=https.get({...opts,ca:process.env.ECHO_CA},res=>{
                    assert.equal(req.socket.authorized,true);
                    assert.equal(req.socket.authorizationError,null);
                    res.resume();
                    res.on('end',()=>{
                        assert.deepEqual(seen,['127.0.0.1',ipv6?'::1':'127.0.0.1']);
                        if(ipv6)v6.close();
                        v4.close(()=>cavettoEmit(JSON.stringify([['text',2,'done']])));
                    });
                });
            }
            const denied=https.get(opts,()=>assert.fail('missing application CA'));
            denied.once('error',err=>{
                assert.equal(err.code,'DEPTH_ZERO_SELF_SIGNED_CERT');
                const req=https.get({...opts,rejectUnauthorized:false},res=>{
                    assert.equal(req.socket.authorized,false);
                    assert.equal(req.socket.authorizationError,'DEPTH_ZERO_SELF_SIGNED_CERT');
                    res.resume();
                    res.on('end',()=>ipv6?v6.listen(port,'::1',checkCA):checkCA());
                });
            });
        });
    "#,
    );
    let t = core.activate_node_compat(app, cfg)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while core.scene(t)?.text_content(1) != "done" {
        assert!(Instant::now() < deadline);
        core.node_wait(t, Duration::from_millis(20))?;
    }
    core.close(t)?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn reservations_release_without_a_js_turn() -> Result<(), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(10))?;
    let run = bundle("reserved-sockets", r#"
        const {net} = __cavettoNodeModules;
        const assert = __cavettoNodeModules['assert/strict'];
        const host = '127.0.0.1';
        const tcp = new net.BoundSocket({host});
        const {port} = tcp.address();
        assert.throws(()=>new net.BoundSocket({host,port}),{code:'EADDRINUSE'});
        const client = new net.Socket({handle:tcp});
        assert.strictEqual(client.localPort,port);
        assert.strictEqual(client.localAddress,host);
        assert.throws(()=>tcp.fd(),{code:'ERR_SOCKET_HANDLE_ADOPTED'});
        const pipe = new net.BoundSocket({path:'/held.sock'});
        assert.throws(()=>new net.BoundSocket({path:'/other.sock'}),{code:'EACCES'});
        globalThis.hold = [client,pipe];
        cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',String(port)],['insert',1,2,null]]));
    "#);
    let path = core.app_sandbox_dir(&run).join("storage/node-files/held.sock");
    let mut cfg = config(true);
    cfg.app_files = true;
    cfg.unix_bindings.push("/held.sock".into());
    let target = core.activate_node_compat(run, cfg)?;
    let port = core.scene(target)?.text_content(1).parse::<u16>().expect("bound port");
    let endpoint = ("127.0.0.1",port);
    assert!(path.exists());
    assert!(std::net::TcpListener::bind(endpoint).is_err());
    assert!(TcpStream::connect(endpoint).is_err());
    core.revoke_node_capability(target,"network.tcp.listen")?;
    core.revoke_node_capability(target,"network.unix.listen")?;
    let deadline = Instant::now()+Duration::from_secs(5);
    while path.exists() || std::net::TcpListener::bind(endpoint).is_err() {
        assert!(Instant::now()<deadline,"revoked reservation still owns its endpoint");
        thread::sleep(Duration::from_millis(10));
    }
    core.close(target)?;
    Ok(())
}
