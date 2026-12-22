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

#[test]
fn restart_requires_an_actual_process_transition_and_fresh_lease() {
    const ROOT: &str = "CAVETTO_SCENARIO_RESTART_TEST_ROOT";
    let Ok(root) = std::env::var(ROOT) else {
        let dir = TempDir::new().unwrap();
        let sentinel = dir.path().join("user-data");
        std::fs::write(&sentinel, "retained").unwrap();
        for phase in ["before", "after"] {
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::scenario_actions::restart_requires_an_actual_process_transition_and_fresh_lease"])
                .env(ROOT, dir.path())
                .env("CAVETTO_SCENARIO_PHASE", phase)
                .output().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
            assert!(dir.path().join(phase).is_file());
            assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "retained");
        }
        return;
    };
    let root = std::path::Path::new(&root);
    let services = RuntimeServices::open(root, None, |path, perms| {
        Ok(Arc::new(LinuxHostBackend::new(path, perms).map_err(|e| e.to_string())?))
    }).unwrap();
    let session = SessionState::new("test", "local", "settings", "solid", "debug");
    let identity = json!({"pid":std::process::id(), "sessionId":session.session_id,
                          "processInstanceId":session.runtime_process_instance_id});
    let rt = CavettoRuntime::bind(session, services, Arc::new(MockHost::new(true)));
    let request = |from: &Value, epoch| call(&rt, "scenario.run", json!({
        "restartFrom":from, "scenario":{
            "scenario_id":"relaunch", "scenario_version":"1", "description":"check replacement",
            "lifecycle_policy":"restart_app", "fixtures":[["probe",{}]], "steps":[],
            "assertions":[{"assertion_id":"present","kind":"element_exists","target_id":"status","expected":true}]
        }
    }), epoch);
    let phase = std::env::var("CAVETTO_SCENARIO_PHASE").unwrap();
    assert_eq!(request(&identity, None)["error"]["code"], "PERMISSION_DENIED");
    let epoch = acquire(&rt);
    assert_eq!(request(&identity, epoch)["error"]["code"], "UNSUPPORTED_CAPABILITY");
    assert!(rt.test_control.fixtures().is_empty());
    if phase == "after" {
        let old: Value = serde_json::from_slice(&std::fs::read(root.join("before")).unwrap()).unwrap();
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
        let result = request(&old, epoch);
        assert_eq!(result["data"]["outcome"], "passed", "{result}");
        assert_eq!(request(&old, epoch)["error"]["code"], "UNSUPPORTED_CAPABILITY");
    }
    assert!(matches!(phase.as_str(), "before" | "after"));
    let file = std::fs::File::create_new(root.join(phase)).unwrap();
    serde_json::to_writer(file, &identity).unwrap();
}

#[test]
fn missing_route_and_unconfirmed_click_never_change_history() {
    let host = Arc::new(MockHost::new(true));
    let (_dir, rt) = make_runtime_with_host(host.clone());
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
