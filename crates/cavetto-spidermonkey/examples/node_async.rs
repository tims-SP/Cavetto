//! Headless actual Core acceptance. Rust operator supplies the scoped endpoint.
//! No UI thread is blocked; the coordinator waits for real event readiness.
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
fn main() -> Result<std::process::ExitCode, String> {
    use cavetto_spidermonkey::{Bundle, NodeConfig, NodeEntry, Runtime};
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
    #[cfg(target_os = "linux")]
    let mut replacement_env = None;
    #[cfg(target_os = "linux")]
    let mode = args.next();
    #[cfg(target_os = "linux")]
    let entry = if mode.as_deref() == Some("--node-compat-terminal") {
        use std::io::IsTerminal;
        use std::os::fd::AsFd;
        let stream = std::io::stderr();
        if !stream.is_terminal() {
            return Err("node-compat-terminal requires fd 2 to be a terminal".into());
        }
        let stderr = stream.as_fd().try_clone_to_owned().map_err(|e| e.to_string())?;
        Some(NodeEntry::TerminalOutput {
            stderr: std::sync::Arc::new(fs::File::from(stderr)),
        })
    } else if mode.as_deref() == Some("--node-compat-replaced") {
        let (argv, values): (Vec<String>, BTreeMap<String, String>) =
            serde_json::from_reader(std::io::stdin().lock()).map_err(|e| e.to_string())?;
        replacement_env = Some(values);
        Some(NodeEntry::Replaced { argv })
    } else if mode.as_deref() == Some("--node-compat-child") {
        use std::os::fd::AsFd;
        let argv = serde_json::from_str(&args.next().ok_or("child argv required")?)
            .map_err(|e| e.to_string())?;
        let fd = std::io::stdout()
            .as_fd()
            .try_clone_to_owned()
            .map_err(|e| e.to_string())?;
        let file = fs::File::from(fd);
        if !file.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("regular output required".into());
        }
        let stdout = std::sync::Arc::new(file);
        if let Some(id) = args.next() {
            let worker = id
                .parse::<u32>()
                .ok()
                .ok_or("invalid worker id")?;
            let channel = std::io::stdin()
                .as_fd()
                .try_clone_to_owned()
                .map_err(|e| e.to_string())?;
            if worker == 0 {
                Some(NodeEntry::ClusterPrimary { argv, stdout, channel, source: source.clone() })
            } else {
                Some(NodeEntry::ClusterChild { argv, stdout, worker, channel })
            }
        } else {
            use std::os::unix::fs::FileTypeExt;
            let fd = std::io::stderr().as_fd().try_clone_to_owned().map_err(|e| e.to_string())?;
            let stderr = fs::File::from(fd);
            if stderr.metadata().map_err(|e| e.to_string())?.file_type().is_fifo() {
                Some(NodeEntry::PipedChild { argv, stdout, stderr: std::sync::Arc::new(stderr) })
            } else {
                Some(NodeEntry::Child { argv, stdout })
            }
        }
    } else if let Ok(json) = env::var("BENCH_EXEC_ARGV") {
        let argv = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        Some(NodeEntry::IsolatedExec {
            argv,
            replace: replace_entry,
        })
    } else if env::var("BENCH_TRACE_SIGINT").as_deref() == Ok("1") {
        // Only this standalone process owns its signal disposition. All
        // runtime and engine threads must inherit the blocked mask.
        use nix::sys::signal::{SigSet, Signal};
        let mut mask = SigSet::empty();
        mask.add(Signal::SIGINT);
        mask.thread_block().map_err(|err| err.to_string())?;
        Some(NodeEntry::IsolatedSignals)
    } else if env::var("BENCH_CREDENTIALS").as_deref() == Ok("1") {
        Some(NodeEntry::IsolatedCredentials)
    } else if let Some(path) = env::var_os("BENCH_NODE_PROGRAMS") {
        let json = fs::read_to_string(path).map_err(|e| e.to_string())?;
        let (main, programs): (String, Vec<(Vec<String>, String)>) =
            serde_json::from_str(&json).map_err(|e| e.to_string())?;
        if main.is_empty() || programs.is_empty() {
            return Err("program main required".into());
        }
        let mut entries = BTreeMap::new();
        for (argv, code) in programs {
            if argv.is_empty() || argv.iter().any(|a| a.contains('\0')) {
                return Err("program argv required".into());
            }
            if code.is_empty() {
                return Err("program code required".into());
            }
            if entries.insert(argv, code).is_some() {
                return Err("duplicate program key".into());
            }
        }
        Some(NodeEntry::Programs { main, programs: entries })
    } else if let Ok(json) = env::var("BENCH_NODE_ENTRY_ARGV") {
        let argv = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        if env::var("BENCH_CLUSTER_PRIMARY").as_deref() == Ok("1") {
            Some(NodeEntry::ClusterSupervisor { argv, source: source.clone() })
        } else if env::var("BENCH_CLUSTER").as_deref() == Ok("1") {
            Some(NodeEntry::ClusterParent {
                worker_listen: env::var("BENCH_CLUSTER_LISTEN").as_deref() == Ok("1"),
                argv,
                source: source.clone(),
            })
        } else {
            Some(NodeEntry::Parent {
                argv,
                source: source.clone(),
            })
        }
    } else {
        None
    };
    #[cfg(not(target_os = "linux"))]
    let entry = None;
    #[cfg(target_os = "linux")]
    let cluster_child = matches!(&entry, Some(NodeEntry::ClusterChild { .. } | NodeEntry::ClusterPrimary { .. }));
    #[cfg(not(target_os = "linux"))]
    let cluster_child = false;
    #[cfg(target_os = "linux")]
    let child = cluster_child || matches!(&entry, Some(NodeEntry::Child { .. } | NodeEntry::PipedChild { .. }));
    #[cfg(not(target_os = "linux"))]
    let child = cluster_child || matches!(&entry, Some(NodeEntry::Child { .. }));
    macro_rules! report {
        ($($arg:tt)*) => { if !child { println!($($arg)*); } }
    }
    let mut fixture: BTreeMap<String, String> = [
        "BENCH_DRIVER",
        "BENCH_PORT",
        "BENCH_PASSWORD",
        "BENCH_CONNECTIONS",
        "BENCH_TLS",
        "BENCH_REVOKE",
        "BENCH_TEST_PLATFORM",
        "BENCH_TEST_IPV6",
    ]
    .into_iter()
    .map(|k| (k.to_owned(), env::var(k).unwrap_or_default()))
    .filter(|(_, v)| !v.is_empty())
    .collect();
    if env::var("BENCH_SOURCE_MAPS").as_deref() == Ok("1") {
        fixture.insert("NODE_OPTIONS".to_owned(), "--enable-source-maps".to_owned());
    }
    if let Ok(cache_dir) = env::var("BENCH_CACHE_DIR") {
        if !cache_dir.is_empty() {
            fixture.insert("NODE_COMPILE_CACHE".to_owned(), cache_dir);
        }
    }
    if env::var("BENCH_DISABLE_CACHE").as_deref() == Ok("1") {
        fixture.insert("NODE_DISABLE_COMPILE_CACHE".to_owned(), "1".to_owned());
    }
    if child {
        match fs::read("environment.json") {
            Ok(bytes) => {
                fixture = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                fs::remove_file("environment.json").map_err(|e| e.to_string())?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(values) = replacement_env {
        fixture = values;
    }
    let local = (env::var("BENCH_OFFICIAL_LISTEN").as_deref() == Ok("1"))
        .then_some(std::net::SocketAddr::from(([127, 0, 0, 1], 0)));
    #[cfg(target_os = "linux")]
    let local = if matches!(entry, Some(NodeEntry::Replaced { .. })) && local.is_some() {
        let port = env::var("BENCH_REPLACED_PORT")
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .unwrap_or(0);
        Some(std::net::SocketAddr::from(([127, 0, 0, 1], port)))
    } else {
        local
    };
    let endpoint = if child || env::var("BENCH_DENY").as_deref() == Ok("1") {
        // A reclaimed listener is not an outbound connection grant.
        local.filter(|addr| addr.port() == 0)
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
    let mut core = Runtime::new(data, Duration::from_secs(30))?;
    report!("engine={}", core.engine_version());
    let start = Instant::now();
    let target = core.activate_node_with_contexts(
        Bundle::from_trusted_manifest(&manifest.to_string(), source)?,
        NodeConfig {
            bootstrap,
            endpoint,
            ca_pem,
            env: fixture,
            app_files: child || env::var("BENCH_APP_FILES").as_deref() == Ok("1"),
            listen: local,
            entry,
            // The trusted benchmark operator may supply the same fixed
            // command table as a native application. Never inherit it.
            commands: if child {
                BTreeMap::new()
            } else if let Ok(table) = env::var("BENCH_FIXED_COMMANDS") {
                serde_json::from_str(&table).map_err(|e| e.to_string())?
            } else {
                BTreeMap::new()
            },
            dual_stack_loopback: env::var("BENCH_TEST_IPV6").as_deref() == Ok("1")
                && (local.is_some() || env::var("BENCH_UDP_LOCAL").as_deref() == Ok("1")),
            unix_listen: env::var("BENCH_UNIX_LISTEN").ok(),
            unix_bindings: env::var("BENCH_UNIX_BINDINGS")
                .ok()
                .map(|s| serde_json::from_str::<Vec<String>>(&s))
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default()
                .into_iter()
                .map(|name| name.replace("{pid}", &std::process::id().to_string()))
                .collect(),
            udp: (env::var("BENCH_UDP_LOCAL").as_deref() == Ok("1")).then(|| {
                let local = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
                (local, local)
            }),
            local_tls_aliases: env::var("BENCH_TLS_ALIASES")
                .ok()
                .map(|s| serde_json::from_str(&s))
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default(),
            allow_thread_priority: true,
            server_identity: match (env::var("BENCH_SERVER_CERT"), env::var("BENCH_SERVER_KEY")) {
                (Ok(cert), Ok(key)) => Some((cert, key)),
                _ => None,
            },
            dns_hosts: env::var("BENCH_DNS_HOSTS")
                .unwrap_or_default()
                .split(",")
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        },
        None,
        match (env::var("BENCH_SNI_CERT"), env::var("BENCH_SNI_KEY")) {
            (Ok(cert), Ok(key)) => vec![(cert, key)],
            _ => Vec::new(),
        },
    )?;
    if env::var("BENCH_CACHE_METRICS").as_deref() == Ok("1") {
        report!("cache_hits={}", core.stencil_cache_stats().hits);
    }
    let observer = core.node_observer(target)?;
    let mut revoked = false;
    let mut final_result = None;
    let mut pre_blocked = None;
    let mut official_quiet = 0;
    // Only the standalone test runner accepts requests for manual GC.
    // Run JS_GC through Core between turns, outside guest/native callbacks.
    let expose_gc = !child && env::var("BENCH_EXPOSE_GC").as_deref() == Ok("1");
    let mut gc_sequence = 0;
    let report_listening = env::var("BENCH_REPORT_LISTEN").as_deref() == Ok("1");
    let mut listening_reported = false;
    let mut official =
        serde_json::from_str::<serde_json::Value>(&core.scene(target)?.text_content(1))
            .is_ok_and(|v| v["status"] == "OFFICIAL_BODY_DONE");
    let idle = |snap: &serde_json::Value| {
        snap["active_tasks"] == 0
            && snap["referenced_network"] == 0
            && snap["active_http_requests"] == 0
            && snap["referenced_timers"] == 0
            && snap["queued_bytes"] == 0
    };
    while start.elapsed() < Duration::from_secs(180) {
        // A queued unreferenced Immediate does not keep a standalone script
        // alive. Decide before polling, while all handles still have their
        // reference state. Resident UI apps and cluster IPC have separate owners.
        let standalone = !cluster_child && (official || child);
        let advanced = if standalone && idle(&observer.snapshot()) {
            // Completed I/O may be queued after its last reference was released.
            core.node_wait_idle(target, Duration::from_millis(50))?
        } else {
            core.node_wait(target, Duration::from_millis(50))?
        };
        let exit_code = core.node_exit_code(target)?;
        if exit_code.is_some() && observer.aborted() {
            #[cfg(target_os = "linux")]
            if child {
                // mozalloc redirects abort() to SIGSEGV; only the isolated entry child may signal itself.
                rustix::process::kill_process(
                    rustix::process::getpid(),
                    rustix::process::Signal::ABORT,
                )
                .map_err(|e| e.to_string())?;
            }
            return Err("application aborted with signal SIGABRT".into());
        }
        if cluster_child {
            // A failed official assertion must not sit on a referenced IPC
            // channel until the parent times out.
            let message=core.scene(target)?.text_content(1);
            if let Ok(value)=serde_json::from_str::<serde_json::Value>(&message) {
                if value["status"]=="FAIL" {
                    core.close(target)?;
                    return Err(format!("cluster worker assertion: {value}"));
                }
            }
            if let Some(code) = exit_code {
                core.close(target)?;
                return Ok(std::process::ExitCode::from(code as u8));
            }
            if !official && !advanced && idle(&observer.snapshot()) {
                core.close(target)?;
                return Ok(std::process::ExitCode::SUCCESS);
            }
        }
        if child && !cluster_child && !official {
            if let Some(code) = exit_code {
                core.close(target)?;
                return Ok(std::process::ExitCode::from(code as u8));
            }
            if !advanced && idle(&observer.snapshot()) {
                core.close(target)?;
                return Ok(std::process::ExitCode::SUCCESS);
            }
        }
        if let Some(code) = exit_code.filter(|code| *code != 0) {
            let message = core.scene(target)?.text_content(1);
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&message) {
                if value["status"] == "FAIL" {
                    report!("result={value}");
                }
            }
            return Err(format!("application exited with code {code}"));
        }
        let s = core.scene(target)?.text_content(1);
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if v["status"] == "OFFICIAL_BODY_DONE" {
                official = true;
                if expose_gc {
                    let request = v["gcSequence"].as_u64().unwrap_or(0);
                    if request > gc_sequence {
                        gc_sequence = request;
                        core.collect_node_garbage(target)?;
                        official_quiet = 0;
                        continue;
                    }
                }
                let snap = observer.snapshot();
                if !advanced && idle(&snap) {
                    official_quiet += 1;
                } else {
                    official_quiet = 0;
                }
                if official_quiet >= 2 {
                    // A standalone entry may schedule more work in beforeExit.
                    // The message checkpoint also drains nextTicks and Promise
                    // jobs. Only referenced handles extend the script lifetime.
                    official_quiet = 0;
                    for message in [json!({"beforeExit":true}), json!({"finishOfficial":true})] {
                        let result = core.message(target, &message);
                        if core.node_exit_code(target)?.is_some() {
                            break;
                        }
                        if result?["scheduled"] == true || !idle(&observer.snapshot()) {
                            break;
                        }
                    }
                }
            }
            if report_listening && !listening_reported && v["status"] == "LISTENING" {
                listening_reported = true;
                report!("listening={}", v["port"].as_u64().ok_or("port required")?);
            }
            #[cfg(target_os = "linux")]
            if v["status"] == "PROCESS_REVOKE" && !revoked && !child {
                let snapshot = observer.snapshot();
                if snapshot["permission_handles"] != 1 || snapshot["active_tasks"] != 1 {
                    return Err("expected one active application child".into());
                }
                report!("before_revoke={snapshot}");
                core.revoke_node_capability(target, "process.exec.fixed")?;
                revoked = true;
                report!("process_revoked=true");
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
                report!("before_revoke={snap}");
                core.revoke_node_network(target)?;
                revoked = true;
                // Check native cancellation without allowing another JS turn.
                let t = Instant::now();
                while observer.snapshot()["active_sockets"].as_u64().unwrap_or(1) > 0
                    && t.elapsed() < Duration::from_secs(5)
                {
                    std::thread::sleep(Duration::from_millis(1));
                }
                report!(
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
        if exit_code.is_some() {
            return Err("application exited without a completed driver result".into());
        }
    }
    let result = final_result.ok_or("driver timeout")?;
    report!("result={result}");
    let active = |m: &serde_json::Value| {
        [
            "active_sockets",
            "active_listeners",
            "active_http_requests",
            "active_timers",
            "active_tasks",
            "active_files",
            "permission_handles",
            "queued_bytes",
        ]
        .iter()
        .any(|k| m[*k] != 0)
    };
    let drain_start = Instant::now();
    let mut quiet = 0;
    // PASS is only a workload report. Pump queued native completions and
    // require two quiet turns; do not conflate an early PASS with cleanup.
    while drain_start.elapsed() < Duration::from_secs(5) {
        let advanced = core.node_wait(target, Duration::from_millis(10))?;
        if core.node_exit_code(target)?.is_some() {
            std::thread::sleep(Duration::from_millis(1));
        }
        if !advanced && !active(&observer.snapshot()) {
            quiet += 1;
            if quiet >= 2 {
                break;
            }
        } else {
            quiet = 0;
        }
    }
    let before_close = observer.snapshot();
    report!(
        "drain_ms={:.3} before_close={before_close}",
        drain_start.elapsed().as_secs_f64() * 1000.
    );
    core.close(target)?;
    let t = Instant::now();
    while active(&observer.snapshot()) && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
    }
    let end = observer.snapshot();
    report!("after_close={end}");
    if quiet < 2
        || active(&before_close)
        || active(&end)
        || end["event_overflow"] != false
        || result["status"] != "PASS"
        || end["external_capacity"] != 0
    {
        return Err("driver or resource acceptance failed".into());
    }
    Ok(std::process::ExitCode::SUCCESS)
}
#[cfg(not(all(feature = "node-compat", not(target_os = "wasi"))))]
fn main() {
    panic!("native node-compat feature required")
}
#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
use serde_json::json;

// Only the operator chooses the executable, bootstrap, entry and storage root.
// Carry the replacement's argument list and environment in an anonymous file,
// never in the native environment or the process command line.
#[cfg(all(feature = "node-compat", target_os = "linux"))]
fn replace_entry(
    argv: &[String],
    env: std::collections::BTreeMap<String, String>,
    listener: Option<std::net::SocketAddr>,
) -> std::io::Error {
    use std::io::Seek;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    let mut input = match tempfile::tempfile() {
        Ok(file) => file,
        Err(error) => return error,
    };
    if let Err(error) = serde_json::to_writer(&mut input, &(argv, env)) {
        return std::io::Error::other(error);
    }
    if let Err(error) = input.rewind() {
        return error;
    }
    let mut cmd = Command::new("/proc/self/exe");
    cmd.args(std::env::args_os().skip(1).take(3))
        .arg("--node-compat-replaced")
        .env_clear()
        .env("BENCH_DENY", "1")
        .stdin(input);
    for grant in ["BENCH_APP_FILES", "BENCH_OFFICIAL_LISTEN"] {
        if std::env::var(grant).as_deref() == Ok("1") {
            cmd.env(grant, "1");
        }
    }
    if let Some(addr) = listener {
        cmd.env("BENCH_REPLACED_PORT", addr.port().to_string());
    }
    cmd.exec()
}
