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
    Box::new(rustls::StreamOwned::new(conn, s))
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
