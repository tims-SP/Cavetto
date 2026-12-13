use cavetto_spidermonkey::{Bundle, Core, HostAccess};
use cavetto_scene_mutation::contract::HostEvent;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;

fn bundle(id: &str, source: &str) -> Bundle {
    let manifest = json!({
        "artifact_id": id,
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap()
}

#[test]
fn rejects_changed_bytes_before_execution() {
    let manifest = json!({
        "artifact_id": "app",
        "artifact_digest": format!("{:x}", Sha256::digest(b"original")),
    });
    assert!(Bundle::from_trusted_manifest(&manifest.to_string(), "changed".into()).is_err());
}

const APP: &str = r#"
if (globalThis.privateState !== undefined) throw Error("shared global");
globalThis.privateState = 0;
const allowed = __cavettoCapabilityCall("os.health", "probe", { caller: "other-app" });
if (__cavettoCapabilityCall("file.picker", "pick", { picked_path: "/tmp" }).status !== "denied")
    throw Error("unauthorized capability");
const label = allowed.platform || allowed.status;
cavettoEmit(JSON.stringify([
    ["create", 1, "fragment", "", ""],
    ["create", 2, "text", "", label],
    ["insert", 1, 2, null],
    ["event", 2, "click", true]
]));
globalThis.__cavettoDispatchEvent = ([ev]) => {
    if (ev.text === "fail") throw Error("handler failure");
    if (ev.text === "loop") while (true) {}
    Promise.resolve().then(() => queueMicrotask(() => {
        cavettoEmit(JSON.stringify([["text", 2, label + ++privateState + ev.text]]));
    }));
};
"#;

fn click(text: &str) -> HostEvent {
    HostEvent {
        event_id: 1,
        event_type: "click".into(),
        target_node_id: 2,
        public_id: None,
        window_id: "headless".into(),
        scene_revision: 1,
        frame_id: None,
        phase: Default::default(),
        point: None,
        key: None,
        modifiers: None,
        text: Some(text.into()),
        value: None,
        checked: None,
        input_epoch: None,
        scroll_delta: None,
        scroll_offset: None,
        pointer_capture: false,
        sequence: 1,
        timestamp_monotonic_ns: 0,
    }
}

// SpiderMonkey initialization and shutdown are once per process. Keep the
// recovery scenarios in one live Core so another VM must survive each fault.
#[test]
fn live_generations_permissions_jobs_and_failure_recovery() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut core = Core::new(root.path().into(), Duration::from_secs(1))?;
    let deny = HostAccess::default();
    let a = core.activate(bundle("a", APP), HostAccess { os_health: true })?;
    let b = core.activate(bundle("b", APP), deny)?;
    assert_eq!(core.scene(a)?.text_content(1), std::env::consts::OS);
    assert_eq!(core.scene(b)?.text_content(1), "denied");
    assert!(core.reload(a, bundle("b", APP), deny).is_err());
    assert!(core
        .reload(a, bundle("a", "throw Error('bad boot')"), deny)
        .unwrap_err()
        .contains("bad boot"));
    assert!(core
        .reload(a, bundle("a", "Promise.reject('bad job')"), deny)
        .unwrap_err()
        .contains("Promise"));
    assert!(core
        .reload(
            a,
            bundle("a", r#"try { cavettoEmit('[["bad"]]') } catch {}"#),
            deny
        )
        .is_err());
    let text = "🚀中文\0'); throw Error('injected') //";
    let event = click(text);
    core.dispatch(a, std::slice::from_ref(&event))?;
    assert_eq!(
        core.scene(a)?.text_content(1),
        format!("{}1{text}", std::env::consts::OS)
    );
    assert_eq!(core.scene(b)?.revision(), 1);
    #[cfg(feature = "devtools")]
    {
        assert!(core
            .dev_eval(b, "throw Error('inspection')".into(), "probe.js")
            .unwrap_err()
            .contains("inspection"));
        let source = r#"__cavettoInspectorPublish("test", {n: 42}); "ok""#;
        assert_eq!(core.dev_eval(b, source.into(), "probe.js")?, "ok");
        let take = c"__cavettoTakeInspectorUpdates";
        assert_eq!(
            core.dev_call(b, take, json!(null))?,
            r#"[["test",{"n":42}]]"#
        );
        assert_eq!(core.dev_call(b, take, json!(null))?, "[]");
        assert!(core.dev_call(b, c"missing", json!(null)).is_err());
    }
    assert!(core.dispatch(a, std::slice::from_ref(&event)).is_err());

    let next = core.reload(a, bundle("a", APP), deny)?;
    assert_eq!(core.scene(next)?.text_content(1), "denied");
    assert!(core.dispatch(a, &[event]).is_err());
    assert!(core.close(a).is_err());
    assert!(core
        .dispatch(next, &[click("fail")])
        .unwrap_err()
        .contains("handler failure"));
    assert!(core.scene(next).is_err());
    assert!(core.reload(next, bundle("wrong", APP), deny).is_err());
    let recovered = core.reload(next, bundle("a", APP), deny)?;
    assert_eq!(core.scene(recovered)?.text_content(1), "denied");
    assert!(core.dispatch(next, &[click("stale")]).is_err());
    core.close(recovered)?;
    assert!(core.reload(recovered, bundle("a", APP), deny).is_err());

    let looping = core.activate(bundle("a", APP), deny)?;
    assert!(core
        .dispatch(looping, &[click("loop")])
        .unwrap_err()
        .contains("budget"));
    assert!(core.scene(looping).is_err());
    core.close(looping)?;
    assert!(core
        .activate(
            bundle(
                "jobs",
                "queueMicrotask(() => { throw Error('job failed') })"
            ),
            deny
        )
        .unwrap_err()
        .contains("job failed"));
    assert!(core
        .activate(
            bundle("bad", "function spin(){queueMicrotask(spin)} spin()"),
            deny
        )
        .unwrap_err()
        .contains("budget"));
    core.dispatch(b, &[click("ok")])?;
    assert_eq!(core.scene(b)?.text_content(1), "denied1ok");
    core.close(b)?;
    assert!(core.scene(b).is_err());
    Ok(())
}
