#![cfg(all(feature = "node-compat", not(target_os = "wasi")))]
// Actual original npm client packages on a local HTTP fixture on each native
// target, through the same Core and native capability engine.
use cavetto_spidermonkey::{Bundle, NodeConfig, Runtime};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};
const BOOT: &str = include_str!("../../../tools/node-compat/dist/bootstrap.js");
const SOURCE: &str = include_str!("../../../tools/node-compat/dist/p0-smoke.js");
// Same two-field JSON as http-fixture.cjs, compressed by Node 24.24.0 zlib.
const GZIP: &[u8] = &[
    31, 139, 8, 0, 0, 0, 0, 0, 0, 3, 171, 86, 42, 75, 204, 41, 77, 85, 178,
    50, 49, 210, 81, 202, 206, 204, 75, 81, 178, 82, 42, 74, 77, 204, 209, 205, 203, 79,
    73, 213, 205, 40, 41, 41, 80, 170, 5, 0, 134, 98, 204, 83, 36, 0, 0, 0,
];
#[test]
fn native_http_fs_dns_zlib_npm() -> Result<(), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let endpoint = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopping = stop.clone();
    let server = thread::spawn(move || {
        let mut workers = Vec::new();
        while !stopping.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept(){
                Ok((mut socket,_))=>workers.push(thread::spawn(move||{
                    socket.set_nonblocking(false).unwrap();socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let mut input=Vec::new();let mut buf=[0;2048];
                    while input.len()<16384 {match socket.read(&mut buf){Ok(n) if n>0=>input.extend_from_slice(&buf[..n]),_=>return}if input.windows(4).any(|x|x==b"\r\n\r\n"){break}}
                    if !input.starts_with(b"GET /gzip "){return}
                    let chunks=[&GZIP[..5],&GZIP[5..]];
                    let _=socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Encoding: gzip\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n");
                    for chunk in chunks {let _=write!(socket,"{:x}\r\n",chunk.len());let _=socket.write_all(chunk);let _=socket.write_all(b"\r\n");}
                    let _=socket.write_all(b"0\r\n\r\n");
                })),
                Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(1)),
                Err(_)=>break
            }
        }
        for t in workers {
            let _ = t.join();
        }
    });
    let tmp = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(tmp.path().into(), Duration::from_secs(30))?;
    let manifest = serde_json::json!({"artifact_id":"node-p0-native","artifact_digest":format!("{:x}",Sha256::digest(SOURCE.as_bytes()))});
    let bundle = Bundle::from_trusted_manifest(&manifest.to_string(), SOURCE.into())?;
    let mut env = BTreeMap::new();
    env.insert("BENCH_PORT".into(), endpoint.port().to_string());
    env.insert("BENCH_TLS".into(), "0".into());
    env.insert("BENCH_CONNECTIONS".into(), "16".into());
    // Trusted, test-only symlink to a sibling directory; JS never gets its path.
    #[cfg(unix)]
    {
        let outside = tmp.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("secret"), b"outside").unwrap();
        let root = core.app_sandbox_dir(&bundle).join("storage").join("node-files");
        std::fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        env.insert("BENCH_TEST_SYMLINK".into(), "1".into());
    }
    let result = (|| -> Result<(), String> {
        let target = core.activate_node_compat(
            bundle,
            NodeConfig {
                bootstrap: BOOT.into(),
                endpoint: Some(endpoint),
                ca_pem: String::new(),
                env,
                app_files: true,
                dns_hosts: vec!["localhost".into()],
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
            },
        )?;
        let observer = core.node_observer(target)?;
        let mut revoked = false;
        let begin = Instant::now();
        loop {
            core.node_wait(target, Duration::from_millis(50))?;
            let text = core.scene(target)?.text_content(1);
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if v["status"] == "P0_READY_REVOKE" && !revoked {
                    core.revoke_node_capability(target, "storage.app.files")?;
                    core.revoke_node_capability(target, "network.dns.lookup")?;
                    revoked = true;
                    core.message(target, &serde_json::json!({"revoked":true}))?;
                }
                if v["status"] == "FAIL" {
                    return Err(text);
                }
                if v["status"] == "PASS" {
                    assert!(revoked);
                    println!("node_p0_result={v}");
                    break;
                }
            }
            if begin.elapsed() > Duration::from_secs(30) {
                return Err("P0 timeout".into());
            }
        }
        let start = Instant::now();
        loop {
            let m = observer.snapshot();
            if [
                "active_sockets",
                "active_tasks",
                "active_timers",
                "permission_handles",
                "queued_bytes",
            ]
            .iter()
            .all(|k| m[*k] == 0)
            {
                break;
            }
            if start.elapsed() > Duration::from_secs(5) {
                return Err(format!("undrained: {m}"));
            }
            core.node_wait(target, Duration::from_millis(10))?;
        }
        core.close(target)?;
        let m = observer.snapshot();
        assert_eq!(m["external_capacity"], 0);
        println!("node_p0_resources={m}");
        Ok(())
    })();
    drop(core);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = server.join();
    result
}
