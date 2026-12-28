use cavetto_capability_gateway::{
    CapabilityBackend, CapabilitySupport, DynamicPermissionEngine, GrantScope, LinuxHostBackend,
    MacosHostBackend, PermissionError, PermissionState, TargetProfileHostBackend,
    WindowsHostBackend,
};
use cavetto_evidence_store::ExecutionContext;
use cavetto_platform_core::{
    AvailabilityState, DeploymentReadiness, DomainResolution, SupportState,
};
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
fn profile_health_reports_the_real_host_without_inventing_a_device_or_renderer() {
    let dir = TempDir::new().unwrap();
    for (target, implementation) in [
        ("ios", "ios-host-process"),
        ("android", "android-host-process"),
        ("web", "web-preview-host-process"),
    ] {
        let engine = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let backend = TargetProfileHostBackend::for_target(target, dir.path().join(target), engine)
            .unwrap();
        let health = backend.probe_all().into_iter().find(|(d, _)| d.id == "os.health").unwrap();
        assert_eq!(health.1, CapabilitySupport::Supported { backend: implementation.into() });
        let payload = backend.invoke(&test_ctx(target), "os.health", "probe", &json!({})).unwrap();
        assert_eq!(payload["platform"], target);
        assert_eq!(payload["host_platform"], std::env::consts::OS);
        assert_eq!(payload["host_arch"], std::env::consts::ARCH);
        if target == std::env::consts::OS {
            assert_eq!(payload["arch"], std::env::consts::ARCH);
        } else {
            assert_eq!(payload.get("arch"), Some(&serde_json::Value::Null));
        }
        let snapshot = backend.environment().snapshot("os.health").unwrap();
        assert_eq!(snapshot.payload, payload);
        assert_eq!(snapshot.provenance.source_api, implementation);
        assert!(snapshot.provenance.api_version.is_none());
    }
}

#[test]
fn a_misspelled_profile_cannot_create_a_web_store() {
    let dir = TempDir::new().unwrap();
    let engine = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
    let root = dir.path().join("never-created");
    let target = TargetProfileHostBackend::for_target("andriod", root.clone(), engine);
    assert!(target.is_err());
    assert!(!root.exists());
}

#[test]
fn six_target_domain_providers_compose_permissions_and_preserve_honest_support() {
    let dir = TempDir::new().unwrap();
    for expected_name in ["linux", "macos", "windows", "ios", "android", "web"] {
        // Each host owns its registry. Sharing one engine would let the last
        // profile silently replace the other five hosts' probe results.
        let engine = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let storage = dir.path().join(expected_name);
        let backend: Box<dyn CapabilityBackend> = match expected_name {
            "linux" => Box::new(LinuxHostBackend::new(storage.clone(), engine.clone()).unwrap()),
            "macos" => Box::new(MacosHostBackend::new(storage.clone(), engine.clone()).unwrap()),
            "windows" => {
                Box::new(WindowsHostBackend::new(storage.clone(), engine.clone()).unwrap())
            }
            target => Box::new(
                TargetProfileHostBackend::for_target(target, storage.clone(), engine.clone())
                    .unwrap(),
            ),
        };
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

        // A bridge or another platform profile cannot borrow this desktop's chooser.
        let dialog = backend.file_dialog_report();
        assert_eq!(dialog.deployment, DeploymentReadiness::Unknown);
        let native_dialog = expected_name == std::env::consts::OS
            && (matches!(expected_name, "windows" | "macos")
                || (expected_name == "linux" && cfg!(feature = "linux-file-portal")));
        if native_dialog {
            assert!(matches!(dialog.support, SupportState::Supported { .. }));
            for availability in [&dialog.select_file, &dialog.open_folder] {
                assert!(matches!(
                    availability,
                    AvailabilityState::Available | AvailabilityState::TemporarilyUnavailable { .. }
                ));
            }
        } else {
            assert!(matches!(dialog.support, SupportState::Unsupported { .. }));
            assert!(matches!(dialog.select_file, AvailabilityState::Unavailable { .. }));
            assert!(matches!(dialog.open_folder, AvailabilityState::Unavailable { .. }));
        }
        let picker = reports.iter().find(|r| r.feature == "file.picker");
        if matches!(expected_name, "linux" | "windows" | "macos") {
            let support = &picker.expect("host selection provider").support;
            if expected_name == "linux" || expected_name == std::env::consts::OS {
                assert!(matches!(support, SupportState::Supported { implementation, .. }
                    if implementation == &format!("{expected_name}-host-confirmed-selection")));
            } else {
                assert!(matches!(support, SupportState::Unsupported { .. }));
            }
        } else {
            assert!(picker.is_none());
        }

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

        let cap = "credentials.secure";
        let (descriptor, support) = probed.iter().find(|(d, _)| d.id == cap).unwrap();
        assert!(descriptor.requires_permission);
        assert!(matches!(support, CapabilitySupport::Unsupported { .. }));
        let report = reports.iter().find(|r| r.feature == cap).unwrap();
        assert!(matches!(report.support, SupportState::Unsupported { .. }));
        assert!(matches!(
            report.availability,
            AvailabilityState::Unavailable { .. }
        ));
        assert!(matches!(
            report.deployment,
            DeploymentReadiness::RestrictedByPolicy { .. }
        ));
        assert!(matches!(
            backend.registry().unwrap().resolve_feature(cap, cap),
            DomainResolution::Unavailable { .. }
        ));
        for scope in [
            GrantScope::AllowOnce,
            GrantScope::Session,
            GrantScope::Persistent,
        ] {
            assert!(matches!(
                engine.grant(&ctx, cap, scope),
                Err(PermissionError::UnsupportedCapability { .. })
            ));
        }
        assert!(matches!(
            engine.register_handle(cap, "gen-1", "vault"),
            Err(PermissionError::UnsupportedCapability { .. })
        ));
        assert!(matches!(
            engine.register_session_handle(cap, "gen-1", "vault", Arc::new(|| {})),
            Err(PermissionError::UnsupportedCapability { .. })
        ));
        for action in ["get", "set", "delete"] {
            let error = backend
                .invoke(
                    &ctx,
                    cap,
                    action,
                    &json!({"key":"k", "value":"test-only-marker"}),
                )
                .unwrap_err();
            assert!(
                error.contains("UNSUPPORTED_CAPABILITY"),
                "{expected_name}: {error}"
            );
            assert!(!error.contains("test-only-marker"));
        }
        assert!(engine.pending_prompts().is_empty());
        assert_eq!(
            engine.evaluate(&ctx, cap, None, None, true).state,
            PermissionState::Unsupported
        );
        assert!(!storage.join(".secure_credentials.json").exists());
        assert!(!storage.join(".keychain_scoped.json").exists());
        assert!(!storage.join(".dpapi_scoped.json").exists());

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

    // Preserve a complete positive permission, invocation and revocation
    // cycle using an explicitly supported host operation.
    let engine = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
    let backend = LinuxHostBackend::new(dir.path().join("grant"), engine.clone()).unwrap();
    let ctx = test_ctx("grant-cycle");
    let cap = "file.picker";
    let routes = backend.file_dialog_report();
    let selection = json!({"picked_path":dir.path().join("selected.txt")});
    engine.grant(&ctx, cap, GrantScope::Session).unwrap();
    assert_eq!(
        backend.invoke(&ctx, cap, "select", &selection).unwrap()["selected"],
        selection["picked_path"]
    );
    engine
        .deny_or_revoke(&ctx, cap, true, "os revoke test")
        .unwrap();
    assert_eq!(
        engine.evaluate(&ctx, cap, None, None, false).state,
        PermissionState::Revoked
    );
    assert!(backend.invoke(&ctx, cap, "select", &selection).is_err());
    assert_eq!(backend.file_dialog_report(), routes);
}

#[cfg(all(target_os = "linux", feature = "linux-file-portal"))]
#[test]
fn linux_chooser_distinguishes_preconnected_and_named_displays() {
    use cavetto_capability_gateway::FileDialog;
    use std::{env, process::Command};

    const CASE: &str = "CAVETTO_TEST_DIALOG_ROUTE";
    if let Ok(route) = env::var(CASE) {
        let expected = match route.as_str() {
            "chooser" => (true, false),
            "desktop" => (true, true),
            "none" => (false, false),
            _ => panic!("unknown dialog route"),
        };
        let support = FileDialog::system_support();
        assert_eq!((support.select_file, support.open_folder), expected);
        assert_eq!(FileDialog::can_select_for_installation(), expected.0);
        return;
    }

    // Each probe gets a fresh process. No live display, descriptor or bus
    // is needed to query configuration, and other tests keep their environment.
    let root = TempDir::new().unwrap();
    let absent_bus = format!("unix:path={}/unused", root.path().display());
    let probe = |key: &str, value: &str, bus: bool, expected: &str| {
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "linux_chooser_distinguishes_preconnected_and_named_displays",
            ])
            .env_clear()
            .env(CASE, expected)
            .env(key, value);
        if bus {
            command.env("DBUS_SESSION_BUS_ADDRESS", &absent_bus);
        }
        let output = command.output().unwrap();
        let log = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && log.contains("1 passed"),
            "{key}={value:?}, bus={bus}: {log}{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    probe("WAYLAND_SOCKET", "7", true, "chooser");
    probe("WAYLAND_SOCKET", "7", false, "none");
    for fd in ["", "-1", "+3", "2 ", "3.0", "2147483648"] {
        probe("WAYLAND_SOCKET", fd, true, "none");
    }
    probe("DISPLAY", ":1", true, "desktop");
    probe("WAYLAND_DISPLAY", "wayland-test", true, "desktop");
}
