use super::*;
use std::process::Command;

fn call(rt: &CavettoRuntime, method: &str, params: Value, lease_epoch: Option<u64>) -> Value {
    rt.handle_request(RuntimeRequest {
        request_id: String::new(),
        principal_id: "scenario-driver".into(),
        lease_epoch,
        method: method.into(),
        params,
    })
}

fn acquire(rt: &CavettoRuntime) -> Option<u64> {
    let result = call(rt, "session.lease.acquire", json!({"role":"controller"}), None);
    assert_eq!(result["ok"], true, "{result}");
    Some(result["data"]["lease_epoch"].as_u64().unwrap())
}

const ROOT: &str = "CAVETTO_SCENARIO_RESTART_TEST_ROOT";

fn child(root: &std::path::Path, phase: &str) -> u32 {
    let process = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::scenario_actions::restart_requires_an_actual_process_transition_and_fresh_lease"])
        .env(ROOT, root)
        .env("CAVETTO_SCENARIO_PHASE", phase)
        .stdout(std::process::Stdio::piped())
        .spawn().unwrap();
    let pid = process.id();
    let output = process.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    assert!(!is_pid_alive(pid));
    let receipt: Value = serde_json::from_slice(&std::fs::read(root.join(phase)).unwrap()).unwrap();
    assert_eq!(receipt["pid"], pid);
    pid
}

#[test]
fn restart_rejects_a_substitute_pid_while_predecessor_is_alive() {
    let dir = TempDir::new().unwrap();
    run_phase(dir.path(), "live");
}

#[test]
fn restart_requires_an_actual_process_transition_and_fresh_lease() {
    if let Ok(root) = std::env::var(ROOT) {
        run_phase(std::path::Path::new(&root), &std::env::var("CAVETTO_SCENARIO_PHASE").unwrap());
        return;
    }
    let dir = TempDir::new().unwrap();
    let sentinel = dir.path().join("user-data");
    std::fs::write(&sentinel, "retained").unwrap();
    let mut previous = child(dir.path(), "before");
    for phase in ["after", "again"] {
        let current = child(dir.path(), phase);
        assert_ne!(current, previous);
        assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "retained");
        previous = current;
    }
}

fn run_phase(root: &std::path::Path, phase: &str) {
    let services = RuntimeServices::open(root, None, |path, perms| {
        Ok(Arc::new(LinuxHostBackend::new(path, perms).map_err(|e| e.to_string())?))
    }).unwrap();
    let session = SessionState::new("test", "local", "settings", "solid", "debug");
    let mut identity = json!({"pid":std::process::id(), "sessionId":session.session_id,
                          "processInstanceId":session.runtime_process_instance_id});
    let host = Arc::new(MockHost::new(true));
    let rt = CavettoRuntime::bind(session, services, host.clone());
    let request = |from: &Value, epoch| call(&rt, "scenario.run", json!({
        "restartFrom":from, "scenario":{
            "scenario_id":"relaunch", "scenario_version":"1", "description":"check replacement",
            "lifecycle_policy":"restart_app", "fixtures":[["probe",{}]],
            "steps":[{"action":"click","target_id":"save-btn"}],
            "assertions":[{"assertion_id":"saved","kind":"text_equals","target_id":"status","expected":"saved-1"}]
        }
    }), epoch);
    assert_eq!(request(&identity, None)["error"]["code"], "PERMISSION_DENIED");
    let epoch = acquire(&rt);
    assert_eq!(request(&identity, epoch)["error"]["code"], "UNSUPPORTED_CAPABILITY");
    assert!(rt.test_control.fixtures().is_empty());
    identity["leaseEpoch"] = json!(epoch);
    if phase == "overlap" {
        let mut old: Value = serde_json::from_slice(&std::fs::read(root.join("live")).unwrap()).unwrap();
        let live_pid = old["pid"].as_u64().unwrap() as u32;
        assert!(is_pid_alive(live_pid));
        assert_eq!(request(&old, epoch)["error"]["code"], "UNSUPPORTED_CAPABILITY");
        // A different process exiting does not prove that our predecessor exited.
        let mut other = Command::new(std::env::current_exe().unwrap())
            .arg("--list").stdout(std::process::Stdio::null()).spawn().unwrap();
        assert!(other.wait().unwrap().success());
        assert!(!is_pid_alive(other.id()));
        old["pid"] = json!(other.id());
        let reply = request(&old, epoch);
        assert!(is_pid_alive(live_pid));
        assert_eq!(reply["error"]["code"], "UNSUPPORTED_CAPABILITY", "{reply}");
        assert!(rt.test_control.fixtures().is_empty());
        assert_eq!(*host.clicks.lock(), 0);
    }
    if matches!(phase, "after" | "again") {
        let previous = if phase == "after" { "before" } else { "after" };
        let old: Value = serde_json::from_slice(&std::fs::read(root.join(previous)).unwrap()).unwrap();
        let current = rt.session_snapshot();
        assert_eq!(current.generation_num, 1);
        assert_eq!(current.generation_id, host.target_descriptor().generation_id);
        let leases = rt.evidence.query_events(None, None, Some("runtime.lease.acquired"), 2).unwrap();
        assert_eq!(leases.len(), 2);
        for (lease, receipt) in leases.iter().zip([&old, &identity]) {
            let ctx = &lease.envelope.context;
            assert_eq!(ctx.session_id.as_deref(), receipt["sessionId"].as_str());
            assert_eq!(ctx.runtime_process_instance_id.as_deref(), receipt["processInstanceId"].as_str());
            assert_eq!(lease.envelope.payload["lease_epoch"], receipt["leaseEpoch"]);
        }
        for key in ["pid", "sessionId", "processInstanceId"] {
            assert_ne!(old[key], identity[key]);
        }
        let mut invalid = old.clone();
        invalid["pid"] = identity["pid"].clone();
        assert_eq!(request(&invalid, epoch)["error"]["code"], "UNSUPPORTED_CAPABILITY");
        invalid = old.clone();
        invalid["processInstanceId"] = json!("unknown");
        assert_eq!(request(&invalid, epoch)["error"]["code"], "UNSUPPORTED_CAPABILITY");
        assert_eq!(request(&old, Some(0))["error"]["code"], "PERMISSION_DENIED");
        let stale = old["leaseEpoch"].as_u64().unwrap();
        let replay = request(&old, Some(stale));
        assert_eq!(replay["error"]["code"], "PERMISSION_DENIED", "{replay}");
        assert_ne!(epoch, Some(stale));
        assert_eq!(request(&old, None)["error"]["code"], "PERMISSION_DENIED");
        assert!(rt.test_control.fixtures().is_empty());
        assert_eq!(*host.clicks.lock(), 0);
        let mut wrong = old.clone();
        wrong["leaseEpoch"] = json!(epoch);
        assert_eq!(request(&wrong, epoch)["error"]["code"], "UNSUPPORTED_CAPABILITY");
        assert_eq!(*host.clicks.lock(), 0);
        // The original SDK sends only the three process identity fields.
        let mut from = old.clone();
        if phase == "again" {
            from.as_object_mut().unwrap().remove("leaseEpoch");
        }
        let result = request(&from, epoch);
        assert_eq!(result["data"]["outcome"], "passed", "{result}");
        assert_eq!(result["data"]["evidence"]["status"], "committed");
        let runs = rt.evidence.query_events(Some(&current.session_id), None, Some("scenario.run.started"), 2).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].envelope.context.generation_id.as_ref(), Some(&current.generation_id));
        assert_eq!(request(&old, epoch)["error"]["code"], "UNSUPPORTED_CAPABILITY");
        assert_eq!(*host.clicks.lock(), 1);
        // Ordinary session reuse still permits an omitted epoch for the holder.
        let reused = call(&rt, "scenario.run", json!({
            "scenario_id":"reuse", "scenario_version":"1", "description":"continue after restart",
            "lifecycle_policy":"reuse_session", "steps":[{"action":"click","target_id":"save-btn"}],
            "assertions":[{"assertion_id":"saved","kind":"text_equals","target_id":"status","expected":"saved-2"}]
        }), None);
        assert_eq!(reused["data"]["outcome"], "passed", "{reused}");
    }
    assert!(matches!(phase, "before" | "after" | "again" | "live" | "overlap"));
    let file = std::fs::File::create_new(root.join(phase)).unwrap();
    serde_json::to_writer(file, &identity).unwrap();
    if phase == "live" {
        child(root, "overlap");
        assert_eq!(rt.session_snapshot().lease_epoch, epoch.unwrap());
    }
}

#[test]
fn scenario_requires_the_same_locator_as_direct_host_input() {
    let host = Arc::new(MockHost::new(true));
    let (_dir, rt) = make_runtime_with_host(host.clone());
    let epoch = acquire(&rt);
    let run = |steps: Value| call(&rt, "scenario.run", json!({
        "scenario_id":"locator", "scenario_version":"1", "description":"input must be located",
        "lifecycle_policy":"reuse_session", "steps":steps,
        "assertions":[{"assertion_id":"present","kind":"element_exists","target_id":"status","expected":true}]
    }), epoch);
    for action in ["click", "double_click", "pointer_down", "pointer_move", "pointer_up",
                   "type", "input", "toggle", "change", "scroll"] {
        let direct = call(&rt, "host.input", json!({"action":action}), epoch);
        assert_eq!(direct["error"]["code"], "INVALID_ARGUMENT", "{direct}");
        let result = run(json!([{"action":action}, {"action":"click","target_id":"save-btn"}]));
        assert_eq!(result["data"]["outcome"], "failed", "{result}");
        let steps = result["data"]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0]["status"], "failed");
        assert_eq!(steps[0]["message"], direct["error"]["message"]);
        assert!(host.gesture_dispatch_times.lock().is_empty());
        assert_eq!(*host.clicks.lock(), 0);
    }

    let result = run(json!([
        {"action":"key_down","value":"Enter"}, {"action":"dismiss"},
        {"action":"pointer_down","target_id":"save-btn"}, {"action":"pointer_up","point":[50,35]}
    ]));
    assert_eq!(result["data"]["outcome"], "passed", "{result}");
    assert_eq!(host.gesture_dispatch_times.lock().len(), 4);
}

#[test]
fn missing_route_and_unconfirmed_click_never_change_history() {
    let host = Arc::new(MockHost::new(true));
    let (_dir, rt) = make_runtime_with_host(host.clone());
    bind_route_target(&host, &rt);
    let epoch = acquire(&rt);
    let navigate = |id: &str, mode: &str| call(&rt, "test_control.route.navigate",
        json!({"routeId":id, "mode":mode}), epoch);
    let initial = rt.test_control.route().history;
    for id in ["", "missing", "save-btn"] {
        assert_eq!(navigate(id, "user_navigation")["error"]["code"], "UNSUPPORTED_CAPABILITY");
        let result = call(&rt, "scenario.run", json!({
            "scenario_id":"absent", "scenario_version":"1", "description":"no provider",
            "lifecycle_policy":"reuse_session",
            "steps":[{"action":"navigate","target_id":id},{"action":"click","target_id":"save-btn"}],
            "assertions":[{"assertion_id":"present","kind":"element_exists","target_id":"status","expected":true}]
        }), epoch);
        assert_eq!(result["data"]["outcome"], "unsupported", "{result}");
    }
    host.scene.lock().apply_batch(&[
        json!(["attr", 2, "role", "tab"]), json!(["attr", 2, "selected", false]),
    ]).unwrap();
    assert_eq!(navigate("save-btn", "deep_link")["error"]["code"], "UNSUPPORTED_CAPABILITY");
    assert_eq!(*host.clicks.lock(), 0);
    // This listener changes text and commits a revision but never selects the tab.
    assert_eq!(navigate("save-btn", "test_entry")["error"]["code"], "TEST_CONTROL_ERROR");
    assert_eq!(*host.clicks.lock(), 1);
    assert_eq!(rt.test_control.route().history, initial);
    for (phase, count) in [("activation_requested", 1), ("activation_failed", 1), ("activated", 0)] {
        let name = format!("test_control.intervention.{phase}");
        let events = rt.evidence.query_events(None, None, Some(&name), 2).unwrap();
        assert_eq!(events.len(), count);
    }
}

fn bind_route_target(host: &MockHost, rt: &CavettoRuntime) {
    let session = rt.session_snapshot();
    *host.route_target_identity.lock() = Some((session.session_id, session.runtime_process_instance_id));
}

#[test]
fn navigation_accepts_only_the_registered_tab_in_the_same_target() {
    for scenario in [false, true] {
        for (replace_scene, advance_generation) in [(false, false), (true, false), (false, true)] {
            let host = Arc::new(MockHost::new(true));
            let (_dir, rt) = make_runtime_with_host(host.clone());
            bind_route_target(&host, &rt);
            let epoch = acquire(&rt);
            let register = [json!(["attr", 2, "role", "tab"]), json!(["attr", 2, "selected", false])];
            host.scene.lock().apply_batch(&register).unwrap();
            let mut after = if replace_scene {
                let mut other = MockHost::new(true).scene.into_inner();
                other.apply_batch(&register).unwrap();
                other
            } else {
                host.scene.lock().clone()
            };
            after.apply_batch(&[json!(["attr", 2, "selected", true])]).unwrap();
            *host.route_scene_after_input.lock() = Some((after, advance_generation));

            let reply = if scenario {
                call(&rt, "scenario.run", json!({
                    "scenario_id":"route-receipt", "scenario_version":"1", "description":"target identity",
                    "lifecycle_policy":"reuse_session", "steps":[{"action":"navigate","target_id":"save-btn"}],
                    "assertions":[{"assertion_id":"present","kind":"element_exists","target_id":"status","expected":true}]
                }), epoch)
            } else {
                call(&rt, "test_control.route.navigate", json!({"routeId":"save-btn","mode":"test_entry"}), epoch)
            };
            let confirmed = !replace_scene && !advance_generation;
            assert_eq!(*host.clicks.lock(), 1);
            if scenario {
                assert_eq!(reply["data"]["steps"][0]["status"], if confirmed { "completed" } else { "failed" }, "{reply}");
                assert_eq!(reply["data"]["outcome"], if confirmed { "passed" } else { "failed" }, "{reply}");
            } else if confirmed {
                assert_eq!(reply["ok"], true, "{reply}");
            } else {
                assert_eq!(reply["error"]["code"], "TEST_CONTROL_ERROR", "{reply}");
            }
            assert_eq!(rt.test_control.route().history.len(), if confirmed { 2 } else { 1 });
            let phase = if confirmed { "activated" } else { "activation_failed" };
            let events = rt.evidence.query_events(None, None, Some(&format!("test_control.intervention.{phase}")), 2).unwrap();
            assert_eq!(events.len(), 1);
            if !confirmed {
                assert!(rt.evidence.query_events(None, None, Some("test_control.intervention.activated"), 2).unwrap().is_empty());
            }
        }
    }
}
