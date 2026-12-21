#![cfg(all(feature = "node-compat", not(target_os = "wasi")))]
// Spec: docs/specs/node-compat.md
use cavetto_spidermonkey::{Bundle, NodeConfig, Runtime, Target};
use sha2::{Digest, Sha256};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

const BOOT: &str = include_str!("../../../tools/node-compat/dist/bootstrap.js");
const SOURCE: &str = include_str!("../../../dist/node-smoke.js");
const MANIFEST: &str = include_str!("../../../dist/node-smoke.js.manifest.json");

fn packaged() -> Bundle {
    Bundle::from_trusted_manifest(MANIFEST, SOURCE.to_owned()).unwrap()
}

fn finish(rt: &mut Runtime, target: Target, rx: &mpsc::Receiver<Target>) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let text = rt.scene(target).unwrap().text_content(1);
        if text != "pending" {
            assert_eq!(text, format!("{:x}", Sha256::digest(b"hello")));
            break;
        }
        let ready = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("no Node readiness notification while application was pending");
        assert_eq!(rt.pump_node_ready(ready).unwrap(), ready == target);
    }
}

#[test]
fn manifest_bootstrap_wake_and_reload() {
    let root = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(root.path().into(), Duration::from_secs(5)).unwrap();
    assert!(packaged().requires_node());
    assert!(rt.activate(packaged(), &[]).is_err());
    let (tx, rx) = mpsc::channel();
    rt.configure_node_apps(
        |_| Some(NodeConfig::sandboxed(BOOT)),
        move |target| {
            tx.send(target).expect("owner still receiving");
        },
    );
    let first = rt.activate(packaged(), &[]).unwrap();
    finish(&mut rt, first, &rx);
    let path = rt
        .app_sandbox_dir(&packaged())
        .join("storage/node-files/result.txt");
    assert_eq!(std::fs::read(path).unwrap(), b"hello");

    let mut contradictory: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    contradictory["build_profile"] = "debug".into();
    assert!(Bundle::from_trusted_manifest(&contradictory.to_string(), SOURCE.into()).is_err());
    let source = "throw new Error('candidate failed')";
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["artifact_digest"] = format!("{:x}", Sha256::digest(source)).into();
    let broken = Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap();
    assert!(rt.reload(first, broken, &[]).is_err());
    assert!(rt.scene(first).is_ok());
    let exited =
        r#"cavettoEmit(JSON.stringify([["create",1,"fragment","",""]])); process.exit(1);"#;
    manifest["artifact_digest"] = format!("{:x}", Sha256::digest(exited)).into();
    let candidate = Bundle::from_trusted_manifest(&manifest.to_string(), exited.into()).unwrap();
    assert!(rt.reload(first, candidate.clone(), &[]).is_err());
    let exited_target = rt.activate(candidate.clone(), &[]).unwrap();
    assert_eq!(rt.node_exit_code(exited_target).unwrap(), Some(1));
    assert!(rt.reload(exited_target, candidate, &[]).is_err());
    assert_eq!(rt.node_exit_code(exited_target).unwrap(), Some(1));
    let recovered = rt.reload(exited_target, packaged(), &[]).unwrap();
    assert!(rt.subject(recovered).unwrap().is_live());
    rt.close(recovered).unwrap();
    assert!(rt.subject(first).unwrap().is_live());
    assert_eq!(
        rt.scene(first).unwrap().text_content(1),
        format!("{:x}", Sha256::digest(b"hello"))
    );
    let next = rt.reload(first, packaged(), &[]).unwrap();
    assert!(!rt.pump_node_ready(first).unwrap());
    // Retire a candidate with pending worker activity before its first pump.
    let last = rt.reload(next, packaged(), &[]).unwrap();
    assert!(!rt.pump_node_ready(next).unwrap());
    finish(&mut rt, last, &rx);
    rt.close(last).unwrap();
    assert!(!rt.pump_node_ready(last).unwrap());
}

#[test]
fn process_exit_is_instance_local_and_stops_jobs() -> Result<(), String> {
    fn bundle(id: &str, source: &str) -> Result<Bundle, String> {
        let manifest = serde_json::json!({
            "artifact_id": id,
            "artifact_digest": format!("{:x}", Sha256::digest(source)),
        });
        Bundle::from_trusted_manifest(&manifest.to_string(), source.into())
    }

    let root = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(root.path().into(), Duration::from_secs(5))?;
    let config = || NodeConfig::sandboxed(BOOT);
    let peer = "globalThis.__cavettoReceive = x => x;";
    let live = rt.activate_node_compat(bundle("peer", peer)?, config())?;
    for (i, trigger) in [
        "quit()",
        "process.nextTick(quit)",
        "Promise.resolve().then(quit)",
        "setTimeout(quit, 1)",
        "globalThis.__cavettoReceive = quit",
    ]
    .iter()
    .enumerate()
    {
        let id = format!("exit-{i}");
        let source = r#"
          const assert = __cavettoNodeModules['assert/strict'];
          assert.equal(typeof globalThis.__cavettoNodeExit, 'undefined');
          assert.throws(() => process.exit({}), {code:'ERR_INVALID_ARG_TYPE'});
          assert.throws(() => { process.exitCode = 1.5; }, {code:'ERR_OUT_OF_RANGE'});
          process.exitCode = '19';
          cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','running'],['insert',1,2,null]]));
          const publish = value => cavettoEmit(JSON.stringify([['text',2,value]]));
          process.on('exit', code => publish('exit ' + code));
          function quit() {
            Promise.resolve().then(() => publish('late'));
            try { process.exit(); } catch { publish('caught'); }
            publish('continued');
          }
        "#;
        let target = rt.activate_node_compat(bundle(&id, &format!("{source}\n{trigger}"))?, config())?;
        if i == 3 {
            let deadline = Instant::now() + Duration::from_secs(3);
            while rt.node_exit_code(target)?.is_none() {
                assert!(Instant::now() < deadline);
                rt.node_wait(target, Duration::from_millis(20))?;
            }
        } else if i == 4 {
            assert_eq!(
                rt.message(target, &serde_json::json!(1)).unwrap_err(),
                "application exited before replying"
            );
        }
        assert_eq!(rt.node_exit_code(target)?, Some(19));
        assert_eq!(rt.scene(target)?.text_content(1), "exit 19");
        assert!(rt.subject(target).is_err());
        assert!(!rt.pump_node_ready(target)?);
        assert!(rt.message(target, &serde_json::json!(0)).is_err());
        assert_eq!(rt.message(live, &serde_json::json!(i))?, i);
        let replacement = rt.reload_node_compat(target, bundle(&id, peer)?, config())?;
        assert_eq!(rt.node_exit_code(replacement)?, None);
        assert_eq!(rt.message(replacement, &serde_json::json!(17))?, 17);
        rt.close(replacement)?;
    }
    rt.close(live)
}

fn wait_http_state(rt: &mut Runtime, t: Target, expected: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let text = rt.scene(t)?.text_content(1);
        if text == expected {
            return Ok(());
        }
        if text.starts_with("test-error:") || Instant::now() >= deadline {
            return Err(format!("expected {expected}, got {text}"));
        }
        rt.node_wait(t, Duration::from_millis(50))?;
    }
}

#[test]
fn managed_http_scope_revokes_network_capability() -> Result<(), String> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();

    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(err)
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(2))
                }
                Err(err) => panic!("accept: {err}"),
            }
        };
        socket
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        for _ in 0..2 {
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                socket.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
                assert!(request.len() < 16384);
            }
            assert!(request.starts_with(b"GET /allowed HTTP/1.1\r\n"));
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\nok",
                )
                .unwrap();
        }
        // Closing the generation must produce EOF without a third request.
        assert_eq!(socket.read(&mut [0]).unwrap(), 0);
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    });

    let temp = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(temp.path().into(), Duration::from_secs(10))?;

    let bundle = |expect_denied: bool| {
        let source = format!(
            "const port = {}, expectDenied = {expect_denied};\n{}",
            addr.port(),
            r#"
            const {http, https} = __cavettoNodeModules;
            cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
            const state = v => cavettoEmit(JSON.stringify([['text',2,v]]));
            const agent = new http.Agent({keepAlive:true, maxSockets:1});
            const base = {hostname:'127.0.0.1', port, path:'/allowed'};
            const request = (options, client = http) => new Promise((resolve, reject) => {
                const req = client.get({...base, agent:client===http?agent:false, ...options}, res => {
                    let body = '';
                    res.setEncoding('utf8');
                    res.on('data', chunk => { body += chunk; });
                    res.on('end', () => resolve({status:res.statusCode, body}));
                });
                req.on('error', reject);
            });
            async function denied(options, client){
                try { await request(options,client); throw Error("unexpected admission"); }
                catch(e) { if(e.code!=="EACCES")throw e; }
            }
            let held;
            async function run(){
                if(expectDenied){
                    await denied();
                    state('no-access');
                    return;
                }
                for(const options of [{method:"POST"},{path:"/allowed-other"},{headers:{Host:"other.test"}}]){
                    await denied(options);
                }
                await denied({},https);
                for(let i=0;i<2;i++){
                    const result=await request();
                    if(result.status!==200||result.body!=='ok')throw Error('bad response');
                }
                held=http.request({...base,agent});
                held.once('socket',()=>state('assigned'));
                held.once('error',e=>state(e.code));
            }
            run().catch(e=>state('test-error:'+e));
            globalThis.__cavettoReceive = msg => {
                if(msg.third)held.end();
                else denied().then(()=>state('revoked'),e=>state('test-error:'+e));
                return JSON.stringify({accepted:true});
            };
            "#,
        );
        let manifest = serde_json::json!({
            "artifact_id": "http-scope",
            "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
            "node_compat": true,
        });
        Bundle::from_trusted_manifest(&manifest.to_string(), source)
    };
    let config = move || {
        let mut cfg = NodeConfig::sandboxed(BOOT);
        cfg.endpoint = Some(addr);
        cfg
    };
    // Neither the declaration nor the trusted TCP endpoint supplies a URL scope.
    rt.configure_node_apps(move |_| Some(config()), |_| {});
    let no_grant = rt.activate(bundle(true)?, &["network.http"])?;
    wait_http_state(&mut rt, no_grant, "no-access")?;
    rt.close(no_grant)?;
    rt.configure_node_apps_with_http(
        move |_| {
            let scope = cavetto_capability_gateway::network::HttpScope::new(
                "GET",
                &format!("http://{addr}/allowed"),
            )
            .unwrap();
            Some((config(), vec![scope]))
        },
        |_| {},
    );
    let undeclared = rt.activate(bundle(true)?, &[])?;
    wait_http_state(&mut rt, undeclared, "no-access")?;
    rt.close(undeclared)?;
    let target = rt.activate(bundle(false)?, &["network.http"])?;
    wait_http_state(&mut rt, target, "assigned")?;
    rt.revoke_node_capability(target, "network.http")?;
    rt.message(target, &serde_json::json!({"third":true}))?;
    wait_http_state(&mut rt, target, "EACCES")?;
    rt.message(target, &serde_json::json!({"third":false}))?;
    wait_http_state(&mut rt, target, "revoked")?;
    rt.close(target)?;
    server.join().unwrap();
    Ok(())
}

#[test]
fn revoking_network_http_closes_pending_get_but_keeps_tcp_net() -> Result<(), String> {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let (request_tx, request_rx) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let accept = || loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(err)
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(2))
                }
                Err(err) => panic!("accept: {err}"),
            }
        };
        let mut socket = accept();
        socket
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            socket.read_exact(&mut byte).unwrap();
            request.push(byte[0]);
            assert!(request.len() < 16384);
        }
        assert!(request.starts_with(b"GET /pending HTTP/1.1\r\n"));
        request_tx
            .send(())
            .expect("owner waits for request headers");
        assert_eq!(
            socket.read(&mut [0]).unwrap(),
            0,
            "revocation should close the HTTP socket"
        );
        let mut tcp = accept();
        tcp.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
        let mut ping = [0; 4];
        tcp.read_exact(&mut ping).unwrap();
        assert_eq!(&ping, b"ping");
        tcp.write_all(b"pong").unwrap();
    });
    let temp = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(temp.path().into(), Duration::from_secs(10))?;
    let source = format!(
        "const port = {};\n{}",
        addr.port(),
        r#"
        const {http, net} = __cavettoNodeModules;
        cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
        const state = v => cavettoEmit(JSON.stringify([['text',2,v]]));
        const req = http.get({hostname:'127.0.0.1', port, path:'/pending'}, () => state('unexpected-response'));
        req.on('error', e => state(e.code));
        globalThis.__cavettoReceive = () => {
            const sock = net.connect({port,host:'127.0.0.1'}, () => sock.write('ping'));
            let received = '';
            sock.on('data', chunk => {
                received += chunk;
                if (received === 'pong') { sock.end(); state('pong'); }
            });
            sock.on('error', e => state('net-error:' + e.code));
            return JSON.stringify({accepted: true});
        };
        "#,
    );
    let manifest = serde_json::json!({
        "artifact_id": "http-revoke-pending",
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
        "node_compat": true,
    });
    let bundle = Bundle::from_trusted_manifest(&manifest.to_string(), source)?;
    rt.configure_node_apps_with_http(
        move |_| {
            let mut cfg = NodeConfig::sandboxed(BOOT);
            cfg.endpoint = Some(addr);
            let scope = cavetto_capability_gateway::network::HttpScope::new(
                "GET",
                &format!("http://{addr}/pending"),
            )
            .unwrap();
            Some((cfg, vec![scope]))
        },
        |_| {},
    );
    let target = rt.activate(bundle, &["network.http"])?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while request_rx.try_recv().is_err() {
        if Instant::now() >= deadline {
            return Err("server never observed pending GET".into());
        }
        rt.node_wait(target, Duration::from_millis(20))?;
    }
    rt.revoke_node_capability(target, "network.http")?;
    wait_http_state(&mut rt, target, "EACCES")?;
    rt.message(target, &serde_json::json!({"raw":true}))?;
    wait_http_state(&mut rt, target, "pong")?;
    rt.close(target)?;
    server.join().unwrap();
    Ok(())
}
