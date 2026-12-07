//! `cavetto-dev` CLI: unified developer & agent control surface over the Runtime protocol.

use base64::Engine as _;
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReadyTarget {
    schema: String,
    rpc_endpoint: String,
    #[serde(default)]
    preview_url: Option<String>,
    runtime_process_instance_id: String,
    session_id: String,
    target_environment_id: String,
    app_id: String,
    generation_id: String,
    framework: String,
    build_profile: String,
    tls: bool,
    pid: u32,
    written_at_utc: String,
}

#[derive(Parser)]
#[command(name = "cavetto-dev", version = "0.1.0", about = "Cavetto DevTools CLI")]
struct Cli {
    #[arg(long, env = "CAVETTO_DEV_RUNTIME_ENDPOINT")]
    endpoint: Option<String>,
    #[arg(long)]
    ready_file: Option<PathBuf>,
    #[arg(long)]
    target: Option<String>,
    #[arg(long, env = "CAVETTO_DEV_RUNTIME_TOKEN", default_value = "local-dev-token")]
    token: String,
    #[arg(long, default_value = "cli-dev")]
    principal: String,
    #[arg(long)]
    lease_epoch: Option<u64>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    Targets,
    Status,
    Acquire {
        #[arg(long, default_value = "controller")]
        role: String,
    },
    App {
        #[arg(default_value = "status")]
        sub: String, // status | reload
    },
    Reload,
    Observe,
    Query {
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        allow_ambiguous: bool,
    },
    Act {
        target_id: String,
        #[arg(long, default_value = "click")]
        action: String,
        #[arg(long)]
        value: Option<String>,
    },
    Wait {
        #[arg(long)]
        id: String,
        #[arg(long)]
        text: Option<String>,
        #[arg(long, default_value_t = 5000)]
        timeout_ms: u64,
    },
    Capture {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Inspect {
        sub: String, // catalog | read | expand | history
        target: Option<String>,
    },
    Debug {
        sub: String, // targets | pause | stack | step-over | step-into | step-out | continue | breakpoint
        arg1: Option<String>,
        arg2: Option<String>,
    },
    Trace {
        #[arg(long)]
        op: Option<String>,
        #[arg(long)]
        event: Option<String>,
    },
    Cap {
        sub: String, // list | grant | revoke | invoke
        id: Option<String>,
        action: Option<String>,
        #[arg(long)]
        host: Option<String>,
    },
    Scenario {
        file: PathBuf,
    },
    McpStdio,
    Doctor,
}

fn ready_registry_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("cavetto").join("targets");
        }
    }
    std::env::temp_dir().join("cavetto-targets")
}

fn is_pid_alive(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        pid > 0
    }
}

fn load_ready_file(path: &Path) -> Option<ReadyTarget> {
    let raw = fs::read_to_string(path).ok()?;
    let desc: ReadyTarget = serde_json::from_str(&raw).ok()?;
    if is_pid_alive(desc.pid) {
        Some(desc)
    } else {
        None
    }
}

fn discover_live_targets() -> Vec<ReadyTarget> {
    let dir = ready_registry_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Some(desc) = load_ready_file(&p) {
            out.push(desc);
        }
    }
    out.sort_by(|a, b| b.written_at_utc.cmp(&a.written_at_utc));
    out
}

fn resolve_endpoint(cli: &Cli) -> Result<String, String> {
    if let Some(ref ep) = cli.endpoint {
        return Ok(ep.clone());
    }
    if let Some(ref rf) = cli.ready_file {
        let t = load_ready_file(rf)
            .ok_or_else(|| format!("ready file '{}' missing, invalid, or process exited", rf.display()))?;
        return Ok(t.rpc_endpoint);
    }
    let local_ready = PathBuf::from(".cavetto/runtime-ready.json");
    if cli.target.is_none() && local_ready.is_file() {
        if let Some(t) = load_ready_file(&local_ready) {
            return Ok(t.rpc_endpoint);
        }
    }
    let live = discover_live_targets();
    if let Some(ref sel) = cli.target {
        let matches: Vec<&ReadyTarget> = live
            .iter()
            .filter(|t| {
                t.pid.to_string() == *sel
                    || t.session_id == *sel
                    || t.session_id.starts_with(sel)
                    || t.target_environment_id == *sel
                    || t.app_id.contains(sel)
            })
            .collect();
        return match matches.len() {
            0 => Err(format!("no live target matching '--target {sel}'")),
            1 => Ok(matches[0].rpc_endpoint.clone()),
            _ => Err(format!(
                "ambiguous '--target {sel}' matched {} live targets; pass exact session_id, pid, or --endpoint",
                matches.len()
            )),
        };
    }
    match live.len() {
        0 => Ok("http://127.0.0.1:8787".to_string()),
        1 => Ok(live[0].rpc_endpoint.clone()),
        n => {
            let desc: Vec<String> = live
                .iter()
                .map(|t| format!("pid={} session={} app={} endpoint={}", t.pid, t.session_id, t.app_id, t.rpc_endpoint))
                .collect();
            Err(format!(
                "multiple live Preview Targets found ({n}); pass --target <pid|session> or --endpoint:\n  {}",
                desc.join("\n  ")
            ))
        }
    }
}

fn rpc(cli: &Cli, method: &str, params: Value) -> Result<Value, String> {
    let endpoint = resolve_endpoint(cli)?;
    let client = reqwest::blocking::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let body = json!({
        "request_id": format!("cli-{}", uuid::Uuid::new_v4()),
        "principal_id": cli.principal,
        "lease_epoch": cli.lease_epoch,
        "method": method,
        "params": params
    });
    let url = format!("{}/runtime/v1/rpc", endpoint.trim_end_matches('/'));
    let resp = client
        .post(url)
        .header("Authorization", format!("Bearer {}", cli.token))
        .json(&body)
        .send()
        .map_err(|e| format!("failed reaching {endpoint}: {e}"))?;
    resp.json::<Value>().map_err(|e| e.to_string())
}

fn main() {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(val) => {
            if !matches!(cli.cmd, Cmd::McpStdio) {
                println!("{}", serde_json::to_string_pretty(&val).unwrap());
            }
            if val.get("ok").and_then(Value::as_bool) == Some(false) {
                std::process::exit(2);
            }
        }
        Err(err) => {
            eprintln!("cavetto-dev error: {err}");
            std::process::exit(1);
        }
    }
}

fn run(cli: &Cli) -> Result<Value, String> {
    match &cli.cmd {
        Cmd::Targets => {
            let live = discover_live_targets();
            Ok(json!({ "ok": true, "targets": live }))
        }
        Cmd::Status => rpc(cli, "session.status", json!({})),
        Cmd::Acquire { role } => rpc(cli, "session.lease.acquire", json!({ "role": role })),
        Cmd::App { sub } => match sub.as_str() {
            "status" => rpc(cli, "app.status", json!({})),
            "reload" => rpc(cli, "app.reload", json!({})),
            other => Err(format!("unknown app subcommand '{other}' (expected status | reload)")),
        },
        Cmd::Reload => rpc(cli, "app.reload", json!({})),
        Cmd::Observe => rpc(cli, "ui.observe", json!({})),
        Cmd::Query {
            id,
            role,
            text,
            allow_ambiguous,
        } => rpc(
            cli,
            "ui.query",
            json!({
                "id": id,
                "role": role,
                "text": text,
                "allow_ambiguous": allow_ambiguous
            }),
        ),
        Cmd::Act {
            target_id,
            action,
            value,
        } => {
            let val = value
                .as_deref()
                .map(|v| serde_json::from_str::<Value>(v).unwrap_or_else(|_| json!(v)));
            rpc(
                cli,
                "ui.act",
                json!({
                    "targetId": target_id,
                    "action": action,
                    "value": val
                }),
            )
        }
        Cmd::Wait {
            id,
            text,
            timeout_ms,
        } => {
            let start = Instant::now();
            loop {
                let q = rpc(cli, "ui.query", json!({ "id": id, "allow_ambiguous": true }))?;
                let matched = q["data"]["matches"]
                    .as_array()
                    .and_then(|arr| arr.first())
                    .cloned();
                if let Some(el) = matched {
                    let ok = match text {
                        Some(want) => {
                            let name_hit = el["name"].as_str().is_some_and(|n| n.contains(want));
                            let val_hit = el["value"].as_str().is_some_and(|v| v.contains(want));
                            name_hit || val_hit
                        }
                        None => true,
                    };
                    if ok {
                        break Ok(json!({ "ok": true, "matched": el }));
                    }
                }
                if start.elapsed() >= Duration::from_millis(*timeout_ms) {
                    break Err(format!("wait timed out after {timeout_ms}ms for id='{id}'"));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Cmd::Capture { out } => {
            let mut res = rpc(cli, "ui.capture_frame", json!({}))?;
            if let Some(p) = out {
                if let Some(rel_key) = res["data"]["artifact"]["relative_key"].as_str() {
                    let read_res = rpc(cli, "evidence.artifact.read", json!({ "relativeKey": rel_key }))?;
                    if let Some(b64) = read_res["data"]["bytesBase64"].as_str() {
                        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
                            if let Some(parent) = p.parent() {
                                if !parent.as_os_str().is_empty() {
                                    let _ = fs::create_dir_all(parent);
                                }
                            }
                            fs::write(p, &bytes).map_err(|e| format!("write PNG '{}': {e}", p.display()))?;
                            if let Some(obj) = res["data"].as_object_mut() {
                                obj.insert("savedPath".into(), json!(p.to_string_lossy()));
                            }
                        }
                    }
                }
                let txt = serde_json::to_string_pretty(&res).unwrap();
                let _ = fs::write(p.with_extension("json"), txt);
            }
            Ok(res)
        }
        Cmd::Inspect { sub, target } => match sub.as_str() {
            "catalog" => rpc(&cli, "inspect.catalog", json!({})),
            "read" => rpc(&cli, "inspect.read", json!({ "moduleId": target })),
            "expand" => rpc(&cli, "inspect.expand", json!({ "handleId": target })),
            "history" => rpc(&cli, "inspect.history", json!({ "moduleId": target })),
            other => Err(format!("unknown inspect subcommand '{other}'")),
        },
        Cmd::Debug { sub, arg1, arg2 } => match sub.as_str() {
            "targets" => rpc(&cli, "debug.targets.list", json!({})),
            "pause" => rpc(&cli, "debug.pause", json!({})),
            "stack" => rpc(&cli, "debug.stack", json!({ "pauseId": arg1 })),
            "step-over" => rpc(&cli, "debug.step_over", json!({ "pauseId": arg1, "commandSeq": 2 })),
            "step-into" => rpc(&cli, "debug.step_into", json!({ "pauseId": arg1, "commandSeq": 2 })),
            "step-out" => rpc(&cli, "debug.step_out", json!({ "pauseId": arg1, "commandSeq": 2 })),
            "continue" => rpc(&cli, "debug.continue", json!({ "pauseId": arg1, "commandSeq": 3 })),
            "breakpoint" => rpc(
                &cli,
                "debug.breakpoints.set",
                json!({
                    "file": arg1,
                    "line": arg2.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(1)
                }),
            ),
            other => Err(format!("unknown debug subcommand '{other}'")),
        },
        Cmd::Trace { op, event } => rpc(&cli, "trace.query", json!({ "operationId": op, "eventName": event })),
        Cmd::Cap {
            sub,
            id,
            action,
            host,
        } => match sub.as_str() {
            "list" => rpc(&cli, "capability.list", json!({})),
            "grant" => {
                let scope = match host {
                    Some(h) => json!({"kind": "host_locked", "hosts": [h]}),
                    None => json!({"kind": "persistent"}),
                };
                rpc(&cli, "capability.grant", json!({ "capabilityId": id, "scope": scope }))
            }
            "revoke" => rpc(&cli, "capability.revoke", json!({ "capabilityId": id })),
            "invoke" => rpc(
                &cli,
                "capability.invoke",
                json!({ "capabilityId": id, "action": action.as_deref().unwrap_or("invoke"), "args": {} }),
            ),
            other => Err(format!("unknown cap subcommand '{other}'")),
        },
        Cmd::Scenario { file } => {
            let raw = fs::read_to_string(file).map_err(|e| e.to_string())?;
            let sc: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            rpc(&cli, "scenario.run", sc)
        }
        Cmd::McpStdio => {
            let endpoint = resolve_endpoint(cli)?;
            let stdin = io::stdin();
            let mut stdout = io::stdout();
            for line in stdin.lock().lines() {
                let l = line.map_err(|e| e.to_string()).unwrap();
                if l.trim().is_empty() {
                    continue;
                }
                let req: Value = serde_json::from_str(&l).unwrap_or(json!({}));
                let client = reqwest::blocking::Client::builder()
                    .danger_accept_invalid_certs(true)
                    .build()
                    .unwrap();
                let url = format!("{}/mcp", endpoint.trim_end_matches('/'));
                match client
                    .post(url)
                    .header("Authorization", format!("Bearer {}", cli.token))
                    .json(&req)
                    .send()
                    .and_then(|r| r.text())
                {
                    Ok(txt) => {
                        let _ = writeln!(stdout, "{txt}");
                        let _ = stdout.flush();
                    }
                    Err(e) => {
                        let _ = writeln!(stdout, "{}", json!({"jsonrpc":"2.0","id":null,"error":{"code":-32000,"message":e.to_string()}}));
                        let _ = stdout.flush();
                    }
                }
            }
            Ok(json!({ "ok": true }))
        }
        Cmd::Doctor => {
            let zed = PathBuf::from(".zed-source/Cargo.toml").exists();
            let hermes_dbg = PathBuf::from("linux/Frameworks-vanilla/hermes-input-receipt.json").exists();
            let xvfb = std::env::var("DISPLAY").ok();
            let live = discover_live_targets();
            let resolved = resolve_endpoint(cli).ok();
            Ok(json!({
                "zed_v1_30_2_staged": zed,
                "hermes_debug_staged": hermes_dbg,
                "display": xvfb,
                "resolved_endpoint": resolved,
                "live_targets": live.len()
            }))
        }
    }
}
