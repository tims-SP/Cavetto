//! Trusted headless operator for real Node-package ingress acceptance.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
fn main() -> Result<(), String> {
    use cavetto_spidermonkey::{Bundle, NodeConfig, Runtime};
    use sha2::{Digest, Sha256};
    use std::{
        collections::BTreeMap,
        env, fs,
        io::{self, Write},
        path::PathBuf,
        thread,
        time::{Duration, Instant},
    };
    let mut args = env::args().skip(1);
    let bootstrap =
        fs::read_to_string(args.next().ok_or("bootstrap")?).map_err(|e| e.to_string())?;
    let source = fs::read_to_string(args.next().ok_or("app")?).map_err(|e| e.to_string())?;
    let data = PathBuf::from(args.next().ok_or("data")?);
    let revoke = PathBuf::from(args.next().ok_or("trusted revocation signal")?);
    let identity = match (env::var("BENCH_TLS_CERT"), env::var("BENCH_TLS_KEY")) {
        (Ok(cert), Ok(key)) => Some((
            fs::read_to_string(cert).map_err(|e| e.to_string())?,
            fs::read_to_string(key).map_err(|e| e.to_string())?,
        )),
        (Err(_), Err(_)) => None,
        _ => return Err("incomplete TLS identity".into()),
    };
    let mut fixture = BTreeMap::new();
    if env::var("BENCH_R6_CONTEXT").as_deref() == Ok("1") {
        fixture.insert("BENCH_R6_CONTEXT".into(), "1".into());
    }
    if identity.is_some() {
        fixture.insert("BENCH_TLS".into(), "1".into());
    }
    let manifest = serde_json::json!({"artifact_id":"r5-server","artifact_digest":format!("{:x}",Sha256::digest(source.as_bytes()))});
    let mut core = Runtime::new(data, Duration::from_secs(30))?;
    let target = core.activate_node_compat(
        Bundle::from_trusted_manifest(&manifest.to_string(), source)?,
        NodeConfig {
            bootstrap,
            endpoint: None,
            ca_pem: String::new(),
            env: fixture,
            app_files: false,
            dns_hosts: vec![],
            listen: Some("127.0.0.1:0".parse().unwrap()),
            entry: None,
            commands: BTreeMap::new(),
            dual_stack_loopback: false,
            unix_listen: None,
            unix_bindings: Vec::new(),
            udp: None,
            local_tls_aliases: Default::default(),
            allow_thread_priority: false,
            server_identity: identity,
        },
    )?;
    let observer = core.node_observer(target)?;
    let start = Instant::now();
    let mut ready = false;
    while start.elapsed() < Duration::from_secs(120) {
        core.node_wait(target, Duration::from_millis(20))?;
        if !ready {
            let s = core.scene(target)?.text_content(1);
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                if v["status"] == "ERROR" {
                    return Err(v.to_string());
                }
                if v["status"] == "LISTENING" {
                    println!("{v}");
                    io::stdout().flush().map_err(|e| e.to_string())?;
                    ready = true;
                }
            }
        }
        if revoke.exists() {
            let before = observer.snapshot();
            let t = Instant::now();
            core.revoke_node_capability(target, "network.tcp.listen")?;
            // Deliberately do not run the JS pump until sockets and native requests stop.
            loop {
                let s = observer.snapshot();
                if s["active_sockets"] == 0
                    && s["active_listeners"] == 0
                    && s["active_http_requests"] == 0
                    && s["permission_handles"] == 0
                    && s["queued_bytes"] == 0
                {
                    break;
                }
                if t.elapsed() > Duration::from_secs(5) {
                    return Err(format!("revocation timeout: {s}"));
                }
                thread::sleep(Duration::from_millis(1));
            }
            let native = observer.snapshot();
            let revoke_ms = t.elapsed().as_secs_f64() * 1000.;
            for _ in 0..10 {
                core.node_wait(target, Duration::from_millis(10))?;
            }
            let after = observer.snapshot();
            core.close(target)?;
            let post_close = observer.snapshot();
            println!(
                "{}",
                serde_json::json!({"status":"REVOKED","before":before,"native":native,"after":after,"post_close":post_close,"revoke_ms":revoke_ms})
            );
            if after["permission_handles"] != 0
                || after["queued_bytes"] != 0
                || after["event_overflow"] != false
                || post_close["external_capacity"] != 0
            {
                return Err("resources or overflow after revoke".into());
            }
            return Ok(());
        }
    }
    Err("server operator deadline exceeded".into())
}
#[cfg(not(all(feature = "node-compat", not(target_os = "wasi"))))]
fn main() {}
