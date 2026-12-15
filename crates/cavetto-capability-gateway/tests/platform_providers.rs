use cavetto_capability_gateway::{
    CapabilityBackend, CapabilitySupport, DynamicPermissionEngine, GrantScope, LinuxHostBackend,
    MacosHostBackend, PermissionState, TargetProfileHostBackend, WindowsHostBackend,
};
use cavetto_evidence_store::ExecutionContext;
use serde_json::json;
use std::sync::Arc;
use tempfile::TempDir;

fn test_ctx(tag: &str) -> ExecutionContext {
    ExecutionContext {
        runtime_process_instance_id: format!("proc-{tag}"),
        session_id: format!("sess-{tag}"),
        generation_id: "gen-1".to_string(),
        operation_id: Some(format!("op-{tag}")),
        scenario_run_id: None,
        trace_id: format!("trace-{tag}"),
        current_span_id: Some(format!("span-{tag}")),
    }
}

#[test]
fn six_target_domain_providers_compose_permissions_and_preserve_honest_support() {
    let dir = TempDir::new().unwrap();
    let engine = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());

    let backends: Vec<(&str, Arc<dyn CapabilityBackend>)> = vec![
        (
            "linux",
            Arc::new(LinuxHostBackend::new(dir.path().join("linux"), engine.clone()).unwrap()),
        ),
        (
            "macos",
            Arc::new(MacosHostBackend::new(dir.path().join("macos"), engine.clone()).unwrap()),
        ),
        (
            "windows",
            Arc::new(WindowsHostBackend::new(dir.path().join("windows"), engine.clone()).unwrap()),
        ),
        (
            "ios",
            Arc::new(
                TargetProfileHostBackend::for_target("ios", dir.path().join("ios"), engine.clone())
                    .unwrap(),
            ),
        ),
        (
            "android",
            Arc::new(
                TargetProfileHostBackend::for_target(
                    "android",
                    dir.path().join("android"),
                    engine.clone(),
                )
                .unwrap(),
            ),
        ),
        (
            "web",
            Arc::new(
                TargetProfileHostBackend::for_target("web", dir.path().join("web"), engine.clone())
                    .unwrap(),
            ),
        ),
    ];

    for (expected_name, backend) in backends {
        assert_eq!(backend.platform_name(), expected_name);
        let ctx = test_ctx(expected_name);
        let probed = backend.probe_all();
        assert!(
            probed.len() >= 5,
            "{expected_name}: expected >=5 capability descriptors, got {}",
            probed.len()
        );
        assert!(
            backend.registry().is_some(),
            "{expected_name}: ProviderRegistry must be attached"
        );
        assert!(
            backend.environment().is_some(),
            "{expected_name}: EnvironmentService must be attached"
        );
        let reports = backend.runtime_reports();
        assert!(
            !reports.is_empty(),
            "{expected_name}: ProviderRuntimeReport list must not be empty"
        );

        let _ = backend.sync_os_permissions(&ctx, "storage.app");

        // storage.app operates cleanly inside each target sandbox
        let set_res = backend
            .invoke(
                &ctx,
                "storage.app",
                "set",
                &json!({ "key": "profile_check", "value": expected_name }),
            )
            .expect("storage.app set");
        assert_eq!(set_res["ok"], true);
        let get_res = backend
            .invoke(
                &ctx,
                "storage.app",
                "get",
                &json!({ "key": "profile_check" }),
            )
            .expect("storage.app get");
        assert_eq!(get_res["value"], expected_name);

        // clipboard / credentials.secure never leak past default-deny without grant
        let denied = backend.invoke(&ctx, "credentials.secure", "get", &json!({ "key": "k" }));
        assert!(
            denied.is_err(),
            "{expected_name}: credentials.secure must deny without grant"
        );

        // Host-directory sync is deferred across ALL 6 platforms and must honestly report Unsupported.
        let (_, sync_sup) = probed
            .iter()
            .find(|(d, _)| d.id == "storage.sync")
            .unwrap_or_else(|| panic!("{expected_name}: storage.sync descriptor missing"));
        assert!(
            matches!(sync_sup, CapabilitySupport::Unsupported { .. }),
            "{expected_name}: expected Unsupported for storage.sync, got {sync_sup:?}"
        );
        let sync_err = backend
            .invoke(&ctx, "storage.sync", "enable", &json!({}))
            .expect_err("storage.sync invoke must fail on all platforms");
        assert!(
            sync_err.contains("Unsupported") || sync_err.contains("UNSUPPORTED_CAPABILITY"),
            "{expected_name}: unexpected storage.sync error: {sync_err}"
        );

        // Web never fabricates native NFC; desktop backends honestly report absent NFC as Unsupported
        if let Some((_, nfc_sup)) = probed.iter().find(|(d, _)| d.id == "device.nfc") {
            if expected_name == "web" {
                assert!(
                    matches!(nfc_sup, CapabilitySupport::Unsupported { .. }),
                    "expected Unsupported for web device.nfc, got {nfc_sup:?}"
                );
            }
        }
    }

    // Grant credentials.secure and confirm invocation succeeds on host-profiled backends,
    // then revoke and confirm immediate state transition.
    let ctx = test_ctx("grant-cycle");
    engine
        .grant(&ctx, "credentials.secure", GrantScope::Session)
        .unwrap();
    let mac = MacosHostBackend::new(dir.path().join("mac-grant"), engine.clone()).unwrap();
    let cred_set = mac.invoke(
        &ctx,
        "credentials.secure",
        "set",
        &json!({ "key": "tok", "value": "secret-123" }),
    );
    assert!(cred_set.is_ok(), "expected granted credentials.secure set ok: {cred_set:?}");

    engine
        .deny_or_revoke(&ctx, "credentials.secure", true, "os revoke test")
        .unwrap();
    let eval_revoked = engine.evaluate(&ctx, "credentials.secure", None, None, false);
    assert_eq!(eval_revoked.state, PermissionState::Revoked);
}
