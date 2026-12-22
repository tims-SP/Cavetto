use cavetto_runtime::{
    export_bundle_to_dir, CavettoRuntime, DebugTargetDescriptor, HostDriver, LeaseRole,
    SessionState,
};
use cavetto_capability_gateway::{DynamicPermissionEngine, LinuxHostBackend, NetworkGateway};
use cavetto_evidence_store::SqliteEvidenceStore;
use cavetto_dev_mcp::{
    build_loopback_tls_config, handle_mcp_jsonrpc, run_stdio_mcp, spawn_http_server,
    RemoteEndpointConfig, TokenPrincipal,
};
use cavetto_test_sdk::CavettoTestClient;
use cavetto_scene_mutation::contract::BoundsRect;
use cavetto_scene_mutation::Scene;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufReader, Cursor, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use tempfile::TempDir;

struct SdkMockHost {
    scene: Mutex<Scene>,
    clicks: Mutex<usize>,
    motion: Mutex<Option<Value>>,
}

impl SdkMockHost {
    fn new() -> Self {
        let mut sc = Scene::default();
        sc.apply_batch(
            json!([
                ["create", 1, "fragment", "", ""],
                ["create", 2, "element", "button", ""],
                ["attr", 2, "id", "save-btn"],
                ["create", 3, "text", "", "Save"],
                ["insert", 2, 3, null],
                ["insert", 1, 2, null],
                ["create", 4, "element", "label", ""],
                ["attr", 4, "id", "status"],
                ["create", 5, "text", "", "idle"],
                ["insert", 4, 5, null],
                ["insert", 1, 4, null]
            ])
            .as_array()
            .unwrap(),
        )
        .unwrap();
        Self {
            scene: Mutex::new(sc),
            clicks: Mutex::new(0),
            motion: Mutex::new(None),
        }
    }
}

impl HostDriver for SdkMockHost {
    fn motion_snapshot(&self) -> Result<Value, String> {
        self.motion.lock().clone().ok_or("snapshot unavailable".into())
    }

    fn snapshot_scene(&self) -> Scene {
        self.scene.lock().clone()
    }
    fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
        BTreeMap::from([(
            2,
            BoundsRect {
                x: 20.0,
                y: 20.0,
                width: 120.0,
                height: 40.0,
                coordinate_space: "window".into(),
                scale_factor: Some(1.0),
            },
        )])
    }
    fn focused_node(&self) -> Option<u64> {
        Some(2)
    }
    fn frame_id(&self) -> Option<String> {
        Some(format!("frame-{}", *self.clicks.lock()))
    }
    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        Err("UNSUPPORTED_CAPABILITY: headless unit host has no framebuffer".into())
    }
    fn dispatch_host_input(
        &self,
        req: &cavetto_runtime::protocol::HostInputRequest,
    ) -> Result<cavetto_runtime::protocol::HostInputOutcome, String> {
        let mut sc = self.scene.lock();
        let nid = if let Some(ref tid) = req.target_id {
            sc.find_by_public_id(tid)
                .ok_or_else(|| "target not found".to_string())?
        } else if let Some([x, y]) = req.point {
            self.layout_bounds()
                .into_iter()
                .find(|(_, b)| x >= b.x && x <= b.x + b.width && y >= b.y && y <= b.y + b.height)
                .map(|(id, _)| id)
                .ok_or_else(|| format!("point [{x}, {y}] missed all bounds"))?
        } else {
            return Err("targetId or point required".into());
        };
        let mut c = self.clicks.lock();
        *c += 1;
        sc.apply_batch(json!([["text", 5, format!("saved-{}", *c)]]).as_array().unwrap())?;
        let rev = sc.revision();
        Ok(cavetto_runtime::protocol::HostInputOutcome {
            route: "host_input".into(),
            requested_target: req.target_id.clone(),
            resolved_point: req.point.or(Some([50.0, 35.0])),
            routed_node_id: Some(nid),
            routed_public_id: sc
                .node(nid)
                .and_then(|n| cavetto_scene_mutation::contract::extract_public_id(&n.attrs)),
            event_dispatched: true,
            listener_invoked: true,
            focus_node_id: Some(nid),
            framework_flushed: true,
            scene_committed: true,
            scene_revision: rev,
            frame_id: Some(format!("frame-{}", *c)),
            frame_changed: true,
            monotonic_ns: (*c as u64).saturating_mul(1_000_000),
            sequence: *c as u64,
        })
    }
    fn invoke_framework_action(
        &self,
        target_id: &str,
        _action: &str,
        _value: Option<&Value>,
    ) -> Result<cavetto_runtime::protocol::HostInputOutcome, String> {
        let mut sc = self.scene.lock();
        let nid = sc
            .find_by_public_id(target_id)
            .ok_or_else(|| "target not found".to_string())?;
        let mut c = self.clicks.lock();
        *c += 1;
        sc.apply_batch(json!([["text", 5, format!("saved-{}", *c)]]).as_array().unwrap())?;
        let rev = sc.revision();
        Ok(cavetto_runtime::protocol::HostInputOutcome {
            route: "framework_invoke".into(),
            requested_target: Some(target_id.to_string()),
            resolved_point: None,
            routed_node_id: Some(nid),
            routed_public_id: Some(target_id.to_string()),
            event_dispatched: false,
            listener_invoked: true,
            focus_node_id: Some(nid),
            framework_flushed: true,
            scene_committed: true,
            scene_revision: rev,
            frame_id: Some(format!("frame-{}", *c)),
            frame_changed: true,
            monotonic_ns: (*c as u64).saturating_mul(1_000_000),
            sequence: *c as u64,
        })
    }
    fn trigger_hot_reload(&self) -> Result<u64, String> {
        Ok(self.scene.lock().revision())
    }
    fn target_descriptor(&self) -> DebugTargetDescriptor {
        DebugTargetDescriptor {
            session_id: "sdk-sess".into(),
            generation_id: "gen-1".into(),
            process_instance_id: "proc-sdk".into(),
            framework: "solid".into(),
            engine: cavetto_runtime::EngineIdentity::SpiderMonkey {
                engine_version: "sdk-test".into(),
                execution_mode: "headless".into(),
            },
            build_profile: "debug".into(),
            scope_debug_supported: true,
            source_breakpoints_supported: true,
        }
    }
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        Ok(Some(vec![json!({"func": "sdkHandler", "locals": {"ok": true}})]))
    }
    fn step_or_continue_debugger(&self, _action: &str) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn motion_compare_sdk_and_mcp_share_selected_baseline_removal_and_rejection() {
    let track = |id: &str| json!({"track_id":id,"element_id":"panel","shared_id":null,
        "channel":"opacity","model":"spring","state":"running",
        "current_value":{"kind":"scalar","value":0.5},"target_value":{"kind":"scalar","value":1.0},
        "velocity":[0.1],"elapsed_ms":10.0,"interruption_count":0,"capability":{"status":"supported"}});
    let a = track("a");
    let b = track("b");
    let dir = TempDir::new().unwrap();
    let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("artifacts")).unwrap());
    let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
    let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
    let cap = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
    let host = Arc::new(SdkMockHost::new());
    *host.motion.lock() = Some(json!({"snapshot":{"tracks":[a.clone(),b.clone()]}}));
    let rt = CavettoRuntime::new(SessionState::new("motion", "linux", "fixture", "solid", "debug"),
        store, perms, net, cap, host.clone());
    let mut sdk = CavettoTestClient::in_process(rt.clone(), "motion-compare");
    let baseline = sdk.call("motion.snapshot", json!({"trackId":"a"})).unwrap();
    assert_eq!(baseline["ok"], true);
    assert_eq!(baseline["data"]["tracks"].as_array().unwrap().len(), 1);
    assert_eq!(sdk.motion_compare(baseline.clone(), Some("a")).unwrap()["error"]["code"], "PERMISSION_DENIED");
    let principal = TokenPrincipal { principal_id: "motion-compare".into(), max_role: LeaseRole::Owner };
    let no_lease = handle_mcp_jsonrpc(rt.as_ref(), &principal, &json!({"jsonrpc":"2.0","id":1,
        "method":"tools/call","params":{"name":"motion.compare",
        "arguments":{"baseline":baseline,"trackId":"a"}}}));
    assert_eq!(no_lease["result"]["isError"], true);
    assert_eq!(no_lease["result"]["structuredContent"]["error"]["code"], "PERMISSION_DENIED");
    let epoch = sdk.acquire_controller().unwrap();
    for args in [json!({"baseline":baseline,"trackId":"a","leaseEpoch":epoch+1})] {
        let denied = handle_mcp_jsonrpc(rt.as_ref(), &principal, &json!({"jsonrpc":"2.0","id":1,
            "method":"tools/call","params":{"name":"motion.compare","arguments":args}}));
        assert_eq!(denied["result"]["isError"], true);
        assert_eq!(denied["result"]["structuredContent"]["error"]["code"], "PERMISSION_DENIED");
    }
    let observer = TokenPrincipal { principal_id: "observer".into(), max_role: LeaseRole::Observer };
    let denied = handle_mcp_jsonrpc(rt.as_ref(), &observer, &json!({"jsonrpc":"2.0","id":1,
        "method":"tools/call","params":{"name":"motion.compare",
        "arguments":{"baseline":baseline,"trackId":"a","leaseEpoch":epoch}}}));
    assert_eq!(denied["result"]["isError"], true);
    assert_eq!(denied["result"]["structuredContent"]["ok"], false);
    let mcp = |baseline: Value, id: Option<&str>| {
        let mut args = json!({"baseline":baseline,"leaseEpoch":epoch});
        if let Some(id) = id { args["trackId"] = json!(id); }
        handle_mcp_jsonrpc(rt.as_ref(), &principal, &json!({"jsonrpc":"2.0","id":1,
            "method":"tools/call","params":{"name":"motion.compare","arguments":args}}))
    };
    let same = sdk.motion_compare(baseline.clone(), Some("a")).unwrap();
    assert_eq!(same["ok"], true, "{same}");
    assert_eq!(same["data"]["diffCount"], 0);
    let mcp_same = mcp(baseline.clone(), Some("a"));
    assert_eq!(mcp_same["result"]["isError"], false);
    assert_eq!(mcp_same["result"]["structuredContent"]["data"], same["data"]);
    assert_eq!(sdk.motion_compare(baseline.clone(), None).unwrap()["data"]["diffCount"], 1);
    assert_eq!(mcp(baseline.clone(), None)["result"]["structuredContent"]["data"]["diffCount"], 1);
    *host.motion.lock() = Some(json!({"snapshot":{"tracks":[b]}}));
    let removed = sdk.motion_compare(baseline.clone(), Some("a")).unwrap();
    assert_eq!(removed["data"]["diffCount"], 1);
    assert_eq!(removed["data"]["diffs"][0]["removed"], a);
    assert_eq!(mcp(baseline.clone(), Some("a"))["result"]["structuredContent"]["data"], removed["data"]);
    for invalid in [json!({"ok":false,"data":{"tracks":[]}}), json!({"tracks":null}),
        json!({"tracks":[{}]}), json!({"tracks":[a.clone(),a]})] {
        let rejected = sdk.motion_compare(invalid.clone(), Some("a")).unwrap();
        assert_eq!(rejected["ok"], false);
        assert_eq!(rejected["error"]["code"], "INVALID_ARGUMENT");
        let response = mcp(invalid, Some("a"));
        assert_eq!(response["result"]["isError"], true);
        assert_eq!(response["result"]["structuredContent"]["error"]["code"], "INVALID_ARGUMENT");
    }
    *host.motion.lock() = None;
    assert_eq!(sdk.motion_compare(baseline.clone(), Some("a")).unwrap()["error"]["code"], "MOTION_ERROR");
    let unavailable = mcp(baseline, Some("a"));
    assert_eq!(unavailable["result"]["isError"], true);
    assert_eq!(unavailable["result"]["structuredContent"]["error"]["code"], "MOTION_ERROR");
}

#[tokio::test]
async fn rust_sdk_rd3_https_cli_mcp_stdio_and_db4b_bundle_work_end_to_end() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(
        SqliteEvidenceStore::open(dir.path().join("evidence.sqlite"), dir.path().join("artifacts"))
            .unwrap(),
    );
    let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
    let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
    let cap_be = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
    let preview = "http://127.0.0.1:8788/";
    let sess = SessionState::new("cavetto", "web-wasm32", "settings-demo", "solid", "debug")
        .with_preview_url(preview);
    let rt = CavettoRuntime::new(
        sess,
        store.clone(),
        perms,
        net,
        cap_be,
        Arc::new(SdkMockHost::new()),
    );

    let cfg = Arc::new(RemoteEndpointConfig::loopback_dev(
        "local-dev-token".into(),
        "remote-observer-token".into(),
    ));
    let tls = build_loopback_tls_config().unwrap();
    let srv = spawn_http_server(rt.clone(), cfg, "127.0.0.1:0", Some(tls))
        .await
        .unwrap();
    let base_url = format!("https://127.0.0.1:{}", srv.addr.port());

    // 1. Rust CavettoTestClient over RD3 HTTPS TLS (all blocking calls on blocking thread pool).
    let endpoint = base_url.clone();
    tokio::task::spawn_blocking(move || {
        let mut client =
            CavettoTestClient::connect_http(endpoint, "local-dev-token", "rust-sdk-e2e").unwrap();
        let epoch = client.acquire_controller().unwrap();
        assert!(epoch >= 1);

        let clicked = client.click("save-btn").unwrap();
        assert_eq!(clicked["ok"], true);

        let targets = client.call("debug.targets.list", json!({})).unwrap();
        assert_eq!(targets["ok"], true);
        let target = &targets["data"]["targets"][0];
        assert_eq!(target["scope_debug_supported"], true);
        assert_eq!(target["engine"], "spidermonkey");
        let caps = client.session_capabilities().unwrap();
        assert_eq!(caps["data"]["engine"], target["engine"]);
        assert_eq!(caps["data"]["engine_version"], "sdk-test");
        assert_eq!(caps["data"]["execution_mode"], "headless");
        assert!(caps["data"].get("hermes_engine_digest").is_none());

        let scenario = client
            .run_scenario(json!({
                "scenario_id": "sdk-click-save",
                "scenario_version": "0.1",
                "description": "Rust SDK click and assert saved-2",
                "steps": [{"action": "click", "target_id": "save-btn"}],
                "assertions": [
                    {"assertion_id": "a1", "target_id": "status", "kind": "text_equals", "expected": "saved-2"}
                ],
                "lifecycle_policy": "reset_fixture"
            }))
            .unwrap();
        assert_eq!(scenario["data"]["outcome"], "passed");

        let trace = client.trace_query(None).unwrap();
        assert_eq!(trace["ok"], true);
        assert!(!trace["data"]["events"].as_array().unwrap().is_empty());
        assert!(!trace["data"]["spans"].as_array().unwrap().is_empty());
    })
    .await
    .unwrap();

    // 2. In-process stdio MCP transport loop verification.
    let mcp_input = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"session.status\",\"arguments\":{}}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"ui.observe\",\"arguments\":{}}}\n"
    );
    let mut mcp_out = Vec::new();
    run_stdio_mcp(rt.clone(), BufReader::new(Cursor::new(mcp_input.as_bytes())), &mut mcp_out).unwrap();
    let out_str = String::from_utf8(mcp_out).unwrap();
    let lines: Vec<Value> = out_str
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["result"]["protocolVersion"], "2025-11-25");
    assert!(!lines[1]["result"]["tools"].as_array().unwrap().is_empty());
    assert_eq!(lines[2]["result"]["structuredContent"]["ok"], true);
    assert_eq!(lines[2]["result"]["structuredContent"]["data"]["target"]["engine"], "spidermonkey");
    assert_eq!(
        lines[3]["result"]["structuredContent"]["data"]["gcp"]["protocolVersion"],
        "0.1"
    );

    // 3. Also test `cavetto-dev mcp-stdio` subprocess if binary exists next to test executable or in workspace target/debug.
    let bin_name = if cfg!(windows) { "cavetto-dev.exe" } else { "cavetto-dev" };
    let mut exe_dir = std::env::current_exe().unwrap();
    exe_dir.pop(); // test binary
    if exe_dir.ends_with("deps") {
        exe_dir.pop();
    }
    let workspace_dbg = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/debug")
        .join(bin_name);
    let cavetto_dev_bin = if exe_dir.join(bin_name).exists() {
        exe_dir.join(bin_name)
    } else {
        workspace_dbg
    };
    if cavetto_dev_bin.exists() {
        let registry = dir.path().join("cavetto/targets");
        std::fs::create_dir_all(&registry).unwrap();
        let web = rt.session_snapshot().ready_descriptor(rt.engine_name(), &base_url, true);
        let other = SessionState::new("cavetto", "linux-x64", "settings-demo", "solid", "debug")
            .ready_descriptor(rt.engine_name(), "http://127.0.0.1:1", false);
        for desc in [&web, &other] {
            let file = registry.join(format!("target-{}.json", desc.session_id));
            std::fs::write(file, desc.connection_info().to_string()).unwrap();
        }
        let runtime_dir = dir.path().to_owned();
        tokio::task::spawn_blocking(move || {
            let cli = || {
                let mut cmd = Command::new(&cavetto_dev_bin);
                cmd.env("XDG_RUNTIME_DIR", &runtime_dir)
                    .env("CAVETTO_DEV_RUNTIME_ENDPOINT", &other.rpc_endpoint)
                    .env("CAVETTO_DEV_RUNTIME_TOKEN", "local-dev-token");
                cmd
            };
            let listing = cli().arg("targets").output().unwrap();
            let info: Value = serde_json::from_slice(&listing.stdout).unwrap();
            let targets = info["targets"].as_array().unwrap();
            assert_eq!(targets.len(), 2);
            assert!(targets.contains(&web.connection_info()));
            assert_eq!(web.connection_info()["endpoint"], web.rpc_endpoint);
            let ambiguous = cli().args(["--target", "settings-demo", "status"]).output().unwrap();
            assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("ambiguous"));
            let status = cli().args(["--target", &web.session_id, "status"]).output().unwrap();
            let session: Value = serde_json::from_slice(&status.stdout).unwrap();
            assert_eq!(session["sessionId"], web.session_id);
            let mut child = cli()
                .args(["--target", &format!("{preview}?backend=webgl#board"), "mcp-stdio"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            {
                let mut stdin = child.stdin.take().unwrap();
                stdin
                    .write_all(
                        b"{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"initialize\",\"params\":{}}\n\
                          {\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n\
                          {\"jsonrpc\":\"2.0\",\"id\":12,\"method\":\"tools/call\",\"params\":{\"name\":\"ui.observe\",\"arguments\":{}}}\n",
                    )
                    .unwrap();
            }
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "cavetto-dev mcp-stdio failed: {:?}", output);
            let stdout = String::from_utf8(output.stdout).unwrap();
            let cli_lines: Vec<Value> = stdout
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert_eq!(cli_lines.len(), 2);
            assert_eq!(cli_lines[0]["result"]["serverInfo"]["name"], "cavetto-dev-mcp");
            let observed = &cli_lines[1]["result"]["structuredContent"];
            assert_eq!(observed["ok"], true);
            assert_eq!(observed["sessionId"], web.session_id);
        })
        .await
        .unwrap();
    } else {
        // Fallback direct handle check if only unit test binary built
        let direct = handle_mcp_jsonrpc(
            rt.as_ref(),
            &TokenPrincipal {
                principal_id: "local-dev".into(),
                max_role: LeaseRole::Owner,
            },
            &json!({"jsonrpc":"2.0","id":9,"method":"initialize","params":{}}),
        );
        assert_eq!(direct["result"]["serverInfo"]["name"], "cavetto-dev-mcp");
    }

    // 4. DB4b diagnostic bundle export verification.
    let bundle_dir = dir.path().join("diag-bundle");
    export_bundle_to_dir(&store, &bundle_dir).unwrap();
    assert!(bundle_dir.join("evidence.sqlite").exists());
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(bundle_dir.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["bundle_version"], "0.2");
    assert_eq!(manifest["envelope_version"], 2);
    assert_eq!(manifest["schema_version"], 3);
    assert_eq!(manifest["files"][0], "evidence.sqlite");
}
