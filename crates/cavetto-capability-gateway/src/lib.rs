//! Spec: docs/specs/capability-and-platform.md (CON-APP-GATEWAY, CON-NETWORK-GATEWAY, CON-PLATFORM-CORE, CTR-PLATFORM-NATIVE-API, CTR-NETWORK-GATEWAY)
mod clipboard;
mod credential_vault;
pub use credential_vault::CredentialVault;
mod persistence;
mod app_gateway;
mod installed_access;
pub use installed_access::{AccessChange, AccessOrigin, InstalledAccess};
pub use app_gateway::confirmed_read::transfer::{
    ConfirmedHttpCreate, ConfirmedHttpReadback, ConfirmedTransferError, HttpCreateReview,
    HttpReadbackReview, CAP_HTTP_CREATE_REVIEW,
};
pub use app_gateway::confirmed_read::{
    ConfirmedHttpRead, ConfirmedReadError, HeldHttpResponse, HttpReadReview, HttpSiteReview,
};
pub use app_gateway::{AppGateway, FileLock};

#[cfg(any(target_os = "ios", all(test, target_os = "linux")))]
mod ios_selection;
#[cfg(target_os = "ios")]
pub use ios_selection::CoordinatedSelection;

mod file_dialog;
pub use file_dialog::{
    FileDialog, FileDialogReport, FileDialogResult, FileDialogSupport, InstallationFile,
    SelectedFileRead, WebSelection,
};

pub mod linux_host;
pub mod native_hosts;
pub mod network;
pub mod permission;
pub mod providers;

pub use linux_host::{CapabilityBackend, LinuxHostBackend};
pub use native_hosts::{
    MacosHostBackend,
    TargetProfileHostBackend,
    WindowsHostBackend,
    default_host_backend,
};
pub use network::{CAP_NET_HTTP, HttpRequestSpec, HttpResponseData, NetworkGateway};
pub use permission::{
    AppLifecyclePhase,
    CapabilityDescriptor,
    CapabilitySupport,
    DynamicPermissionEngine,
    GrantScope,
    PendingPrompt,
    PermissionDecision,
    PermissionError,
    PermissionState,
    ResourceHandleEntry,
    StoredGrant,
};
pub use providers::{ComposedHostBackend, DomainCapabilityProvider};

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_evidence_store::{ExecutionContext, SqliteEvidenceStore};
    use serde_json::json;
    use std::sync::Arc;
    use tempfile::TempDir;

    fn ctx() -> ExecutionContext {
        ExecutionContext {
            runtime_process_instance_id: "proc-cap-1".into(),
            session_id: "sess-cap-1".into(),
            generation_id: "gen-1".into(),
            operation_id: Some("op-cap-1".into()),
            scenario_run_id: None,
            trace_id: "trace-cap-1".into(),
            current_span_id: Some("span-cap-1".into()),
        }
    }

    #[test]
    fn network_revocation_interrupts_a_live_read_and_rejects_reentry() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let c = ctx();
        let permissions = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let mut gateway = NetworkGateway::new(permissions.clone(), None).unwrap();
        let spec: HttpRequestSpec = serde_json::from_value(json!({
            "url":format!("http://{}/resource",listener.local_addr().unwrap()),
            "method":"GET", "allow_loopback_for_test":true, "max_bytes":3
        })).unwrap();
        let grant = || permissions.grant(&c, CAP_NET_HTTP, GrantScope::HostLocked {
            hosts: vec!["127.0.0.1".into()],
        }).unwrap();
        grant();
        // A client-provided flag cannot relax the address policy.
        assert!(gateway.execute(&c, spec.clone()).unwrap_err().contains("restricted"));
        gateway.test_loopback = true;
        let exchange = |spec: &HttpRequestSpec, response: &[u8], interrupt: &dyn Fn()| {
            std::thread::scope(|scope| {
                let request = scope.spawn(|| gateway.execute(&c, spec.clone()));
                let until = std::time::Instant::now() + Duration::from_secs(5);
                let mut stream = loop {
                    if let Ok((stream, _)) = listener.accept() { break stream; }
                    assert!(std::time::Instant::now() < until && !request.is_finished());
                    std::thread::sleep(Duration::from_millis(5));
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    headers.push(byte[0]);
                }
                if let Some(expected) = &spec.body {
                    let mut body = vec![0; expected.len()];
                    stream.read_exact(&mut body).unwrap();
                    assert_eq!(body, expected.as_bytes());
                }
                stream.write_all(response).unwrap();
                interrupt();
                let result = request.join().unwrap();
                match stream.read(&mut [0]) {
                    Ok(0) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
                    other => panic!("expected transport shutdown, got {other:?}"),
                }
                result
            })
        };
        let complete = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello";
        let open = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nh";
        let reply = exchange(&spec, complete, &|| {}).unwrap();
        assert_eq!(reply.body, "hel");
        assert!(reply.truncated);
        assert_eq!(reply.bytes_read, 3);
        // Preserve the byte limit and the existing replacement character
        // semantics when the cutoff splits a multibyte character.
        let post = HttpRequestSpec {
            method: "POST".into(),
            body: Some("payload".into()),
            ..spec.clone()
        };
        let response = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\na界";
        let split = exchange(&post, response.as_bytes(), &|| {}).unwrap();
        assert_eq!(split.body, "a\u{fffd}");
        assert_eq!(split.bytes_read, 3);
        assert!(split.truncated);
        let revoked = exchange(&spec, open, &|| {
            permissions.deny_or_revoke(&c, CAP_NET_HTTP, true, "withdrawn").unwrap();
        });
        assert_eq!(revoked.unwrap_err(), "network request cancelled");
        assert!(gateway.execute(&c, spec.clone()).unwrap_err().contains("denied"));
        grant();
        let retired = exchange(&spec, open, &|| {
            assert_eq!(permissions.teardown_generation(&c.generation_id), 1);
        });
        assert_eq!(retired.unwrap_err(), "network request cancelled");
        assert_eq!(permissions.teardown_generation(&c.generation_id), 0);
    }

    #[test]
    fn foreign_generation_cannot_resolve_or_consume_pending_prompt() {
        let dir = TempDir::new().unwrap();
        let engine = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let backend = LinuxHostBackend::new(dir.path().join("app"), engine.clone()).unwrap();
        let c = ctx();
        assert!(backend
            .invoke(&c, "clipboard", "write", &json!({"text": "hi"}))
            .is_err());
        let pending = engine.pending_prompts();
        assert_eq!(pending.len(), 1);
        let pid = pending[0].prompt_id.clone();
        let cap = pending[0].capability_id.clone();
        let other = ExecutionContext {
            generation_id: "gen-2".into(),
            ..ctx()
        };
        assert!(matches!(
            engine.resolve_prompt(&other, &pid, true, GrantScope::AllowOnce),
            Err(PermissionError::PromptNotFound { .. })
        ));
        assert!(engine.pending_prompts().iter().any(|p| p.prompt_id == pid));
        assert!(matches!(
            engine.resolve_prompt(&other, &pid, false, GrantScope::AllowOnce),
            Err(PermissionError::PromptNotFound { .. })
        ));
        assert!(engine.pending_prompts().iter().any(|p| p.prompt_id == pid));
        let same_generation = ExecutionContext {
            operation_id: Some("op-cap-2".into()),
            trace_id: "trace-cap-2".into(),
            ..ctx()
        };
        engine
            .resolve_prompt(&same_generation, &pid, true, GrantScope::AllowOnce)
            .unwrap();
        assert!(matches!(
            engine.resolve_prompt(&same_generation, &pid, true, GrantScope::AllowOnce),
            Err(PermissionError::PromptNotFound { .. })
        ));
        let first = engine.evaluate(&same_generation, &cap, None, None, false);
        let second = engine.evaluate(&same_generation, &cap, None, None, false);
        assert!(first.allowed);
        assert!(!second.allowed);
    }

    #[test]
    fn stale_prompt_is_rejected_after_revocation_or_generation_exit() {
        for revoke in [true, false] {
            let engine = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
            let dir = TempDir::new().unwrap();
            let _backend = LinuxHostBackend::new(dir.path().join("app"), engine.clone()).unwrap();
            let c = ctx();
            let d = engine.evaluate(&c, "clipboard", None, None, true);
            assert!(!d.allowed);
            let pid = d.prompt_id.expect("pending clipboard decision");
            if revoke {
                engine
                    .deny_or_revoke(&c, "clipboard", false, "manual revoke")
                    .unwrap();
            } else {
                assert_eq!(engine.teardown_generation(&c.generation_id), 0);
            }
            assert!(matches!(
                engine.resolve_prompt(&c, &pid, true, GrantScope::AllowOnce),
                Err(PermissionError::PromptNotFound { .. })
            ));
            assert!(engine.pending_prompts().is_empty());
            if revoke {
                let d = engine.evaluate(&c, "clipboard", None, None, false);
                assert!(!d.allowed);
                assert_eq!(d.state, PermissionState::Denied);
            }
        }
    }

    #[test]
    fn denying_one_of_two_queued_requests_invalidates_both() {
        let dir = TempDir::new().unwrap();
        let engine = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let backend = LinuxHostBackend::new(dir.path().join("app"), engine.clone()).unwrap();
        let c = ctx();
        assert!(backend
            .invoke(&c, "clipboard", "write", &json!({"text":"a"}))
            .is_err());
        assert!(backend
            .invoke(&c, "clipboard", "write", &json!({"text":"b"}))
            .is_err());
        let pending = engine.pending_prompts();
        assert_eq!(pending.len(), 2);
        let (denied_id, other_id) = (pending[0].prompt_id.clone(), pending[1].prompt_id.clone());
        engine
            .resolve_prompt(&c, &denied_id, false, GrantScope::AllowOnce)
            .unwrap();
        assert!(matches!(
            engine.resolve_prompt(&c, &other_id, true, GrantScope::AllowOnce),
            Err(PermissionError::PromptNotFound { .. })
        ));
        assert!(engine.pending_prompts().is_empty());
        let d = engine.evaluate(&c, "clipboard", None, None, false);
        assert!(!d.allowed);
        assert_eq!(d.state, PermissionState::Denied);
    }

    #[test]
    fn default_deny_prompt_persistence_revoke_and_lifecycle_cleanup() {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(
            SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts"))
                .unwrap(),
        );
        let grants_path = dir.path().join("grants.json");
        let engine = Arc::new(DynamicPermissionEngine::new(Some(grants_path.clone()), Some(store.clone())).unwrap());
        let backend = LinuxHostBackend::new(dir.path().join("app"), engine.clone()).unwrap();
        let c = ctx();

        // Storage.app works without dynamic prompt; clipboard defaults to PromptRequired
        let res = backend
            .invoke(&c, "storage.app", "set", &json!({"key": "theme", "value": "dark"}))
            .unwrap();
        assert_eq!(res["ok"], true);
        assert!(backend.invoke(&c, "clipboard", "write", &json!({"text": "hi"})).is_err());

        let prompts = engine.pending_prompts();
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0].capability_id, "clipboard");

        // Grant persistently and test across a reloaded PermissionEngine instance
        engine
            .resolve_prompt(&c, &prompts[0].prompt_id, true, GrantScope::Persistent)
            .unwrap();
        let h = engine.register_handle("clipboard", "gen-1", "stream").unwrap();
        assert!(engine.is_handle_active(&h));

        let engine2 = Arc::new(DynamicPermissionEngine::new(Some(grants_path), Some(store.clone())).unwrap());
        let _backend2 = LinuxHostBackend::new(dir.path().join("app"), engine2.clone()).unwrap();
        // Verify the restored grant without reading a developer's system clipboard.
        assert!(engine2.evaluate(&c, "clipboard", None, None, false).allowed);

        // OS revocation sync terminates active handle immediately
        engine.deny_or_revoke(&c, "clipboard", true, "os permission revoked").unwrap();
        assert!(!engine.is_handle_active(&h));

        // AppLifecyclePhase transition deactivates handles cleanly
        engine.grant(&c, "file.picker", GrantScope::Session).unwrap();
        let h2 = engine.register_handle("file.picker", "gen-1", "session").unwrap();
        assert_eq!(engine.set_lifecycle_phase(AppLifecyclePhase::Background), 1);
        assert!(!engine.is_handle_active(&h2));

        // Headless Linux VM honestly reports absent hardware as Unsupported
        let hardware_eval = engine.evaluate(&c, "media.camera", None, None, true);
        assert!(!hardware_eval.allowed);
        assert_eq!(hardware_eval.state, PermissionState::Unsupported);
    }

    #[test]
    fn network_gateway_enforces_ssrf_and_host_locked_scopes() {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(
            SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts"))
                .unwrap(),
        );
        let engine = Arc::new(DynamicPermissionEngine::new(None, Some(store)).unwrap());
        let gw = NetworkGateway::new(engine.clone(), None).unwrap();
        let c = ctx();

        // Loopback SSRF blocked even before permission check
        let ssrf = gw.execute(
            &c,
            HttpRequestSpec {
                method: "GET".into(),
                url: "http://127.0.0.1:8787/control".into(),
                headers: vec![],
                body: None,
                timeout_ms: 1000,
                max_bytes: 1024,
                max_redirects: 2,
            },
        );
        assert!(ssrf.is_err());

        // Host-locked scope allows only api.example.com, denies other.example.com
        engine
            .grant(
                &c,
                CAP_NET_HTTP,
                GrantScope::HostLocked {
                    hosts: vec!["api.example.com".into()],
                },
            )
            .unwrap();
        assert!(engine.evaluate(&c, CAP_NET_HTTP, Some("api.example.com"), None, false).allowed);
        assert!(!engine.evaluate(&c, CAP_NET_HTTP, Some("evil.example.com"), None, false).allowed);
    }

    #[test]
    fn cross_platform_capability_backends_preserve_host_semantics_and_honest_unsupported() {
        let dir = TempDir::new().unwrap();
        let c = ctx();

        let mac_perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let mac = MacosHostBackend::new(dir.path().join("mac"), mac_perms.clone()).unwrap();
        assert_eq!(mac.platform_name(), "macos");
        assert!(mac
            .invoke(&c, "storage.app", "set", &json!({"key": "k", "value": "v"}))
            .is_ok());
        assert_eq!(
            mac_perms.evaluate(&c, "device.nfc", None, None, true).state,
            PermissionState::Unsupported
        );

        let win_perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let win = WindowsHostBackend::new(dir.path().join("win"), win_perms.clone()).unwrap();
        assert_eq!(win.platform_name(), "windows");
        assert!(win.invoke(&c, "os.health", "probe", &json!({})).is_ok());
        assert_eq!(
            win_perms.evaluate(&c, "media.camera", None, None, true).state,
            PermissionState::Unsupported
        );

        for target in ["ios", "android", "web"] {
            let perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
            let be = TargetProfileHostBackend::for_target(target, dir.path().join(target), perms.clone())
                .unwrap();
            assert_eq!(be.platform_name(), target);
            assert!(be.invoke(&c, "os.health", "probe", &json!({})).is_ok());
            assert_eq!(
                perms.evaluate(&c, "media.camera", None, None, true).state,
                PermissionState::Unsupported
            );
        }

        let def_perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let def = default_host_backend(dir.path().join("default"), def_perms).unwrap();
        assert_eq!(def.platform_name(), std::env::consts::OS);
    }

    #[test]
    fn platform_core_composition_environment_and_os_revocation_sync() {
        use cavetto_platform_core::{
            AuthorizationState, DeploymentReadiness, DomainResolution, ObservationFreshness,
            ObservationProvenance, OsAuthorizationObservation,
        };

        let dir = TempDir::new().unwrap();
        let c = ctx();
        let perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let linux = LinuxHostBackend::new(dir.path().join("linux"), perms.clone()).unwrap();

        assert_eq!(
            linux.registry().resolve_feature("os.health", "os.health"),
            DomainResolution::Selected {
                provider_id: "linux.os.health".into(),
                implementation: "linux-proc-sys".into(),
            }
        );
        assert!(linux.runtime_reports().len() >= 10);

        // Invoking os.health commits an EnvironmentService snapshot atomically
        assert!(linux.environment().snapshot("os.health").is_none());
        let health = linux.invoke(&c, "os.health", "probe", &json!({})).unwrap();
        assert_eq!(health["platform"], "linux");
        let snap = linux.environment().snapshot("os.health").unwrap();
        assert_eq!(snap.domain_revision, 1);
        assert_eq!(snap.provenance.freshness, ObservationFreshness::Current);

        // Grant capability, open handle, then propagate OS-level revocation observation
        perms.grant(&c, "clipboard", GrantScope::Session).unwrap();
        let handle = perms.register_handle("clipboard", "gen-1", "stream").unwrap();
        assert!(perms.is_handle_active(&handle));

        perms
            .sync_os_observation(
                &c,
                &OsAuthorizationObservation {
                    capability_id: "clipboard".into(),
                    os_state: AuthorizationState::Revoked,
                    deployment: DeploymentReadiness::Ready,
                    provenance: ObservationProvenance::never_observed(
                        "linux.permission.host_policy",
                        "portal",
                    ),
                },
            )
            .unwrap();
        assert!(!perms.is_handle_active(&handle));
    }

    #[test]
    fn decomposed_non_linux_hosts_expose_providers_environment_and_os_readiness() {
        use cavetto_platform_core::{AuthorizationState, DeploymentReadiness, DomainResolution};

        let dir = TempDir::new().unwrap();
        let c = ctx();

        let mac_perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let mac = MacosHostBackend::new(dir.path().join("mac2"), mac_perms).unwrap();
        assert_eq!(mac.runtime_reports().len(), 13);
        assert_eq!(
            mac.registry().resolve_feature("os.health", "os.health"),
            DomainResolution::Selected {
                provider_id: "macos.os.health".into(),
                implementation: "macos-host-sw-vers".into(),
            }
        );
        let mac_health = mac.invoke(&c, "os.health", "probe", &json!({})).unwrap();
        let mac_sample = mac.environment().snapshot("os.health").unwrap();
        assert_eq!(mac_sample.domain_revision, 1);
        assert_eq!(mac_sample.provenance.source_api, "macos-host-sw-vers");
        assert_eq!(mac_sample.payload, mac_health);
        if !cfg!(target_os = "macos") {
            assert!(mac_health["product_version"].is_null() && mac_health["arch"].is_null());
        }

        let win_perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let win = WindowsHostBackend::new(dir.path().join("win2"), win_perms).unwrap();
        assert_eq!(win.runtime_reports().len(), 13);
        let win_health = win.invoke(&c, "os.health", "probe", &json!({})).unwrap();
        let win_sample = win.environment().snapshot("os.health").unwrap();
        assert_eq!(win_sample.domain_revision, 1);
        assert_eq!(win_sample.provenance.source_api, "windows-host-session");
        assert_eq!(win_sample.payload, win_health);
        if !cfg!(target_os = "windows") {
            assert!(win_health["session_name"].is_null() && win_health["arch"].is_null());
        }

        let ios_perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let ios = TargetProfileHostBackend::for_target("ios", dir.path().join("ios2"), ios_perms).unwrap();
        let ios_obs = ios.sync_os_permissions(&c, "device.nfc").unwrap();
        assert_eq!(ios_obs.os_state, AuthorizationState::Restricted);
        assert!(matches!(
            ios_obs.deployment,
            DeploymentReadiness::MissingDeclaration { .. }
        ));

        let android_perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let android =
            TargetProfileHostBackend::for_target("android", dir.path().join("and2"), android_perms).unwrap();
        let and_obs = android.sync_os_permissions(&c, "media.camera").unwrap();
        assert_eq!(and_obs.os_state, AuthorizationState::PromptRequired);
        assert!(matches!(
            and_obs.deployment,
            DeploymentReadiness::MissingDeclaration { .. }
        ));

        let web_perms = Arc::new(DynamicPermissionEngine::new(None, None).unwrap());
        let web = TargetProfileHostBackend::for_target("web", dir.path().join("web2"), web_perms).unwrap();
        let web_obs = web.sync_os_permissions(&c, "device.nfc").unwrap();
        assert!(matches!(
            web_obs.deployment,
            DeploymentReadiness::RestrictedByPolicy { .. }
        ));
    }
}

#[cfg(target_os = "android")]
pub use file_dialog::android as android_file_dialog;
#[cfg(test)]
mod upgrade_consent_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reset_persistence_failure_keeps_the_complete_previous_decision_set() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grants.json");
        let engine = DynamicPermissionEngine::new(Some(path.clone()), None).unwrap();
        let ctx = cavetto_evidence_store::ExecutionContext {
            runtime_process_instance_id: "synthetic".into(),
            session_id: "synthetic".into(),
            generation_id: "synthetic".into(),
            operation_id: None,
            scenario_run_id: None,
            trace_id: "synthetic".into(),
            current_span_id: None,
        };
        for id in ["notifications", "clipboard"] {
            engine.register_capability(
                CapabilityDescriptor {
                    id: id.into(),
                    category: "test".into(),
                    requires_permission: true,
                    description: "synthetic consent".into(),
                },
                CapabilitySupport::Supported {
                    backend: "synthetic".into(),
                },
            );
            engine.grant(&ctx, id, GrantScope::Persistent).unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let saved = dir.path().join("saved-grants.json");
        std::fs::rename(&path, &saved).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(engine
            .reset_installation_decisions(&ctx, &["notifications".into(), "clipboard".into()])
            .is_err());
        assert!(engine
            .list_capabilities()
            .iter()
            .all(|(_, _, state)| *state == PermissionState::Granted));
        assert_eq!(std::fs::read(&saved).unwrap(), before);
        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&saved, &path).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap(),
            serde_json::from_slice::<serde_json::Value>(&before).unwrap()
        );
        engine
            .reset_installation_decisions(&ctx, &["notifications".into(), "clipboard".into()])
            .unwrap();
        assert!(engine
            .list_capabilities()
            .iter()
            .all(|(_, _, state)| *state == PermissionState::Denied));
        let stored: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["grants"]["notifications"]["state"], json!("denied"));
        assert_eq!(stored["grants"]["clipboard"]["state"], json!("denied"));
    }
}
