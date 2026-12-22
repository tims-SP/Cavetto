//! Spec: docs/specs/dev-runtime-control-plane.md. A Host error can also be
//! INVALID_ARGUMENT, so observe admission independently of the response code.
use super::*;

#[derive(Default)]
struct StorageHost(Mutex<Vec<Value>>);

impl HostDriver for StorageHost {
    fn storage_usage(&self) -> Result<Value, String> {
        self.0.lock().push(json!(["usage"]));
        Ok(Value::Null)
    }

    fn storage_cleanup(&self, scope: &str, app: Option<&str>) -> Result<Value, String> {
        self.0.lock().push(json!(["cleanup", scope, app]));
        Ok(Value::Null)
    }

    fn storage_export_home(&self, dest: &str, paths: Option<&[String]>) -> Result<Value, String> {
        self.0.lock().push(json!(["export", dest, paths]));
        Ok(Value::Null)
    }

    fn storage_uninstall(&self, app: &str, level: &str) -> Result<Value, String> {
        self.0.lock().push(json!(["uninstall", app, level]));
        Ok(Value::Null)
    }

    fn snapshot_scene(&self) -> Scene {
        Scene::default()
    }
    fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
        BTreeMap::new()
    }
    fn focused_node(&self) -> Option<u64> {
        None
    }
    fn frame_id(&self) -> Option<String> {
        None
    }
    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        unreachable!()
    }
    fn trigger_hot_reload(&self) -> Result<u64, String> {
        unreachable!()
    }
    fn target_descriptor(&self) -> DebugTargetDescriptor {
        MinimalNoopHost { web: false }.target_descriptor()
    }
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        unreachable!()
    }
    fn step_or_continue_debugger(&self, _: &str) -> Result<(), String> {
        unreachable!()
    }
}

#[test]
fn storage_selection_is_validated_before_any_host_call() {
    let host = Arc::new(StorageHost::default());
    let (_dir, rt) = make_runtime_with_host(host.clone());
    let call = |method: &str, params, lease_epoch| {
        rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "storage-agent".into(),
            lease_epoch,
            method: method.into(),
            params,
        })
    };
    let lease = call("session.lease.acquire", json!({"role":"controller"}), None);
    let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
    let reject = |method, params: Value| {
        let result = call(method, params.clone(), Some(epoch));
        assert!(host.0.lock().is_empty(), "Host reached: {method} {params}");
        assert_eq!(result["error"]["code"], "INVALID_ARGUMENT", "{result}");
        assert_eq!(result["error"]["retryable"], false);
    };
    for path in [
        "first",
        " first",
        "first ",
        "first/",
        "a//b",
        "a/ /b",
        "a/D:file",
        "a/b\nc",
        "/root",
        ".",
        "a/./b",
        "..",
        "a/../b",
        ".hidden",
        "a/.private/b",
        "a\\b",
        "C:/file",
        "D:file",
        "a\0b",
        "a/b/c/d/e/f/g",
    ] {
        reject(
            "storage.export",
            json!({"destDir":"out","paths":["first",path]}),
        );
    }
    reject("storage.export", json!({"destDir":" ", "paths":[]}));
    reject(
        "storage.export",
        json!({"dest_dir":"out", "paths":["first",false]}),
    );
    reject("storage.export", json!({"dest_dir":"out", "path":"first"}));
    for app in [
        "",
        " bad",
        "bad id",
        "bad/",
        "a\\b",
        ".app",
        "-app",
        "a\0",
        &"x".repeat(129),
    ] {
        reject("storage.cleanup", json!({"scope":"apps","app":app}));
        reject("storage.cleanup", json!({"scope":"retained","app":app}));
        reject("storage.uninstall", json!({"app":app,"level":"delete"}));
    }
    for params in [
        json!({"scope":"other"}),
        json!({"scope":"system","app":"a"}),
        json!({"scope":"retained"}),
        json!({"app":"a"}),
    ] {
        reject("storage.cleanup", params);
    }
    for params in [
        json!({"app":"books"}),
        json!({"scope":"apps"}),
        json!({"paths":[]}),
        json!({"leaseEpoch":epoch,"app":"books"}),
        json!({"leaseEpoch":"invalid"}),
        json!([]),
    ] {
        reject("storage.usage", params.clone());
        reject("storage.sync", params);
    }
    let accept = |method, params, expected: Value| {
        let result = call(method, params, Some(epoch));
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(std::mem::take(&mut *host.0.lock()), [expected]);
    };
    let id = "A1._-".to_owned() + &"a".repeat(123);
    for params in [Value::Null, json!({}), json!({"leaseEpoch":epoch})] {
        accept("storage.usage", params, json!(["usage"]));
    }
    accept(
        "storage.cleanup",
        json!({}),
        json!(["cleanup", "all_caches", null]),
    );
    for scope in [
        "system",
        "system_caches",
        "all_caches",
        "caches",
        "apps",
        "app_caches",
    ] {
        accept(
            "storage.cleanup",
            json!({"scope":scope,"app":null}),
            json!(["cleanup", scope, null]),
        );
    }
    for scope in ["apps", "app_caches", "retained", "retained_app_sandbox"] {
        accept(
            "storage.cleanup",
            json!({"scope":scope,"app":id}),
            json!(["cleanup", scope, id]),
        );
    }
    accept(
        "storage.export",
        json!({"destDir":"out"}),
        json!(["export", "out", null]),
    );
    for paths in [
        Value::Null,
        json!([]),
        json!(["z/文 件.txt", "a/b/c/d/e/f"]),
    ] {
        accept(
            "storage.export",
            json!({"dest_dir":"/tmp/out","paths":paths}),
            json!(["export", "/tmp/out", paths]),
        );
    }
    accept(
        "storage.uninstall",
        json!({"app":"books"}),
        json!(["uninstall", "books", "retain"]),
    );
    for level in [
        "retain",
        "retain_app_data",
        "retain-app-data",
        "delete_app_data",
        "delete-app-data",
        "delete",
    ] {
        accept(
            "storage.uninstall",
            json!({"app":id,"level":level}),
            json!(["uninstall", id, level]),
        );
    }
}
