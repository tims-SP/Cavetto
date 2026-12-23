use super::*;
use cavetto_control::{ControlPrincipal, ControlTarget};

fn request(rt: &CavettoRuntime, principal: &str, method: &str, params: Value) -> Value {
    let principal = ControlPrincipal {
        principal_id: principal.into(),
        max_role: LeaseRole::Observer,
    };
    rt.handle_authenticated(&principal, RuntimeRequest {
        request_id: String::new(),
        principal_id: "spoofed".into(),
        lease_epoch: None,
        method: method.into(),
        params,
    }).unwrap_or_else(|error| panic!("observer request rejected: {error}"))
}

fn publish(rt: &CavettoRuntime, module: &str, generation: &str, value: Value) {
    rt.inspector.register_module(module, "application_provider", generation, value, "test provider");
}

#[test]
fn provider_watch_delivers_only_unread_changes_and_stops() {
    let (_dir, rt) = make_runtime(true);
    let generation = rt.session_snapshot().generation_id;
    let observe = |method, params| request(&rt, "observer", method, params);
    publish(&rt, "provider", &generation, json!({"value": 0, "removed": true}));
    publish(&rt, "provider", &generation, json!({"value": 1, "removed": true}));
    assert_eq!(observe("inspect.watch", json!({"moduleId": "missing"}))["error"]["code"], "NOT_FOUND");
    let started = observe("inspect.watch", json!({"moduleId": "provider"}));
    assert_eq!(started["data"]["generationId"], generation);
    let id = started["data"]["watchId"].as_str().unwrap();
    let watch = json!({"watchId": id});
    let read = || observe("inspect.watch.read", watch.clone());
    {
        let _other_observation = rt.code_change.lock();
        assert_eq!(read()["data"]["events"], json!([]));
    }

    publish(&rt, "provider", &generation, json!({"value": 1, "removed": true}));
    publish(&rt, "other", &generation, json!({"value": 99}));
    assert_eq!(read()["data"]["events"], json!([]));
    assert_eq!(rt.inspector.history(Some("provider"), 10).len(), 1);

    publish(&rt, "provider", &generation, json!({"value": 2, "removed": true}));
    publish(&rt, "provider", &generation, json!({"value": 2, "added": true}));
    for method in ["inspect.watch.read", "inspect.watch.stop"] {
        let denied = request(&rt, "other-observer", method, watch.clone());
        assert_eq!(denied["error"]["code"], "NOT_FOUND", "{denied}");
    }
    let invalid = observe("inspect.watch.read", json!({"watchId":id, "limit":0}));
    assert_eq!(invalid["error"]["code"], "INVALID_ARGUMENT");
    let page = observe("inspect.watch.read", json!({"watchId":id, "limit":1}));
    assert_eq!(page["data"]["events"][0]["diff_keys"], json!(["value"]));
    assert_eq!(page["data"]["hasMore"], true);
    let next = read();
    assert_eq!(next["data"]["events"][0]["diff_keys"], json!(["added", "removed"]));
    assert_eq!(next["data"]["hasMore"], false);
    assert_eq!(read()["data"]["events"], json!([]));

    let stopped = observe("inspect.watch.stop", watch.clone());
    assert_eq!(stopped["data"]["stopped"], true);
    publish(&rt, "provider", &generation, json!({"value": 3}));
    assert_eq!(read()["error"]["code"], "NOT_FOUND");
    assert_eq!(rt.inspector.history(Some("provider"), 10).len(), 4);
}

#[test]
fn provider_watch_full_reload_retires_old_id_and_ignores_late_publications() {
    let (_dir, rt) = make_runtime(true);
    let previous = rt.session_snapshot();
    let generation = &previous.generation_id;
    publish(&rt, "provider", generation, json!({"value": 0}));
    let observe = |method, params| request(&rt, "observer", method, params);
    let start = || observe("inspect.watch", json!({"moduleId":"provider"}));
    let old = start()["data"]["watchId"].clone();
    publish(&rt, "provider", generation, json!({"value": 1}));

    // Native and Preview can publish the candidate's first snapshot before the Runtime commits it.
    let next_generation = format!("gen-{}", previous.generation_num + 1);
    publish(&rt, "provider", &next_generation, json!({"value": 1}));
    let control = |method: &str, params, lease_epoch| rt.handle_request(RuntimeRequest {
        request_id: String::new(),
        principal_id: "controller".into(),
        lease_epoch,
        method: method.into(),
        params,
    });
    let lease = control("session.lease.acquire", json!({"role":"controller"}), None);
    let reloaded = control("app.reload", json!({}), lease["data"]["lease_epoch"].as_u64());
    assert_eq!(reloaded["ok"], true, "{reloaded}");
    assert_eq!(rt.session_snapshot().generation_id, next_generation);
    assert_eq!(observe("inspect.watch.read", json!({"watchId":old}))["error"]["code"], "NOT_FOUND");
    let current = start();
    assert_eq!(current["data"]["generationId"], next_generation);
    let current = current["data"]["watchId"].clone();
    let read = || observe("inspect.watch.read", json!({"watchId":current}));
    assert_eq!(read()["data"]["events"], json!([]));

    publish(&rt, "provider", generation, json!({"late": true}));
    publish(&rt, "provider", &next_generation, json!({"value": 2}));
    let page = read();
    assert_eq!(page["data"]["events"].as_array().unwrap().len(), 1);
    assert_eq!(page["data"]["events"][0]["diff_keys"], json!(["value"]));
    let history = rt.inspector.history(Some("provider"), 10);
    assert_eq!(history.len(), 3);
    assert_eq!(history[1].generation_id, next_generation);
    assert!(history[1].diff_keys.is_empty());
}

#[test]
fn provider_watch_overflow_requires_eviction_of_an_unread_matching_record() {
    let (_dir, rt) = make_runtime(true);
    let generation = rt.session_snapshot().generation_id;
    for module in ["watched", "idle", "noise"] {
        publish(&rt, module, &generation, json!({"value": 0}));
    }
    let observe = |method, params| request(&rt, "observer", method, params);
    let start = |module| observe("inspect.watch", json!({"moduleId":module}))["data"]["watchId"].clone();
    let watched = start("watched");
    let idle = start("idle");
    publish(&rt, "watched", &generation, json!({"value": 1}));
    for value in 1..=257 {
        publish(&rt, "noise", &generation, json!({"value": value}));
    }
    let read = |id| observe("inspect.watch.read", json!({"watchId":id}));
    assert_eq!(read(watched.clone())["error"]["code"], "INSPECT_WATCH_OVERFLOW");
    assert_eq!(read(idle.clone())["data"]["events"], json!([]));
    publish(&rt, "idle", &generation, json!({"value": 1}));
    assert_eq!(read(idle)["data"]["events"][0]["diff_keys"], json!(["value"]));
    assert_eq!(observe("inspect.watch.stop", json!({"watchId":watched}))["data"]["stopped"], true);
}
