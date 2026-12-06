//! `cavetto-dev` CLI: unified developer & agent control surface over the Runtime protocol.

use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(name = "cavetto-dev", version = "0.1.0", about = "Cavetto DevTools CLI")]
struct Cli {
    #[arg(long, env = "CAVETTO_DEV_RUNTIME_ENDPOINT", default_value = "http://127.0.0.1:8787")]
    endpoint: String,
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
    Status,
    Acquire {
        #[arg(long, default_value = "controller")]
        role: String,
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

fn rpc(cli: &Cli, method: &str, params: Value) -> Result<Value, String> {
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
    let url = format!("{}/runtime/v1/rpc", cli.endpoint.trim_end_matches('/'));
    let resp = client
        .post(url)
        .header("Authorization", format!("Bearer {}", cli.token))
        .json(&body)
        .send()
        .map_err(|e| format!("failed reaching {}: {e}", cli.endpoint))?;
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
        Cmd::Status => rpc(cli, "session.status", json!({})),
        Cmd::Acquire { role } => rpc(cli, "session.lease.acquire", json!({ "role": role })),
        Cmd::Reload => rpc(cli, "session.hot_reload", json!({})),
        Cmd::Observe => rpc(&cli, "ui.observe", json!({})),
        Cmd::Query {
            id,
            role,
            text,
            allow_ambiguous,
        } => rpc(
            &cli,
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
                &cli,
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
                let q = rpc(&cli, "ui.query", json!({ "id": id, "allow_ambiguous": true }))?;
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
            let res = rpc(&cli, "ui.capture_frame", json!({}))?;
            if let Some(p) = out {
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
                let url = format!("{}/mcp", cli.endpoint.trim_end_matches('/'));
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
            Ok(json!({
                "zed_v1_30_2_staged": zed,
                "hermes_debug_staged": hermes_dbg,
                "display": xvfb,
                "endpoint": cli.endpoint
            }))
        }
    }
}
