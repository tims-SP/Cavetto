//! Headless actual Core acceptance. Rust operator supplies the scoped endpoint.
//! No UI thread is blocked; the coordinator waits for real event readiness.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
fn main() -> Result<(), String> {
    use cavetto_spidermonkey::{Bundle, Core, NodeConfig};
    use sha2::{Digest, Sha256};
    use std::{
        collections::BTreeMap,
        env, fs,
        path::PathBuf,
        time::{Duration, Instant},
    };
    let mut args = env::args().skip(1);
    let bootstrap = fs::read_to_string(args.next().ok_or("trusted bootstrap required")?)
        .map_err(|e| e.to_string())?;
    let source = fs::read_to_string(args.next().ok_or("driver bundle required")?)
        .map_err(|e| e.to_string())?;
    let data = PathBuf::from(args.next().ok_or("data root required")?);
    let fixture: BTreeMap<String, String> = [
        "BENCH_DRIVER",
        "BENCH_PORT",
        "BENCH_PASSWORD",
        "BENCH_CONNECTIONS",
        "BENCH_TLS",
        "BENCH_REVOKE",
        "BENCH_TEST_PLATFORM",
    ]
    .into_iter()
    .map(|k| (k.to_owned(), env::var(k).unwrap_or_default()))
    .filter(|(_, v)| !v.is_empty())
    .collect();
    let endpoint = if env::var("BENCH_DENY").as_deref() == Ok("1") {
        None
    } else {
        Some(
            format!(
                "127.0.0.1:{}",
                fixture.get("BENCH_PORT").ok_or("port required")?
            )
            .parse()
            .map_err(|_| "invalid port")?,
        )
    };
    let ca_pem = env::var("BENCH_HOST_CA").unwrap_or_default();
    let manifest = json!({"artifact_id":"node-async-probe","artifact_digest":format!("{:x}",Sha256::digest(source.as_bytes()))});
    let mut core = Core::new(data, Duration::from_secs(30))?;
    println!("engine={}", core.engine_version());
    let start = Instant::now();
    let target = core.activate_node_compat(
        Bundle::from_trusted_manifest(&manifest.to_string(), source)?,
        NodeConfig {
            bootstrap,
            endpoint,
            ca_pem,
            env: fixture,
            app_files: env::var("BENCH_APP_FILES").as_deref() == Ok("1"),
            dns_hosts: env::var("BENCH_DNS_HOSTS")
                .unwrap_or_default()
                .split(",")
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        },
    )?;
    let observer = core.node_observer(target)?;
    let mut revoked = false;
    let mut final_result = None;
    let mut pre_blocked = None;
    let mut official_quiet = 0;
    while start.elapsed() < Duration::from_secs(180) {
        let advanced = core.node_wait(target, Duration::from_millis(50))?;
        let s = core.scene(target)?.text_content(1);
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if v["status"] == "OFFICIAL_BODY_DONE" {
                let snap = observer.snapshot();
                if !advanced
                    && snap["active_tasks"] == 0
                    && snap["active_sockets"] == 0
                    && snap["active_timers"] == 0
                    && snap["queued_bytes"] == 0
                {
                    official_quiet += 1;
                } else {
                    official_quiet = 0;
                }
                if official_quiet >= 2 {
                    core.message(target, &json!({"finishOfficial":true}))?;
                }
            }
            if v["status"] == "P0_READY_REVOKE" && !revoked {
                core.revoke_node_capability(target, "storage.app.files")?;
                core.revoke_node_capability(target, "network.dns.lookup")?;
                revoked = true;
                core.message(target, &json!({"revoked":true}))?;
            }
            if v["status"] == "QUERIES_DONE" && pre_blocked.is_none() {
                pre_blocked = observer.snapshot()["bytes_written"].as_u64();
                core.message(target, &json!({"startBlocking":true}))?;
            }
            if v["status"] == "READY_TO_REVOKE" && !revoked {
                let snap = observer.snapshot();
                if let Some(before) = pre_blocked {
                    if snap["bytes_written"].as_u64().unwrap_or(0) <= before {
                        return Err("blocking requests not sent".into());
                    }
                }
                println!("before_revoke={snap}");
                core.revoke_node_network(target)?;
                revoked = true;
                // Check native cancellation without allowing another JS turn.
                let t = Instant::now();
                while observer.snapshot()["active_sockets"].as_u64().unwrap_or(1) > 0
                    && t.elapsed() < Duration::from_secs(5)
                {
                    std::thread::sleep(Duration::from_millis(1));
                }
                println!(
                    "revoke_ms={:.3} {}",
                    t.elapsed().as_secs_f64() * 1000.,
                    observer.snapshot()
                );
            }
            if v["status"] == "PASS" || v["status"] == "FAIL" {
                final_result = Some(v);
                break;
            }
        }
    }
    let result = final_result.ok_or("driver timeout")?;
    println!("result={result}");
    let drain_start = Instant::now();
    while (observer.snapshot()["active_sockets"] != 0
        || observer.snapshot()["permission_handles"] != 0
        || observer.snapshot()["active_files"] != 0
        || observer.snapshot()["active_timers"] != 0
        || observer.snapshot()["queued_bytes"] != 0)
        && drain_start.elapsed() < Duration::from_secs(5)
    {
        core.node_wait(target, Duration::from_millis(10))?;
    }
    let before_close = observer.snapshot();
    println!(
        "drain_ms={:.3} before_close={before_close}",
        drain_start.elapsed().as_secs_f64() * 1000.
    );

    core.close(target)?;
    let t = Instant::now();
    while (observer.snapshot()["active_sockets"].as_u64().unwrap_or(1) > 0
        || observer.snapshot()["active_timers"].as_u64().unwrap_or(1) > 0)
        && t.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(1));
    }
    let end = observer.snapshot();
    println!("after_close={end}");
    if before_close["active_sockets"] != 0
        || before_close["active_timers"] != 0
        || before_close["permission_handles"] != 0
        || before_close["active_files"] != 0
        || before_close["queued_bytes"] != 0
        || end["event_overflow"] != false
        || result["status"] != "PASS"
        || end["active_sockets"] != 0
        || end["active_timers"] != 0
        || end["permission_handles"] != 0
        || end["active_files"] != 0
        || end["queued_bytes"] != 0
        || end["external_capacity"] != 0
    {
        return Err("driver or resource acceptance failed".into());
    }
    Ok(())
}
#[cfg(not(all(feature = "node-compat", not(target_os = "wasi"))))]
fn main() {
    panic!("native node-compat feature required")
}
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
use serde_json::json;
