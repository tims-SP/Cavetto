//! Spec: docs/specs/dev-runtime-control-plane.md. A Host error can also be
//! INVALID_ARGUMENT, so observe admission independently of the response code.
use super::*;

#[derive(Default)]
struct StorageHost(Mutex<Vec<Value>>, Option<&'static str>);

impl StorageHost {
    fn mutation(&self, call: Value) -> Result<Value, String> {
        self.0.lock().push(call);
        match self.1 {
            Some(message) => Err(message.into()),
            None => Ok(Value::Null),
        }
    }
}

impl HostDriver for StorageHost {
    fn storage_usage(&self) -> Result<Value, String> {
        self.0.lock().push(json!(["usage"]));
        Ok(Value::Null)
    }

    fn storage_cleanup(&self, scope: &str, app: Option<&str>) -> Result<Value, String> {
        self.mutation(json!(["cleanup", scope, app]))
    }

    fn storage_export_home(&self, dest: &str, paths: Option<&[String]>) -> Result<Value, String> {
        self.mutation(json!(["export", dest, paths]))
    }

    fn storage_uninstall(&self, app: &str, level: &str) -> Result<Value, String> {
        self.mutation(json!(["uninstall", app, level]))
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
        "../outside",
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
    for params in [
        json!({"paths":["first"]}),
        json!({"dest_dir":null}),
        json!({"destDir":false}),
        json!({"destDir":"out","dest_dir":"other"}),
        json!({"dest_dir":"out","destDir":"out"}),
    ] {
        reject("storage.export", params);
    }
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

#[test]
fn storage_mutations_preserve_admission_outcomes_and_preview_denials() {
    use cavetto_control::{ControlPrincipal, ControlTarget, LeaseRole};
    use cavetto_scene_mutation::ui_backend::UiInputPermit;

    let observer = ControlPrincipal {
        principal_id: "observer".into(),
        max_role: LeaseRole::Observer,
    };
    for (method, valid, invalid, preview) in [
        (
            "storage.cleanup",
            json!({"scope":"app_caches","app":"synthetic"}),
            json!({"scope":"unknown"}),
            "UNSUPPORTED_CAPABILITY: storage.cleanup requires a Foundation workspace",
        ),
        (
            "storage.uninstall",
            json!({"app":"synthetic","level":"retain"}),
            json!({"app":""}),
            "UNSUPPORTED_CAPABILITY: Web Preview cannot retire individual applications",
        ),
        (
            "storage.export",
            json!({"destDir":"out","paths":["synthetic.txt"]}),
            json!({"destDir":""}),
            "UNSUPPORTED_CAPABILITY: browser sandbox cannot write directly to arbitrary host filesystem destDir",
        ),
    ] {
        for (message, expected) in [
            (preview, "UNSUPPORTED_CAPABILITY"),
            (UiInputPermit::EXPIRED, "HOST_ACTION_EXPIRED"),
            (UiInputPermit::UNKNOWN, "HOST_ACTION_RESULT_UNKNOWN"),
            ("invalid path: HOST_ACTION_RESULT_UNKNOWN", "INVALID_ARGUMENT"),
            ("HOST_ACTION_EXPIRED_EXTRA: invalid", "INVALID_ARGUMENT"),
        ] {
            let host = Arc::new(StorageHost(Mutex::default(), Some(message)));
            let (_dir, rt) = make_runtime_with_host(host.clone());
            let request = |method: &str, params, lease_epoch| RuntimeRequest {
                request_id: String::new(),
                principal_id: "controller".into(),
                lease_epoch,
                method: method.into(),
                params,
            };
            let lease = rt.handle_request(request("session.lease.acquire", json!({}), None));
            let epoch = Some(lease["data"]["lease_epoch"].as_u64().unwrap());
            for params in [valid.clone(), invalid.clone()] {
                let denied = rt.handle_authenticated(&observer, request(method, params, epoch)).unwrap_err();
                assert_eq!(denied["error"]["code"], "PERMISSION_DENIED");
            }
            let bad = rt.handle_request(request(method, invalid.clone(), epoch));
            assert_eq!(bad["error"]["code"], "INVALID_ARGUMENT");
            assert!(host.0.lock().is_empty());

            let result = rt.handle_request(request(method, valid.clone(), epoch));
            assert_eq!(result["ok"], false);
            assert_eq!(result["error"]["code"], expected, "{method}: {message}");
            assert_eq!(result["error"]["message"], message);
            assert_eq!(result["error"]["retryable"], false);
            assert_eq!(host.0.lock().len(), 1, "{method} must not be replayed");
        }
    }
}
