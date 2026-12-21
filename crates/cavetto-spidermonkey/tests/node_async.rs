#![cfg(all(feature = "node-compat", not(target_os = "wasi")))]
use cavetto_spidermonkey::{Bundle, NodeConfig, Runtime, Target};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{SocketAddr, TcpListener},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
const BOOT: &str = include_str!("../../../tools/node-compat/dist/bootstrap.js");
fn bundle(id: &str, addr: SocketAddr) -> Bundle {
    let source = format!(
        "const PORT={};\n{}",
        addr.port(),
        r#"
 const net=__cavettoNodeModules.net;
 cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
 const state=v=>cavettoEmit(JSON.stringify([['text',2,v]]));
 if(typeof __cavettoNodeControl!=='undefined'||typeof __cavettoNodeWrite!=='undefined'||typeof __cavettoNodeRead!=='undefined')throw Error('raw bridge leaked');
 const socket=net.createConnection({host:'127.0.0.1',port:PORT});
 socket.on('connect',()=>socket.write(Buffer.from('first')));
 socket.on('data',v=>state(v.toString()));
 socket.on('error',e=>state('error:'+e.code));
 globalThis.__cavettoReceive=msg=>{socket.write(Buffer.from(msg.value));return JSON.stringify({accepted:true})};
 "#
    );
    Bundle::from_trusted_manifest(&serde_json::json!({"artifact_id":id,"artifact_digest":format!("{:x}",Sha256::digest(source.as_bytes()))}).to_string(),source).unwrap()
}
fn config(endpoint: Option<SocketAddr>) -> NodeConfig {
    NodeConfig {
        bootstrap: BOOT.into(),
        endpoint,
        ca_pem: String::new(),
        env: BTreeMap::new(),
        app_files: false,
        dns_hosts: vec![],
        listen: None,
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
fn expect(core: &mut Runtime, t: Target, want: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let got = core.scene(t)?.text_content(1);
        if got == want {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!("expected {want}, got {got}"));
        }
        core.node_wait(t, Duration::from_millis(100))?;
    }
}
#[test]
fn scoped_event_driven_transport_isolation() -> Result<(), String> {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    l.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let server = thread::spawn(move || {
        let mut workers = vec![];
        while !stopped.load(Ordering::Relaxed) {
            match l.accept() {
                Ok((mut s, _)) => workers.push(thread::spawn(move || {
                    // Windows can inherit the listener nonblocking mode.
                    s.set_nonblocking(false).expect("blocking echo client");
                    let mut b = [0; 4096];
                    while let Ok(n) = s.read(&mut b) {
                        if n == 0 || s.write_all(&b[..n]).is_err() {
                            break;
                        }
                    }
                })),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(1))
                }
                Err(_) => break,
            }
        }
        for t in workers {
            t.join().unwrap();
        }
    });
    let temp = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(temp.path().into(), Duration::from_secs(10))?;
    let result = (|| -> Result<(), String> {
        let a = core.activate_node_compat(bundle("a", addr), config(Some(addr)))?;
        let b = core.activate_node_compat(bundle("b", addr), config(Some(addr)))?;
        let denied = core.activate_node_compat(bundle("denied", addr), config(None))?;
        expect(&mut core, a, "first")?;
        expect(&mut core, b, "first")?;
        expect(&mut core, denied, "error:EACCES")?;
        let oa = core.node_observer(a)?;
        let ob = core.node_observer(b)?;
        let od = core.node_observer(denied)?;
        assert_eq!(oa.snapshot()["permission_handles"], 1);
        assert_eq!(od.snapshot()["bytes_written"], 0);
        // Cancellation must take effect even though A's JS queue is not pumped.
        let revoke = Instant::now();
        core.revoke_node_network(a)?;
        while oa.snapshot()["active_sockets"] != 0 && revoke.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(1));
        }
        let revoke_ms = revoke.elapsed().as_secs_f64() * 1000.;
        assert_eq!(oa.snapshot()["active_sockets"], 0);
        assert_eq!(oa.snapshot()["permission_handles"], 0);
        core.message(b, &serde_json::json!({"value":"second"}))?;
        expect(&mut core, b, "second")?;
        expect(&mut core, a, "error:EACCES")?;
        let a2 = core.reload_node_compat(a, bundle("a", addr), config(None))?;
        assert!(core.node_observer(a).is_err());
        expect(&mut core, a2, "error:EACCES")?;
        assert_eq!(oa.snapshot()["external_capacity"], 0);
        core.close(a2)?;
        core.close(b)?;
        core.close(denied)?;
        let t = Instant::now();
        while ob.snapshot()["active_sockets"] != 0 && t.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(ob.snapshot()["active_sockets"], 0);
        assert_eq!(ob.snapshot()["external_capacity"], 0);
        println!(
            "node_async_isolation engine={} native_revoke_ms={:.3} metrics={}",
            core.engine_version(),
            revoke_ms,
            ob.snapshot()
        );
        Ok(())
    })();
    drop(core);
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
    result
}

#[test]
fn async_scopes_survive_collection_and_do_not_cross_reload(
) -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"
        const { AsyncLocalStorage } = __cavettoNodeModules.async_hooks;
        const storage = new AsyncLocalStorage();
        const report = value => cavettoEmit(JSON.stringify([['text', 2, value]]));
        cavettoEmit(JSON.stringify([
            ['create', 1, 'fragment', '', ''], ['create', 2, 'text', '', 'starting'],
            ['insert', 1, 2, null]
        ]));
        if (storage.getStore() !== undefined) throw Error('inherited scope');
        const check = id => {
            if (storage.getStore()?.id !== id) throw Error('wrong async scope ' + id);
            return id;
        };
        let finish;
        const pending = new Promise(resolve => { finish = resolve; });
        const early = [], late = [];
        for (let id = 0; id < 96; id++) {
            storage.run({ id }, () => {
                early.push(Promise.resolve().then(() => check(id)));
                late.push(pending.then(async () => {
                    check(id);
                    await Promise.resolve();
                    return check(id);
                }));
            });
        }
        const completed = phase => ids => {
            check(undefined);
            if (ids.length !== 96 || ids.some((value, index) => value !== index)) {
                throw Error('lost jobs ' + phase);
            }
            report(phase);
        };
        Promise.all(early).then(completed('ready'));
        Promise.all(late).then(completed('drained'));
        globalThis.__cavettoReceive = () => {
            check(undefined);
            // The resolver runs outside each registration scope.
            storage.run({ id: 'resolver' }, () => finish());
            check(undefined);
            return JSON.stringify({ accepted: true });
        };
    "#;
    let bundle = || {
        let manifest = serde_json::json!({
            "artifact_id": "scopes",
            "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
        });
        Bundle::from_trusted_manifest(&manifest.to_string(), source.into())
    };
    let temp = tempfile::tempdir()?;
    let mut core = Runtime::new(temp.path().into(), Duration::from_secs(10))?;
    let retired = core.activate_node_compat(bundle()?, config(None))?;
    expect(&mut core, retired, "ready")?;
    core.collect_node_garbage(retired)?;

    // Retire a queue with pending reactions, then collect the second queue's
    // scopes before resolving the same promises from another host turn.
    let active = core.reload_node_compat(retired, bundle()?, config(None))?;
    assert!(core.message(retired, &serde_json::json!({})).is_err());
    expect(&mut core, active, "ready")?;
    core.collect_node_garbage(active)?;
    core.message(active, &serde_json::json!({}))?;
    expect(&mut core, active, "drained")?;
    core.close(active)?;
    Ok(())
}
