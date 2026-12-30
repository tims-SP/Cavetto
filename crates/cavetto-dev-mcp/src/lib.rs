//! Spec: docs/specs/dev-runtime-control-plane.md (CON-SCOPE-DEBUGGER, CTR-REMOTE-DEBUG, CTR-DEV-RUNTIME-DESIGN)
//! P7 (local stdio MCP) & RD3 (remote Streamable HTTP over HTTPS) adapter
//! over the single Rust CavettoRuntime. No separate debugger or control engine.

use cavetto_control::{ControlTarget, LeaseRole, RuntimeRequest, MCP_PATH, RPC_PATH};
use rustls::ServerConfig;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use uuid::Uuid;

pub use cavetto_control::ControlPrincipal as TokenPrincipal;

#[derive(Debug, Clone)]
pub struct RemoteEndpointConfig {
    pub allowed_origins: Vec<String>,
    pub bearer_tokens: std::collections::BTreeMap<String, TokenPrincipal>,
    pub default_remote_role: LeaseRole,
    pub max_body_bytes: usize,
}

impl RemoteEndpointConfig {
    pub fn loopback_dev(local_token: String, remote_observer_token: String) -> Self {
        let mut tokens = std::collections::BTreeMap::new();
        tokens.insert(
            local_token,
            TokenPrincipal {
                principal_id: "local-dev".to_string(),
                max_role: LeaseRole::Owner,
            },
        );
        tokens.insert(
            remote_observer_token,
            TokenPrincipal {
                principal_id: "remote-agent".to_string(),
                max_role: LeaseRole::Observer,
            },
        );
        Self {
            allowed_origins: vec![
                "https://127.0.0.1".to_string(),
                "https://localhost".to_string(),
                "http://127.0.0.1".to_string(),
                "http://localhost".to_string(),
            ],
            bearer_tokens: tokens,
            default_remote_role: LeaseRole::Observer,
            max_body_bytes: 16 * 1024 * 1024,
        }
    }
}

mod schema;

pub fn mcp_tools_manifest() -> Value {
    let tools = [
        ("session.status", "Inspect current Session, App Generation, target capabilities, and Evidence Store health"),
        ("session.lease.acquire", "Acquire or inspect Observer/Controller/Owner session lease"),
        ("app.status", "Inspect active app, generation, Preview URL, telemetry.project_watch (save sequence, outcome and active_code_revision) and telemetry.project_frame (current Linux SDK or Web Preview paint, generation and code_revision)"),
        ("app.reload", "Reload active application bundle and advance App Generation cleanly"),
        ("ui.observe", "Capture current coherent ObservationSnapshot + bounded GCP 0.1 tree and optional diff"),
        ("ui.diff", "Compute structural/layout delta between two ObservationSnapshots"),
        ("ui.query", "Query UI elements by id, role, name, or text with bounded rootId/maxDepth/detail/offset/limit"),
        ("host.input", "Dispatch host input (click/double_click/type/scroll/pointer/key_down) at targetId or coordinates with stage-aware receipt"),
        ("framework.invoke", "Explicitly invoke target framework event handler by targetId (bypasses host input; marks HostDispatchComplete not_required)"),
        ("ui.wait", "Event-driven Runtime wait barrier (id/state/text/ready/minSceneRevision/afterFrameSeq/operationId)"),
        ("ui.capture_frame", "Capture a window frame as a PNG artifact if supported"),
        ("capture.render", "Capture a PNG artifact from the offscreen Scene or live Web canvas, with captureSource and pixel dimensions"),
        ("golden.compare", "Compare rendered frame or PNG against golden manifest entry and persist actual/diff PNG artifacts on mismatch"),
        ("golden.diff", "Compute RGBA pixel diff PNG artifact between expected and actual PNG inputs"),
        ("golden.update", "Update golden PNG baseline entry (Controller lease required)"),
        ("evidence.artifact.read", "Read base64-encoded bytes of a recorded Evidence Artifact by relativeKey"),
        ("inspect.catalog", "List registered application and framework inspection modules"),
        ("inspect.read", "Read bounded DebugValue summary of a registered module"),
        ("inspect.expand", "Expand current-generation handleId; optional zero-based offset (default 0) and limit (default 50, Runtime clamps to 1..100), preserving redaction"),
        ("inspect.history", "Read bounded change tracking history"),
        ("debug.targets.list", "List reachable debug targets and engine capabilities"),
        ("debug.pause", "Request asynchronous pause at safe VM boundary"),
        ("debug.stack", "Inspect call stack, lexical scopes, and bounded locals for active pause_id"),
        ("debug.step_over", "Step over in paused JS frame"),
        ("debug.step_into", "Step into in paused JS frame"),
        ("debug.step_out", "Step out of current paused JS frame"),
        ("debug.continue", "Resume execution of paused JS VM"),
        ("debug.detach", "Clear native breakpoints and resume any paused target without closing the application"),
        ("debug.breakpoints.set", "Set breakpoint bound to active generation"),
        ("dev.eval", "Execute open target-app JS in development session with configurable budgets and intervention provenance (Controller required)"),
        ("dev.hook.install", "Install dynamic target JS or lifecycle hook with condition/onMatch capture (Controller required)"),
        ("dev.hook.remove", "Remove dynamic dev hook and restore original target function wrapper (Controller required)"),
        ("dev.hook.list", "List active dynamic dev hooks and invocation counts"),
        ("dev.fake.install", "Install dynamic stateful Fake or scripted response override on dependency port (Controller required)"),
        ("dev.fake.remove", "Remove stateful Fake override and revoke intervention receipt (Controller required)"),
        ("debug.sourcemap.load", "Load a Source Map v3 string via mapJson and sync Solid component ownership (Controller required)"),
        ("source.lookup", "Map a mounted node to projectSource and its owners, or resolve a project file and optional line to mounted nodes"),
        ("trace.query", "Query correlated events and spans. Use eventName host.input.dispatched and operationId from the receipt to verify host dispatch"),
        ("test_control.fixture.load", "Load scoped D4 Fixture with critical persistence provenance"),
        ("test_control.override.install", "Install D4 DependencyOverride / FaultProfile"),
        ("test_control.route.navigate", "Navigate route provider explicitly (user_navigation/deep_link/test_entry)"),
        ("test_control.clock.set_mode", "Switch MotionClock mode (live_debug | deterministic_test | performance_profiling)"),
        ("test_control.clock.reset", "Reset MotionClock epoch and frame counter"),
        ("test_control.clock.advance", "Deterministically advance Virtual Clock by deltaMs"),
        ("test_control.clock.step_frame", "Deterministically step Virtual Clock by 1 frame (default 16.667ms)"),
        ("ui.trajectory", "Replay deterministic pointer/scroll drag-fling-regrab trajectory"),
        ("motion.list", "List active and recent motion tracks"),
        ("motion.inspect", "Inspect resolved motion track/channel/session state"),
        ("motion.snapshot", "Capture MotionSnapshot and PresentationSnapshot"),
        ("motion.graph", "Inspect declarative MotionGraph identities, groups, and state machines"),
        ("motion.trace", "Read bounded MotionTraceEvent ring buffer"),
        ("motion.watch", "Observe selected motion changes after a generation-bound cursor with trace loss accounting"),
        ("motion.evaluate", "Evaluate MotionSpec assertions (9 assertion families)"),
        ("motion.report", "Evaluate MotionSpec and persist Evidence artifact"),
        ("motion.compare", "Compare baseline vs current MotionSnapshot"),
        ("motion.replay", "Replay deterministic motion/gesture trajectory"),
        ("scenario.run", "Execute declarative Scenario IR with multi-assertion outcomes and evidence verification"),
        ("capability.list", "List host support and permission states alongside the active SDK project declarations (not grants)"),
        ("capability.grant", "Grant a runtime permission. Application and SDK project grants stay unchanged."),
        ("capability.revoke", "Revoke a runtime permission and terminate its bound handles. Application grants stay unchanged."),
        ("capability.invoke", "Invoke registered host capability (subject to default-deny permissions)"),
        ("capability.network.request", "Execute HTTP/HTTPS request through Cavetto Network Gateway"),
        ("lifecycle.phase.set", "Transition unified AppLifecyclePhase (active/inactive/background/suspended/terminating)"),
        ("session.capabilities", "Inspect TargetCapabilityInventory (L0–L4 live debug/intervention capabilities)"),
        ("state.register_provider", "Register typed editable Debug Provider schema & initial values"),
        ("state.list", "List registered Debug Providers and schema fields"),
        ("state.read", "Read redacted Debug Provider field values and revision"),
        ("state.edit", "Apply CAS-guarded live Debug Provider field edit with intervention provenance"),
        ("state.dispatch", "Dispatch typed Store Action (e.g. Redux) with readback & intervention provenance"),
        ("fixture.list", "List active session/test-run fixtures"),
        ("fixture.apply", "Apply scoped live Fixture with intervention provenance"),
        ("fixture.remove", "Remove active Fixture cleanly"),
        ("mock.list", "List active dependency overrides (Stub/Fake/Mock) and call history"),
        ("mock.install", "Install scoped DependencyOverride (Stub/Fake/Mock/Fault) with provenance"),
        ("mock.remove", "Remove active DependencyOverride cleanly"),
        ("intervention.list", "List recorded runtime interventions"),
        ("intervention.inspect", "Inspect single intervention record and target readback"),
        ("intervention.revoke", "Revoke active intervention without CAS rollback"),
        ("intervention.rollback", "CAS-guarded rollback of reversible state intervention"),
        ("test.start", "Begin Debug-First TestRun with durable suite identity"),
        ("test.attempt", "Start explicit retry/initial TestAttempt preserving previous attempt evidence"),
        ("test.step_begin", "Mark explicit TestStep start in Evidence Store"),
        ("test.step_end", "Finish TestStep capturing receipts and diagnostics on failure"),
        ("test.finish", "Finalize TestRun status and retain failure evidence"),
        ("test.pause", "Pause running TestRun at step boundary"),
        ("test.resume", "Resume paused TestRun"),
        ("test.abort", "Abort running TestRun retaining all captured steps"),
        ("test.list", "List recorded TestRuns"),
        ("test.inspect", "Inspect full TestRun attempts, steps, and captured diagnostics"),
        ("debug.snapshot", "Capture full paused VM snapshot (frames, scopes, breakpoints) from active debug target"),
        ("debug.set_variable", "Write a variable in a paused frame locked to active pause_id, generation_id, code_revision, and frameIndex"),
        ("debug.eval_frame", "Evaluate expression locked to active pause_id, generation_id, code_revision, and frameIndex"),
        ("app.update.status", "Inspect AppUpdateManager revision, generation, and HMR readiness"),
        ("app.update.validate", "Validate build ArtifactManifest digest and compatibility"),
        ("app.update.reload", "Execute reliable Full Reload advancing App Generation with receipt"),
        ("app.update.module", "Apply __cavettoHmr eval_source module patch or safely escalate to Full Reload"),
        ("app.update.receipts", "List persisted AppUpdateReceipts"),
        ("app.update.eval_bench", "Measure eval_source micro-latency on current host"),
        ("runtime.budgets.get", "Read configurable development execution, concurrency, memory, step, and output budgets"),
        ("runtime.budgets.set", "Update development execution, concurrency, memory, step, and output budgets (Controller required)"),
        ("operation.batch", "Execute inspectable ordered step batch on shared Runtime without silent retry"),
        ("job.submit", "Submit background long job (batch or delay_probe) surviving transport timeout and reconnect"),
        ("job.status", "Inspect background job progress, receipts, and terminal result"),
        ("job.list", "List active and recent background jobs"),
        ("job.cancel", "Request cooperative cancellation of background job keeping partial receipts"),
        ("job.wait", "Wait bounded timeoutMs for job terminal result (returns timedOut without canceling job)"),
        ("cursor.subscribe", "Subscribe incremental Evidence event cursor across reconnects"),
        ("cursor.read", "Read incremental event slice after cursor sequence watermark"),
        ("cursor.unsubscribe", "Unsubscribe and drop Evidence event cursor"),
        ("record.start", "Start Determinism Boundary segment recording"),
        ("record.stop", "Stop active recording, flush segments & SHA-256 digests"),
        ("record.list", "List recorded Determinism Boundary sessions"),
        ("record.inspect", "Inspect recording manifest, segments, and entries"),
        ("record.ingest", "Ingest deterministic boundary entry from app/worker"),
        ("replay.open", "Open isolated Fresh-VM Time-Travel Replay session"),
        ("replay.seek", "Seek or rewind Fresh-VM Replay cursor to target sequence"),
        ("replay.step", "Step Fresh-VM Replay forward by one boundary entry"),
        ("replay.inspect", "Inspect current Fresh-VM Replay state summary and cursor"),
        ("replay.diff", "Inspect deterministic state/scene divergence detected during Replay"),
        ("replay.fork", "Fork immutable What-If Replay branch with override overrides"),
        ("replay.close", "Close active Fresh-VM Replay session"),
        ("coverage.record", "Record evidence-backed coverage entry into CoverageLedger"),
        ("coverage.report", "Generate project/feature coverage report"),
        ("coverage.gaps", "List prioritized uncovered/partially verified coverage gaps"),
        ("coverage.explain", "Explain verification provenance and evidence_refs for target feature/behavior"),
        ("ui.inspect_node", "Inspect a mounted node, its bounds, state and source.matches[].projectSource (nearest project path and line)"),
        ("ui.hit_test_inspect", "Read-only point hit-test inspection returning candidate list without dispatching clicks"),
        ("capture.annotated", "Capture non-destructive debug overlay PNG artifact with layout bounds and crosshair"),
        ("diagnostics.query", "Unified correlated diagnostics projection over Evidence Store, Scene, Interventions, and Flight Recorder"),
        ("perf.record.start", "Start perf step timing sample recording with configurable instrumentation level"),
        ("perf.snapshot", "Capture current scene/resource/step-percentile PerfSnapshot (T4 kept strictly null)"),
        ("perf.record.stop", "Stop perf recording and persist summary PerfSnapshot"),
        ("perf.diff", "Diff baseline vs current PerfSnapshot deltas"),
        ("flight.configure", "Configure bounded Flight Recorder ring buffer capacity/clear"),
        ("flight.status", "Inspect Flight Recorder ring usage and drop count"),
        ("flight.dump", "Persist Flight Recorder ring buffer as JSON Evidence artifact"),
        ("stress.run", "Execute concurrent multi-worker load/stress/compound-fault workload through shared Runtime (Controller required)"),
        ("gesture.trajectory", "Dispatch timestamped pointer/swipe/drag/long_press/scroll gesture sequence through real Host input (Controller required)"),
        ("fuzz.explore", "Run seeded deterministic random action explorer over active UI targets capturing failing trace (Controller required)"),
        ("replay.shrink", "Minimize failing step sequence via delta-debugging into smallest reproducible regression (Controller required)"),
        ("platform.matrix", "Report 6-platform L0-L4 capability matrix and honest unsupported flags"),
        ("storage.usage", "Inspect Three-Space storage usage breakdown (System, App Sandbox, Cavetto Home)"),
        ("storage.cleanup", "Clean regenerable System/App caches or retained uninstalled app sandboxes without touching Cavetto Home (Controller required)"),
        ("storage.export", "Export user-owned Cavetto Home files to destination with SHA-256 verification (Controller required)"),
        ("storage.uninstall", "Uninstall an app with explicit retain or delete-app-data tier (preserving Cavetto Home; Controller required)"),
        ("storage.sync", "Inspect host-directory sync status (explicitly UNSUPPORTED_CAPABILITY across all 6 platforms)"),
    ];
    let defs: Vec<Value> = tools
        .into_iter()
        .map(|(name, desc)| {
            let mut input = inspection_schema(name);
            input["properties"]["leaseEpoch"] = json!({
                "type":"integer","minimum":0,
                "description":"Active lease epoch sent in the Runtime request envelope."
            });
            json!({
                "name": name,
                "description": desc,
                "inputSchema": input
            })
        })
        .collect();
    json!({ "tools": defs })
}

fn inspection_schema(name: &str) -> Value {
    if let Some(schema) = schema::inputs(name) {
        return schema;
    }
    let mut schema = json!({"type":"object","properties":{},"additionalProperties":true});
    match name {
        "motion.compare" => {
            schema["required"] = json!(["baseline"]);
            schema["properties"] = json!({
                "baseline":{"type":"object","description":"Raw snapshot, host snapshot result, or successful motion.snapshot RPC response"},
                "trackId":{"type":"string","minLength":1,"description":"Compare only this track on both sides; omit for all tracks"},
                "leaseEpoch":{"type":"integer","description":"Active controller lease epoch"},
            });
        }
        "inspect.expand" => {
            schema["required"] = json!(["handleId"]);
            schema["properties"] = json!({
                "handleId":{"type":"string","description":"Current-generation handle from inspect.read or a nested DebugValue"},
                "offset":{"type":"integer","minimum":0,"default":0,"description":"Zero-based first property or array item"},
                "limit":{"type":"integer","minimum":0,"default":50,"description":"Runtime clamps the requested page size to 1..100"}
            });
        }
        "capability.grant" | "capability.revoke" => {
            schema["additionalProperties"] = json!(false);
            schema["required"] = json!(["capabilityId"]);
            schema["properties"] = json!({
                "capabilityId":{"type":"string","minLength":1,"description":"Runtime capability ID from capability.list"},
                "leaseEpoch":{"type":"integer","description":"Active controller lease epoch"},
            });
            if name == "capability.grant" {
                schema["properties"]["scope"] = json!({
                    "type":"object", "description":"Defaults to session. Only the host can confirm a file selection.",
                    "oneOf":[
                        {"properties":{"kind":{"enum":["allow_once","session","persistent"]}},
                         "required":["kind"],"additionalProperties":false},
                        {"properties":{"kind":{"const":"host_locked"},"hosts":{"type":"array","items":{"type":"string"}}},
                         "required":["kind","hosts"],"additionalProperties":false}
                    ]
                });
            } else {
                schema["properties"]["osRevoke"] = json!({"type":"boolean"});
            }
        }
        "ui.inspect_node" | "source.lookup" => {
            schema["properties"] = json!({
                "publicId":{"type":"string","description":"Application control ID, without #"},
                "id":{"type":"string","description":"Alias of publicId"},
                "nodeId":{"type":"integer","minimum":0,"description":"Numeric node in the current scene"},
            });
            let mut selectors = vec!["publicId", "id", "nodeId"];
            if name == "source.lookup" {
                schema["properties"]["sourceFile"] = json!({
                    "type":"string","description":"Project source path for reverse lookup, e.g. src/main.tsx"
                });
                schema["properties"]["file"] = json!({"type":"string","description":"Alias of sourceFile"});
                schema["properties"]["line"] = json!({"type":"integer","minimum":1,"description":"Optional 1-based source line"});
                selectors.extend(["sourceFile", "file"]);
            }
            schema["anyOf"] = Value::Array(selectors.iter().map(|key| json!({"required":[key]})).collect());
        }
        "ui.hit_test_inspect" => {
            schema["properties"] = json!({
                "x":{"type":"number","description":"Window logical X"},
                "y":{"type":"number","description":"Window logical Y"},
                "expectedTargetId":{"type":"string","description":"Optional expected public control ID"},
                "expectedId":{"type":"string","description":"Alias of expectedTargetId"},
            });
            schema["required"] = json!(["x","y"]);
        }
        "session.status" | "session.capabilities" | "app.status" | "ui.capture_frame"
        | "inspect.catalog" | "debug.targets.list" | "debug.pause" | "debug.detach"
        | "debug.snapshot" | "dev.hook.list" | "motion.graph" | "capability.list"
        | "state.list" | "fixture.list" | "app.update.status" | "app.update.eval_bench"
        | "runtime.budgets.get" | "job.list" | "record.stop" | "perf.snapshot"
        | "perf.record.stop" | "flight.status" | "flight.dump" | "platform.matrix" => {
            schema["additionalProperties"] = json!(false);
            schema["description"] = json!("No operation arguments. The optional lease epoch belongs to the request envelope.");
        }
        _ => unreachable!("missing input contract for a statically listed MCP tool: {name}"),
    }
    schema
}

fn is_initialized_notification(request: &Value) -> bool {
    request.get("id").is_none() && request["method"] == "notifications/initialized"
}

pub fn handle_mcp_jsonrpc(
    runtime: &dyn ControlTarget,
    principal: &TokenPrincipal,
    req_json: &Value,
) -> Value {
    let id = req_json.get("id").cloned().unwrap_or(Value::Null);
    let method = req_json.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req_json.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-11-25",
                "serverInfo": { "name": "cavetto-dev-mcp", "version": "0.1.0" },
                "capabilities": { "tools": { "listChanged": false } },
                "authenticatedPrincipal": principal
            }
        }),
        "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": mcp_tools_manifest()
        }),
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let mut args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let lease_epoch = args.get("leaseEpoch").and_then(Value::as_u64);
            // Forward the envelope field exactly once. Leave malformed values
            // visible to the existing strict argument checks.
            if let (Some(_), Some(fields)) = (lease_epoch, args.as_object_mut()) {
                fields.remove("leaseEpoch");
            }
            let rt_req = RuntimeRequest {
                request_id: format!("mcp-{}", Uuid::new_v4()),
                principal_id: principal.principal_id.clone(),
                lease_epoch,
                method: tool_name.to_string(),
                params: args,
            };
            let op_res = runtime.handle_authenticated(principal, rt_req).unwrap_or_else(|denied| denied);
            let is_err = !op_res.get("ok").and_then(Value::as_bool).unwrap_or(false);
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "isError": is_err,
                    "structuredContent": op_res,
                    "content": [{
                        "type": "text",
                        "text": op_res.to_string()
                    }]
                }
            })
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("method not found: {other}") }
        }),
    }
}

/// Runs synchronous P7 local MCP `stdio` transport loop.
pub fn run_stdio_mcp(
    runtime: Arc<dyn ControlTarget>,
    stdin: impl BufRead,
    mut stdout: impl Write,
) -> Result<(), String> {
    let local_principal = TokenPrincipal {
        principal_id: "local-dev".to_string(),
        max_role: LeaseRole::Owner,
    };
    for line in stdin.lines() {
        let line = line.map_err(|e| format!("stdio read: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":e.to_string()}});
                writeln!(stdout, "{}", serde_json::to_string(&err_resp).unwrap())
                    .map_err(|w| w.to_string())?;
                stdout.flush().map_err(|w| w.to_string())?;
                continue;
            }
        };
        if is_initialized_notification(&req) {
            continue;
        }
        let resp = handle_mcp_jsonrpc(runtime.as_ref(), &local_principal, &req);
        writeln!(stdout, "{}", serde_json::to_string(&resp).unwrap())
            .map_err(|w| w.to_string())?;
        stdout.flush().map_err(|w| w.to_string())?;
    }
    Ok(())
}

/// Generates an ephemeral loopback self-signed certificate & ServerConfig for RD3 TLS verification.
pub fn build_loopback_tls_config() -> Result<(Vec<u8>, Arc<ServerConfig>), String> {
    let cert = rcgen::generate_simple_self_signed(vec![
        "127.0.0.1".to_string(),
        "localhost".to_string(),
    ])
    .map_err(|e| format!("rcgen loopback cert: {e}"))?;
    let pem = cert.cert.pem().into_bytes();
    let cert_der = CertificateDer::from(cert.cert.der().to_vec());
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der()));
    #[expect(deprecated, reason = "dev MCP server installs the process-default rustls ring provider; install_default is deprecated but remains the supported process-wide hook")]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cfg = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)
        .map_err(|e| format!("rustls ServerConfig: {e}"))?;
    Ok((pem, Arc::new(cfg)))
}

pub struct RunningServer {
    pub addr: SocketAddr,
    pub cert_pem: Vec<u8>,
}

/// Starts loopback plain-HTTP internal Runtime server (local CLI/SDK only) OR HTTPS RD3 MCP server.
pub async fn spawn_http_server(
    runtime: Arc<dyn ControlTarget>,
    config: Arc<RemoteEndpointConfig>,
    bind_addr: &str,
    tls: Option<(Vec<u8>, Arc<ServerConfig>)>,
) -> Result<RunningServer, String> {
    let listener = TcpListener::bind(bind_addr)
        .await
        .map_err(|e| format!("bind {bind_addr}: {e}"))?;
    let local_addr = listener.local_addr().map_err(|e| e.to_string())?;
    let (cert_pem, acceptor) = match tls {
        Some((pem, sc)) => (pem, Some(TlsAcceptor::from(sc))),
        None => (Vec::new(), None),
    };

    tokio::spawn(async move {
        while let Ok((stream, _peer)) = listener.accept().await {
            let rt = Arc::clone(&runtime);
            let cfg = Arc::clone(&config);
            let acc = acceptor.clone();
            tokio::spawn(async move {
                if let Some(tls_acc) = acc {
                    if let Ok(tls_stream) = tls_acc.accept(stream).await {
                        let _ = serve_one_http(tls_stream, rt, &cfg).await;
                    }
                } else {
                    let _ = serve_one_http(stream, rt, &cfg).await;
                }
            });
        }
    });

    Ok(RunningServer {
        addr: local_addr,
        cert_pem,
    })
}

async fn serve_one_http<S>(
    mut stream: S,
    runtime: Arc<dyn ControlTarget>,
    config: &RemoteEndpointConfig,
) -> Result<(), String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut buf = vec![0u8; 65536];
    let mut total = 0usize;
    let header_end;
    loop {
        if total == buf.len() {
            buf.resize(buf.len() * 2, 0);
        }
        let n = stream.read(&mut buf[total..]).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        total += n;
        if let Some(pos) = buf[..total].windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if total > 16384 {
            write_http(&mut stream, 431, json!({"error": "headers too large"})).await;
            return Ok(());
        }
    }

    let (method, path, content_len, auth_header, origin_header) = {
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut req = httparse::Request::new(&mut headers);
        let _ = req.parse(&buf[..header_end]).map_err(|e| e.to_string())?;
        let method = req.method.unwrap_or("").to_string();
        let path = req.path.unwrap_or("/").to_string();

        let mut content_len = 0usize;
        let mut auth_header: Option<String> = None;
        let mut origin_header: Option<String> = None;
        for h in req.headers.iter() {
            if h.name.eq_ignore_ascii_case("content-length") {
                content_len = std::str::from_utf8(h.value).unwrap_or("0").trim().parse().unwrap_or(0);
            } else if h.name.eq_ignore_ascii_case("authorization") {
                auth_header = Some(String::from_utf8_lossy(h.value).trim().to_string());
            } else if h.name.eq_ignore_ascii_case("origin") {
                origin_header = Some(String::from_utf8_lossy(h.value).trim().to_string());
            }
        }
        (method, path, content_len, auth_header, origin_header)
    };

    if content_len > config.max_body_bytes {
        write_http(&mut stream, 413, json!({"error": "request body too large"})).await;
        return Ok(());
    }

    while total < header_end + content_len {
        if total == buf.len() {
            buf.resize(header_end + content_len, 0);
        }
        let n = stream.read(&mut buf[total..]).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        total += n;
    }

    // Validate Origin if supplied
    if let Some(ref orig) = origin_header {
        // Permit an ephemeral port, never another host with the same prefix.
        if !config.allowed_origins.iter().any(|allowed| {
            orig == allowed || orig.strip_prefix(allowed)
                .and_then(|suffix| suffix.strip_prefix(':'))
                .is_some_and(|port| port.bytes().all(|c| c.is_ascii_digit())
                    && port.parse::<u16>().is_ok())
        }) {
            write_http(&mut stream, 403, json!({"error": "origin not allowed", "origin": orig})).await;
            return Ok(());
        }
    }

    // Authenticate Bearer token
    let token = auth_header
        .as_deref()
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let Some(principal) = config.bearer_tokens.get(token) else {
        write_http(&mut stream, 401, json!({"error": "unauthorized bearer token"})).await;
        return Ok(());
    };

    let body_slice = &buf[header_end..(header_end + content_len).min(total)];
    let parsed_body: Value = match serde_json::from_slice(body_slice) {
        Ok(v) => v,
        Err(e) => {
            write_http(&mut stream, 400, json!({"error": format!("invalid json: {e}")})).await;
            return Ok(());
        }
    };

    if method == "POST" && path == MCP_PATH {
        if is_initialized_notification(&parsed_body) {
            write_http(&mut stream, 202, Value::Null).await;
            return Ok(());
        }
        // Synchronous Host calls (including ui.wait) can depend on browser
        // telemetry delivered by this very same Tokio reactor.
        let principal = principal.clone();
        let resp = tokio::task::spawn_blocking(move || {
            handle_mcp_jsonrpc(runtime.as_ref(), &principal, &parsed_body)
        }).await.map_err(|e| e.to_string())?;
        write_http(&mut stream, 200, resp).await;
    } else if method == "POST" && path == RPC_PATH {
        let rt_req: RuntimeRequest = match serde_json::from_value(parsed_body) {
            Ok(r) => r,
            Err(e) => {
                write_http(&mut stream, 400, json!({"error": format!("bad RuntimeRequest: {e}")})).await;
                return Ok(());
            }
        };
        let principal = principal.clone();
        let outcome = tokio::task::spawn_blocking(move || runtime.handle_authenticated(&principal, rt_req))
            .await.map_err(|e| e.to_string())?;
        match outcome {
            Ok(result) => write_http(&mut stream, 200, result).await,
            Err(denied) => write_http(&mut stream, 403, denied).await,
        }
    } else {
        write_http(&mut stream, 404, json!({"error": "not found"})).await;
    }
    Ok(())
}

async fn write_http<S>(stream: &mut S, status: u16, body: Value)
where
    S: AsyncWrite + Unpin,
{
    let text = if status == 202 { String::new() } else { body.to_string() };
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        text.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(text.as_bytes()).await;
    let _ = stream.flush().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listed_ui_query_fields_match_the_shared_runtime() {
        let (_dir, runtime) = make_rt();
        let reader = TokenPrincipal {
            principal_id: "schema-test".into(),
            max_role: LeaseRole::Observer,
        };
        let call = |method: &str, params: Value| handle_mcp_jsonrpc(
            runtime.as_ref(), &reader,
            &json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}),
        )["result"].clone();
        let list = call("tools/list", json!({}));
        let query = list["tools"].as_array().unwrap().iter()
            .find(|tool| tool["name"] == "ui.query").unwrap();
        let fields = &query["inputSchema"]["properties"];
        for name in ["id", "role", "name", "text", "test_id", "testId", "rootId", "root_id", "detail"] {
            assert_eq!(fields[name]["type"], json!(["string", "null"]), "{name}");
        }
        for name in ["maxDepth", "max_depth", "offset", "limit"] {
            assert_eq!(fields[name]["type"], json!(["integer", "null"]), "{name}");
            assert_eq!(fields[name]["minimum"], 0);
        }
        assert_eq!(fields["allowAmbiguous"]["type"], "boolean");
        assert_eq!(fields["allow_ambiguous"]["type"], "boolean");
        let query = |arguments: Value| call("tools/call", json!({"name":"ui.query","arguments":arguments}));
        for args in [
            json!({"id":"b1","maxDepth":1,"allowAmbiguous":false,"offset":0,"limit":1}),
            json!({"rootId":"b1","id":"b1","max_depth":0,"allow_ambiguous":false,"detail":"summary"}),
            json!({"test_id":"b1"}), json!({"testId":"b1"}),
        ] {
            let reply = query(args);
            assert_eq!(reply["isError"], false, "{reply}");
            let data = &reply["structuredContent"]["data"];
            assert_eq!(data["totalMatches"], 1, "{reply}");
            assert_eq!(data["matches"][0]["id"], "b1", "{reply}");
        }
        for args in [
            json!({"id":"b1","maxDepth":0}),
            json!({"test_id":"missing"}), json!({"testId":"missing","role":"button"}),
        ] {
            let reply = query(args);
            assert_eq!(reply["isError"], false, "{reply}");
            assert_eq!(reply["structuredContent"]["data"]["totalMatches"], 0, "{reply}");
        }
        for invalid in [
            json!({"limit":-1}), json!({"maxDepth":"deep"}),
            json!({"testId":"b1","test_id":"b1"}),
            json!({"allowAmbiguous":true,"allow_ambiguous":false}),
        ] {
            let reply = query(invalid);
            assert_eq!(reply["isError"], true, "{reply}");
            assert_eq!(reply["structuredContent"]["error"]["code"], "INVALID_ARGUMENT", "{reply}");
        }
    }

    #[test]
    fn observe_tools_manifest_describes_optional_snapshot_mode() {
        let manifest = mcp_tools_manifest();
        let observe = manifest["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "ui.observe")
            .unwrap();
        let schema = &observe["inputSchema"];
        let mode = &schema["properties"]["snapshotMode"];
        assert_eq!(mode["type"], json!(["string", "null"]));
        assert_eq!(mode["examples"], json!(["logical"]));
        assert!(mode.get("enum").is_none());
        assert!(schema.get("required").is_none());
        assert_eq!(schema["additionalProperties"], true);
    }

    #[test]
    fn motion_compare_schema_exposes_baseline_selection_and_lease() {
        let schema = inspection_schema("motion.compare");
        assert_eq!(schema["required"], json!(["baseline"]));
        assert_eq!(schema["properties"]["trackId"]["minLength"], 1);
        assert_eq!(schema["properties"]["leaseEpoch"]["type"], "integer");
        assert!(schema["properties"].get("current").is_none());
    }

    #[test]
    fn inspect_expand_schema_describes_compatible_pagination() {
        let schema = inspection_schema("inspect.expand");
        assert_eq!(schema["required"], json!(["handleId"]));
        assert_eq!(schema["properties"]["offset"]["minimum"], json!(0));
        assert_eq!(schema["properties"]["offset"]["default"], json!(0));
        assert_eq!(schema["properties"]["limit"]["default"], json!(50));
        assert_eq!(schema["additionalProperties"], json!(true));
    }

    use cavetto_runtime::{DebugTargetDescriptor, CavettoRuntime, HostDriver, SessionState};
    use cavetto_capability_gateway::{DynamicPermissionEngine, LinuxHostBackend, NetworkGateway};
    use cavetto_evidence_store::SqliteEvidenceStore;
    use cavetto_scene_mutation::{contract::BoundsRect, Scene};
    use std::collections::BTreeMap;
    use std::io::Cursor;
    use tempfile::TempDir;

    #[derive(Default)]
    struct DummyHost {
        incoming: Option<tokio::sync::mpsc::UnboundedSender<std::sync::mpsc::Sender<()>>>,
        frame: std::sync::atomic::AtomicU64,
    }
    impl HostDriver for DummyHost {
        fn snapshot_scene(&self) -> Scene {
            let mut s = Scene::default();
            s.apply_batch(
                json!([["create", 1, "fragment", "", ""], ["create", 2, "element", "button", ""], ["attr", 2, "id", "b1"], ["insert", 1, 2, null]])
                    .as_array()
                    .unwrap(),
            )
            .unwrap();
            s
        }
        fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> { BTreeMap::new() }
        fn focused_node(&self) -> Option<u64> { None }
        fn frame_id(&self) -> Option<String> {
            Some(format!("frame-{}", self.frame.load(std::sync::atomic::Ordering::SeqCst)))
        }
        fn wait_for_host_change(
            &self,
            _previous: &cavetto_runtime::CoherentHostSnapshot,
            timeout: std::time::Duration,
        ) -> bool {
            let Some(incoming) = &self.incoming else { return false };
            let (tx, rx) = std::sync::mpsc::channel();
            incoming.send(tx).unwrap();
            if rx.recv_timeout(timeout).is_err() {
                return false;
            }
            self.frame.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            true
        }
        fn capture_frame_png(&self) -> Result<Vec<u8>, String> { Err("unsupported".into()) }
        fn dispatch_host_input(
            &self,
            req: &cavetto_runtime::protocol::HostInputRequest,
        ) -> Result<cavetto_runtime::protocol::HostInputOutcome, String> {
            Ok(cavetto_runtime::protocol::HostInputOutcome {
                route: "host_input".into(),
                requested_target: req.target_id.clone(),
                resolved_point: req.point.or(Some([10.0, 10.0])),
                routed_node_id: Some(2),
                routed_public_id: Some("b1".into()),
                event_dispatched: true,
                listener_invoked: true,
                focus_node_id: Some(2),
                framework_flushed: true,
                scene_committed: true,
                scene_revision: 2,
                frame_id: Some("f2".into()),
                frame_changed: true,
                monotonic_ns: 1_000_000,
                sequence: 1,
            })
        }
        fn invoke_framework_action(
            &self,
            target_id: &str,
            _action: &str,
            _value: Option<&Value>,
        ) -> Result<cavetto_runtime::protocol::HostInputOutcome, String> {
            Ok(cavetto_runtime::protocol::HostInputOutcome {
                route: "framework_invoke".into(),
                requested_target: Some(target_id.to_string()),
                resolved_point: None,
                routed_node_id: Some(2),
                routed_public_id: Some(target_id.to_string()),
                event_dispatched: false,
                listener_invoked: true,
                focus_node_id: Some(2),
                framework_flushed: true,
                scene_committed: true,
                scene_revision: 2,
                frame_id: Some("f2".into()),
                frame_changed: true,
                monotonic_ns: 1_000_000,
                sequence: 1,
            })
        }
        fn trigger_hot_reload(&self) -> Result<u64, String> { Ok(1) }
        fn target_descriptor(&self) -> DebugTargetDescriptor {
            DebugTargetDescriptor {
                session_id: "s".into(), generation_id: "g".into(), process_instance_id: "p".into(),
                framework: "solid".into(),
                engine: cavetto_runtime::EngineIdentity::SpiderMonkey {
                    engine_version: "test".into(),
                    execution_mode: "headless".into(),
                },
                build_profile: "debug".into(), scope_debug_supported: false, source_breakpoints_supported: false,
            }
        }
        fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> { Ok(None) }
        fn step_or_continue_debugger(&self, _: &str) -> Result<(), String> { Ok(()) }
    }

    fn make_rt() -> (TempDir, Arc<CavettoRuntime>) {
        with_host(DummyHost::default())
    }

    fn controller_call(rt: &CavettoRuntime, name: &str, arguments: Value) -> Value {
        let principal = TokenPrincipal {
            principal_id: "contract-test".into(),
            max_role: LeaseRole::Controller,
        };
        handle_mcp_jsonrpc(rt, &principal, &json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":name,"arguments":arguments}
        }))["result"]["structuredContent"].clone()
    }

    #[test]
    fn recorded_coverage_can_be_explained_using_both_public_spellings() {
        let (_dir, rt) = make_rt();
        let lease = controller_call(&rt, "session.lease.acquire", json!({}));
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        let record = |state: &str| controller_call(&rt, "coverage.record", json!({
            "feature_id":"reading", "behavior_id":"locate", "state":state, "leaseEpoch":epoch
        }));
        assert_eq!(record("invented")["error"]["code"], "INVALID_ARGUMENT");
        assert_eq!(record("executed")["ok"], true);
        for (key, value) in [("feature_id", "reading"), ("behavior_id", "locate"),
            ("featureId", "reading"), ("behaviorId", "locate"), ("target", "locate")] {
            let reply = controller_call(&rt, "coverage.explain", json!({(key):value}));
            assert_eq!(reply["data"]["query"], value, "{reply}");
            assert_eq!(reply["data"]["match_count"], 1, "{reply}");
        }
        let preferred = controller_call(&rt, "coverage.explain",
            json!({"target":"locate", "feature_id":"other"}));
        assert_eq!(preferred["data"]["query"], "locate");
    }

    #[test]
    fn lifecycle_defaults_and_utf8_limits_match_the_runtime() {
        let (_dir, rt) = make_rt();
        let lease = controller_call(&rt, "session.lease.acquire", json!({}));
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        let mode = controller_call(&rt, "lifecycle.phase.set", json!({"leaseEpoch":epoch}));
        assert_eq!(mode["ok"], true, "{mode}");
        let phase = inspection_schema("lifecycle.phase.set");
        assert_eq!(phase["properties"]["phase"]["default"], "active");

        // A stale revision stops the valid name before any frame is accessed.
        // The next single byte must instead be rejected at input validation.
        let name = "界".repeat(170) + "é";
        assert_eq!(name.len(), 512);
        let check = |name: &str| controller_call(&rt, "debug.set_variable", json!({
            "name":name, "value":1, "pauseId":"unused", "frameIndex":0,
            "leaseEpoch":epoch, "expectedCodeRevision":"deliberately-stale"
        }));
        let accepted = check(&name);
        assert_eq!(accepted["error"]["code"], "REVISION_MISMATCH", "{accepted}");
        let rejected = check(&(name + "x"));
        assert_eq!(rejected["error"]["code"], "INVALID_ARGUMENT", "{rejected}");
    }

    #[test]
    fn strict_storage_methods_receive_only_operation_arguments() {
        let (_dir, rt) = make_rt();
        let lease = controller_call(&rt, "session.lease.acquire", json!({}));
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        for (method, mut args) in [
            ("storage.cleanup", json!({"scope":"apps","app":"books"})),
            ("storage.export", json!({"destDir":"out","paths":["first.txt"]})),
            ("storage.uninstall", json!({"app":"books","level":"retain"})),
        ] {
            // This Host implements none of the storage actions. Reaching its
            // explicit refusal distinguishes valid arguments from a parse error.
            let call = |args: &Value| controller_call(&rt, method, args.clone());
            assert_eq!(call(&args)["error"]["code"], "UNSUPPORTED_CAPABILITY");
            args["leaseEpoch"] = json!(epoch);
            let result = call(&args);
            assert_eq!(result["error"]["code"], "UNSUPPORTED_CAPABILITY", "{result}");
            args["leaseEpoch"] = json!(epoch + 1);
            assert_eq!(call(&args)["error"]["code"], "PERMISSION_DENIED");
            args["leaseEpoch"] = json!("invalid");
            assert_eq!(call(&args)["error"]["code"], "INVALID_ARGUMENT");
            args["leaseEpoch"] = json!(epoch);
            args["extra"] = json!(true);
            assert_eq!(call(&args)["error"]["code"], "INVALID_ARGUMENT");
        }
    }

    #[test]
    fn invalid_budget_patch_never_partially_changes_active_limits() {
        let (_dir, rt) = make_rt();
        let lease = controller_call(&rt, "session.lease.acquire", json!({}));
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        let read = || controller_call(&rt, "runtime.budgets.get", json!({}))["data"].clone();
        let set = |mut args: Value| {
            args["leaseEpoch"] = json!(epoch);
            controller_call(&rt, "runtime.budgets.set", args)
        };
        let before = read();
        for patch in [
            json!({"maxDurationMs":1000,"maxSteps":0}),
            json!({"max_steps":42,"maxOutputBytes":63}),
            json!({"max_steps":42,"maxMemoryMb":"ten"}),
            json!({"max_steps":42,"maxConcurrency":-1}),
            json!({"maxSteps":42,"max_steps":43}),
        ] {
            let result = set(patch);
            assert_eq!(result["error"]["code"], "INVALID_ARGUMENT", "{result}");
            assert_eq!(read(), before);
        }
        // The CLI serializes unspecified settings as null.
        let result = set(json!({"maxDurationMs":1000,"max_steps":42,"maxConcurrency":null}));
        assert_eq!(result["ok"], true, "{result}");
        let mut expected = before;
        expected["max_duration_ms"] = json!(1000);
        expected["max_steps"] = json!(42);
        assert_eq!(read(), expected);
    }

    fn with_host(host: DummyHost) -> (TempDir, Arc<CavettoRuntime>) {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts")).unwrap());
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let cap = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let rt = CavettoRuntime::new(
            SessionState::new("lab", "linux", "demo", "solid", "debug"),
            store, perms, net, cap, Arc::new(host),
        );
        (dir, rt)
    }

    #[test]
    fn stdio_mcp_initialize_list_and_observe() {
        let (_dir, rt) = make_rt();
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#, "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ui.observe","arguments":{}}}"#, "\n"
        );
        let mut out = Vec::new();
        run_stdio_mcp(rt, Cursor::new(input), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines[0]["result"]["protocolVersion"], "2025-11-25");
        assert!(lines[1]["result"]["tools"].as_array().unwrap().len() >= 25);
        assert_eq!(lines[1]["result"], mcp_tools_manifest());
        assert_eq!(lines[2]["result"]["structuredContent"]["ok"], true);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn ui_wait_allows_frame_delivery_on_the_same_reactor() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let (_dir, rt) = with_host(DummyHost { incoming: Some(tx), ..Default::default() });
        let cfg = Arc::new(RemoteEndpointConfig::loopback_dev("owner".into(), "observer".into()));
        let server = spawn_http_server(rt, cfg, "127.0.0.1:0", None).await.unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for (frame, path) in ["runtime/v1/rpc", "mcp"].into_iter().enumerate() {
            let args = json!({"afterFrameSeq":frame,"timeoutMs":1500});
            let body = if path == "mcp" {
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                    "params":{"name":"ui.wait","arguments":args}})
            } else {
                json!({"request_id":"wait","method":"ui.wait","params":args})
            };
            // Only an async task on this very reactor can deliver the frame.
            // The synchronous Host asks for it after the wait begins.
            let request = client.post(format!("http://{}/{path}", server.addr))
                .bearer_auth("owner").json(&body).send();
            let (response, _) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                tokio::join!(request, async { rx.recv().await.unwrap().send(()).unwrap() })
            }).await.unwrap();
            let data = response.unwrap().json::<Value>().await.unwrap();
            let result = if path == "mcp" { &data["result"]["structuredContent"] } else { &data };
            assert_eq!(result["ok"], true, "{data}");
        }
    }

    #[tokio::test]
    async fn rpc_and_mcp_share_one_identity_and_lease_boundary() {
        let (_dir, rt) = make_rt();
        let config = RemoteEndpointConfig::loopback_dev("owner".into(), "read".into());
        let server = spawn_http_server(rt.clone(), Arc::new(config), "127.0.0.1:0", None)
            .await
            .unwrap();
        let target = rt.session_snapshot().ready_descriptor(
            rt.engine_name(), format!("http://{}", server.addr), false,
        );
        let client = reqwest::Client::new();
        let rpc = |token: &str, method: &str, params: Value| {
            client.post(target.rpc_url()).bearer_auth(token).json(&json!({
                "request_id": "rpc-test", "principal_id": "forged", "method": method, "params": params,
            })).send()
        };
        let mcp = |method: &str, params: Value| {
            client.post(target.mcp_url()).bearer_auth("read").json(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": method, "arguments": params},
            })).send()
        };

        for (method, args) in [
            ("session.lease.acquire", json!({})),
            ("session.lease.acquire", json!({"role":"owner"})),
            ("capability.revoke", json!({"capabilityId":"storage.app"})),
            ("capability.grant", json!({"capabilityId":"storage.app"})),
            ("host.input", json!({"action":"click"})),
            ("operation.batch", json!({})),
        ] {
            let denied = rpc("read", method, args.clone()).await.unwrap();
            assert_eq!(denied.status(), 403);
            let result = denied.json::<Value>().await.unwrap();
            let response = mcp(method, args).await.unwrap().json::<Value>().await.unwrap();
            assert_eq!(response["result"]["isError"], true);
            assert_eq!(result["error"]["code"], "PERMISSION_DENIED");
            assert_eq!(response["result"]["structuredContent"]["error"], result["error"]);
        }
        assert!(rt.session_snapshot().controller_principal.is_none());
        let granted = rpc("owner", "session.lease.acquire", json!({}))
            .await.unwrap().json::<Value>().await.unwrap();
        assert_eq!(granted["data"]["role"], "controller");
        assert_eq!(granted["data"]["principal_id"], "local-dev");
        let status = mcp("session.status", json!({})).await.unwrap().json::<Value>().await.unwrap();
        let session = &status["result"]["structuredContent"]["data"]["session"];
        assert_eq!(session["session_id"], target.session_id);
        assert_eq!(session["lease_epoch"], granted["data"]["lease_epoch"]);
        assert_eq!(session["controller_principal"], "local-dev");
    }

    #[tokio::test]
    async fn rd3_loopback_https_streamable_http_enforces_bearer_origin_and_observer_default() {
        let (_dir, rt) = make_rt();
        let cfg = Arc::new(RemoteEndpointConfig::loopback_dev("owner-tok".into(), "obs-tok".into()));
        let tls = build_loopback_tls_config().unwrap();
        let srv = spawn_http_server(rt, cfg, "127.0.0.1:0", Some(tls)).await.unwrap();

        let cert = reqwest::Certificate::from_pem(&srv.cert_pem).unwrap();
        let client = reqwest::Client::builder()
            .add_root_certificate(cert)
            .build()
            .unwrap();
        let url = format!("https://127.0.0.1:{}/mcp", srv.addr.port());

        // Missing auth rejected (401)
        let r401 = client.post(&url).json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).send().await.unwrap();
        assert_eq!(r401.status().as_u16(), 401);

        // Bad origin rejected (403)
        for origin in ["https://evil.example.com", "https://localhost.invalid", "http://127.0.0.1:99999"] {
            let r403 = client
                .post(&url)
                .header("Authorization", "Bearer obs-tok")
                .header("Origin", origin)
                .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
                .send()
                .await
                .unwrap();
            assert_eq!(r403.status().as_u16(), 403, "{origin}");
        }

        let listed = client
            .post(&url)
            .header("Authorization", "Bearer obs-tok")
            .header("Origin", format!("https://127.0.0.1:{}", srv.addr.port()))
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(listed["result"], mcp_tools_manifest());

        // Observer can inspect, but CANNOT perform mutating host.input
        let r_obs = client
            .post(&url)
            .header("Authorization", "Bearer obs-tok")
            .header("Origin", format!("https://127.0.0.1:{}", srv.addr.port()))
            .json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"ui.observe","arguments":{}}}))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(r_obs["result"]["structuredContent"]["ok"], true);

        let r_denied = client
            .post(&url)
            .header("Authorization", "Bearer obs-tok")
            .json(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"host.input","arguments":{"targetId":"b1","action":"click"}}}))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(r_denied["result"]["isError"], true);

        // Observer CAN inspect read-only capabilities and state.list, but CANNOT mutate state.edit / record.start / coverage.record
        for ro_tool in ["session.capabilities", "state.list", "coverage.gaps"] {
            let r_ro = client
                .post(&url)
                .header("Authorization", "Bearer obs-tok")
                .json(&json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":ro_tool,"arguments":{}}}))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap();
            assert_ne!(r_ro["result"]["isError"], true, "expected read-only {ro_tool} allowed for observer");
        }
        for mut_tool in [
            "state.edit",
            "record.start",
            "coverage.record",
            "storage.cleanup",
            "storage.export",
            "storage.uninstall",
        ] {
            let r_mut = client
                .post(&url)
                .header("Authorization", "Bearer obs-tok")
                .json(&json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":mut_tool,"arguments":{}}}))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap();
            assert_eq!(r_mut["result"]["isError"], true, "expected mutating {mut_tool} denied for observer");
        }
    }
}
