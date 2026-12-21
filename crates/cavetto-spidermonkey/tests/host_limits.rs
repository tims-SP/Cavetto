//! The application gateway cannot write another installation's host policy.
use cavetto_spidermonkey::{Bundle, Runtime};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;

#[test]
fn application_cannot_reconfigure_peer_limits() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(root.path().into(), Duration::from_secs(3))?;
    let source = r#"
        globalThis.__cavettoReceive = action => JSON.stringify(
            __cavettoCapabilityCall("runtime", action, JSON.stringify({
                app: "test", installation: "peer", turn_ms: 1, gc_heap_bytes: 1
            }))
        );
    "#;
    let bundle = |installation: &str| {
        Bundle::from_trusted_manifest(
            &json!({
                "artifact_id": "test",
                "installation": installation,
                "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
            })
            .to_string(),
            source.into(),
        )
    };
    let peer = bundle("peer")?;
    let budget = Duration::from_millis(500);
    runtime.set_app_turn_budget(&peer, budget)?;
    runtime.set_app_gc_heap_bytes(&peer, 32 << 20)?;
    let target = runtime.activate(peer.clone(), &[])?;
    let caller = runtime.activate(bundle("caller")?, &[])?;
    for action in [
        "set_app_turn_budget",
        "set_app_gc_heap_bytes",
        "set_app_worker_limits",
    ] {
        assert_eq!(runtime.message(caller, &json!(action))?["status"], "denied");
    }
    assert_eq!(runtime.app_turn_budget(target)?, budget);
    let next = runtime.reload(target, peer, &[])?;
    assert_eq!(runtime.subject(next)?.installation(), "peer");
    assert_eq!(runtime.app_turn_budget(next)?, budget);
    assert_eq!(runtime.app_turn_budget(caller)?, Duration::from_secs(3));
    Ok(())
}
