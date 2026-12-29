use cavetto_scene_mutation::contract::HostEvent;
use cavetto_spidermonkey::{Bundle, Runtime};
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
for (const attempt of [
    () => eval("1"), () => (0, eval)("2"), () => new Function("return 3"),
    () => (async () => {}).constructor("return 4"),
    () => (function*() {}).constructor("yield 5"),
]) {
    let denied = false;
    try { attempt(); } catch (e) { denied = e instanceof EvalError; }
    if (!denied) throw Error("dynamic string compilation was not denied");
}
globalThis.__cavettoReceive = request => {
    if (request === "time") return JSON.stringify(Date.now());
    if (request === "wait") {
        while (__cavettoCapabilityCall("os.health","probe").status !== "denied") {}
        return JSON.stringify(Date.now());
    }
    return JSON.stringify(__cavettoCapabilityCall("os.health","probe"));
};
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
        origin_node_id: None,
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

#[test]
fn input_receipt_tracks_consumption_and_the_completed_turn_scene() -> Result<(), String> {
    const SOURCE: &str = r#"
        cavettoEmit(JSON.stringify([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "text", "", "before"],
            ["insert", 1, 2, null],
            ["event", 2, "click", true]
        ]));
        globalThis.__cavettoTakeDependencyCalls = () => "[]";
        globalThis.__cavettoDispatchEvent = ([event]) => {
            if (event.text === "uncertain") return { consumed: true };
            if (event.text !== "consume") return false;
            Promise.resolve().then(() => {
                cavettoEmit(JSON.stringify([["text", 2, "committed"]]));
            });
            return true;
        };
    "#;
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(2))?;
    let target = runtime.activate(bundle("org.example.dispatch-receipt", SOURCE), &[])?;
    let before = runtime.scene(target)?.revision();
    let mut event = click("drop");
    event.scene_revision = before;
    let rejected = runtime.dispatch_with_receipt(target, &[event.clone()])?;
    assert!(!rejected.consumed);
    assert_eq!(rejected.scene_revision, before);
    event.text = Some("uncertain".into());
    assert!(!runtime.dispatch_with_receipt(target, &[event.clone()])?.consumed);
    event.text = Some("consume".into());
    let accepted = runtime.dispatch_with_receipt(target, &[event.clone()])?;
    assert!(accepted.consumed);
    assert!(accepted.scene_revision > before);
    assert_eq!(accepted.scene_revision, runtime.scene(target)?.revision());
    assert_eq!(runtime.scene(target)?.text_content(2), "committed");
    assert!(runtime.dispatch_with_receipt(target, &[event.clone()]).is_err());
    #[cfg(feature = "devtools")]
    {
        event.scene_revision = accepted.scene_revision;
        let (calls, traced) = runtime.dispatch_with_dependency_receipt(target, &[event])?;
        assert_eq!(calls, ["[]", "[]"]);
        assert!(traced.consumed);
        assert_eq!(traced.scene_revision, runtime.scene(target)?.revision());
    }
    Ok(())
}

fn picker_requires_a_direct_and_live_activation(
    core: &mut Runtime,
    protected: &std::path::Path,
) -> Result<(), String> {
    const SOURCE: &str = r#"
        const request = () => __cavettoCapabilityCall("file.picker","pickText","feed");
        let log = [request().status];
        cavettoEmit(JSON.stringify([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "element", "button", ""],
            ["insert", 1, 2, null],
            ["event", 2, "click", true]
        ]));
        globalThis.__cavettoDispatchEvent = ([ev]) => {
            log.push(request().status, request().status);
            if (ev.text === "throw-after-request") {
                if (log.at(-2) !== "pending") throw Error("missing activation");
                throw Error("handler failed after requesting a picker");
            }
            Promise.resolve().then(() => log.push(request().status));
            return ev.text === "consumed" ? true : JSON.stringify({picker:{requestId:999}});
        };
        globalThis.__cavettoReceive = () => JSON.stringify(log);
    "#;
    let denied = core.activate(bundle("org.demo.denied", SOURCE), &[])?;
    let active = core.activate(bundle("org.demo.granted", SOURCE), &["file.picker"])?;
    // A missing profile guarantees that this VM test cannot launch an OS chooser.
    let missing = protected.join("missing-private-directory");
    assert!(!missing.exists());
    let (request, ordinary) =
        core.dispatch_with_picker_receipt(denied, &[click("consumed")], &missing, |_| Ok(()))?;
    assert!(request.is_none());
    let ordinary = ordinary.ok_or("missing ordinary dispatch receipt")?;
    assert!(ordinary.consumed);
    assert_eq!(ordinary.scene_revision, core.scene(denied)?.revision());
    core.dispatch(active, &[click("")])?;
    for target in [denied, active] {
        assert_eq!(
            core.message(target, &json!(null))?,
            json!(["denied", "denied", "denied", "denied"])
        );
    }
    let (request, protected_turn) =
        core.dispatch_with_picker_receipt(active, &[click("consumed")], &missing, |_| Ok(()))?;
    // JS says it consumed the click, but the protected turn can only produce
    // its scoped request. It must not enter ordinary input recording.
    assert!(protected_turn.is_none());
    let mut pending = request.ok_or("missing request")?;
    assert_eq!(pending.id(), 1);
    assert_eq!(
        core.message(active, &json!(null))?,
        json!(["denied", "denied", "denied", "denied", "pending", "busy", "denied"])
    );
    assert!(matches!(
        pending.poll(core, denied),
        Err(cavetto_core::file_import::LibraryError::Denied)
    ));
    let next = core.reload(active, bundle("org.demo.granted", SOURCE), &["file.picker"])?;
    for target in [active, next] {
        assert!(matches!(
            pending.poll(core, target),
            Err(cavetto_core::file_import::LibraryError::Denied)
        ));
    }
    assert_eq!(core.message(next, &json!(null))?, json!(["denied"]));

    // A callback may have mutated JS state and started a Promise before
    // throwing. Never retain that VM, nor open a chooser on its behalf.
    let crashed = core.subject(next)?.clone();
    let failed =
        core.dispatch_with_picker(next, &[click("throw-after-request")], &missing, |_| Ok(()));
    assert!(
        matches!(failed, Err(error) if error.contains("handler failed after requesting a picker"))
    );
    assert!(!crashed.is_live());
    assert!(core.scene(next).is_err());
    let recovered = core.reload(next, bundle("org.demo.granted", SOURCE), &["file.picker"])?;
    let new_request = core
        .dispatch_with_picker(recovered, &[click("")], &missing, |_| Ok(()))?
        .ok_or("reloaded picker was still busy")?;
    assert_eq!(new_request.id(), 1);
    assert_eq!(
        core.message(denied, &json!(null))?,
        json!(["denied", "denied", "denied", "denied"])
    );
    core.close(denied)?;
    core.close(recovered)?;
    Ok(())
}

// SpiderMonkey initialization and shutdown are once per process. Keep the
// recovery scenarios in one live Runtime so another VM must survive each fault.
#[test]
fn live_generations_permissions_jobs_and_failure_recovery() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(root.path().into(), Duration::from_secs(1))?;
    picker_requires_a_direct_and_live_activation(&mut core, root.path())?;
    let deny = &[];
    let kv = r#"
        const call = (action, data) => __cavettoCapabilityCall("storage.app", action, JSON.stringify(data));
        if (call("set", {key:"theme",value:"staged"}).status !== "denied") throw Error("boot write");
        globalThis.__cavettoReceive = data => JSON.stringify(call(data.action, data));
    "#;
    let storage = &["storage.app"][..];
    let x = core.activate(bundle("x", kv), storage)?;
    let y = core.activate(bundle("y", kv), storage)?;
    let put = json!({"action":"set","key":"theme","value":"dark","caller":"y","path":"../y"});
    let get = json!({"action":"get","key":"theme","caller":"x"});
    assert_eq!(core.message(x, &put)?["ok"], true);
    assert_eq!(core.message(y, &get)?, json!({"key":"theme","value":null}));
    #[cfg(feature = "devtools")]
    {
        let candidate = r#"
            __cavettoInspectorPublish("test", {get n() {
                call("set", {key:"theme", value:"uncommitted"});
                queueMicrotask(() => call("set", {key:"theme", value:"queued"}));
                return 42n;
            }});
        "#;
        let before = core.scene(x)?.clone();
        let broken = bundle("x", &format!("{kv}{candidate}"));
        assert!(core.reload_with_inspector(x, broken, storage).is_err());
        assert!(core.subject(x)?.is_live());
        assert!(core.scene(x)?.same_snapshot(&before));
        assert_eq!(core.message(x, &get)?["value"], "dark");
    }
    let x2 = core.reload(x, bundle("x", kv), storage)?;
    assert_eq!(core.message(x2, &get)?["value"], "dark");
    core.generation(x2)?
        .gateway()
        .revoke(core.subject(x2)?.generation(), "storage.app")?;
    assert_eq!(core.message(x2, &get)?["status"], "denied");
    let x3 = core.reload(x2, bundle("x", kv), deny)?;
    assert_eq!(core.message(x3, &put)?["status"], "denied");
    core.close(x3)?;
    core.close(y)?;
    let a = core.activate(bundle("a", APP), &["os.health"])?;
    let b = core.activate(bundle("b", APP), deny)?;
    assert_eq!(core.scene(a)?.text_content(1), std::env::consts::OS);
    assert_eq!(core.scene(b)?.text_content(1), "denied");
    assert_eq!(core.eval_isolated(r#"
        if (["privateState","cavettoEmit","__cavettoCapabilityCall","__cavettoLog","__cavettoInspectorPublish"]
            .some(key => key in globalThis)) throw Error("privileged binding");
        globalThis.marker = 6;
        marker * 7
    "#.into())?, "42");
    assert_eq!(core.eval_isolated("typeof marker".into())?, "undefined");
    assert!(core.eval_isolated("eval('1')".into()).is_err());
    assert!(core.eval_isolated("x".repeat((2 << 20) + 1)).is_err());
    assert!(core
        .eval_isolated("while (true) {}".into())
        .unwrap_err()
        .contains("budget"));
    assert_eq!(core.eval_isolated("1 + 2".into())?, "3");
    let first = core.subject(a)?.clone();
    let peer = core.subject(b)?.clone();
    assert_ne!(first.instance(), peer.instance());
    assert_ne!(first.installation(), peer.installation());
    assert_ne!(first.generation(), peer.generation());
    let gateway = core.generation(a)?.gateway();
    assert!(gateway
        .invoke(peer.generation(), "os.health", "probe", &json!({}))
        .is_err());
    // Prove peer progress while the other VM spins and a native resource
    // is being revoked. Only the host can withdraw the capability.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    gateway.own_handle(first.generation(), "os.health", "probe", listener)?;
    std::thread::scope(|scope| -> Result<(), String> {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            gateway.revoke(first.generation(), "os.health").unwrap();
        });
        let [busy, other] = core.messages([(a, &json!("wait")), (b, &json!("time"))]);
        let finished = busy?.as_u64().unwrap();
        let peer_time = other?.as_u64().unwrap();
        assert!(peer_time <= finished);
        Ok(())
    })?;
    assert!(first.is_live());
    assert!(std::net::TcpListener::bind(address).is_ok());
    assert_eq!(core.message(a, &json!(null))?["status"], "denied");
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

    assert!(first.is_live());
    let next = core.reload(a, bundle("a", APP), deny)?;
    assert_eq!(first.instance(), core.subject(next)?.instance());
    assert_ne!(first.generation(), core.subject(next)?.generation());
    assert!(!first.is_live() && peer.is_live());
    assert!(gateway
        .invoke(first.generation(), "os.health", "probe", &json!({}))
        .is_err());
    let second = core.subject(next)?.clone();
    assert_eq!(core.scene(next)?.text_content(1), "denied");
    assert!(core.dispatch(a, &[event]).is_err());
    assert!(core.close(a).is_err());
    assert!(core
        .dispatch(next, &[click("fail")])
        .unwrap_err()
        .contains("handler failure"));
    assert!(core.scene(next).is_err());
    assert!(!second.is_live());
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
    assert!(!peer.is_live());
    assert!(core.scene(b).is_err());
    Ok(())
}

#[test]
fn sm4_stencil_compile_persist_reload_and_invalidation() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let app_id = "sm4:cached-app";
    let src_v1 = r#"
        globalThis.__bootCount = (globalThis.__bootCount || 0) + 1;
        cavettoEmit(JSON.stringify([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "text", "", "boot=" + globalThis.__bootCount],
            ["insert", 1, 2, null]
        ]));
    "#;

    // 1. Compile-only sentinel check: compiling must NOT execute top-level side effects.
    let mut rt1 = Runtime::new(dir.path().into(), Duration::from_secs(10))?;
    let sentinel_src = r#"
        __cavettoCapabilityCall("os.health", "probe");
        throw Error("MUST_NOT_EXECUTE_DURING_STENCIL_COMPILE");
    "#;
    let sentinel_stencil = rt1.compile_stencil_without_execution("sentinel.js", sentinel_src)?;
    assert!(!sentinel_stencil.is_empty());

    // 2. Cold activation compiles & writes Stencil cache.
    let t1 = rt1.activate(bundle(app_id, src_v1), &[])?;
    assert_eq!(rt1.scene(t1)?.text_content(1), "boot=1");
    let stats1 = rt1.stencil_cache_stats();
    assert_eq!(stats1.misses, 1);
    assert_eq!(stats1.hits, 0);
    let cache_path = rt1.stencil_cache_path(app_id);
    assert!(cache_path.is_file(), "stencil cache file must exist on disk");
    rt1.close(t1)?;
    drop(rt1);

    // 3. New Runtime on same directory hits persisted Stencil cache without compiling.
    let mut rt2 = Runtime::new(dir.path().into(), Duration::from_secs(10))?;
    let t2 = rt2.activate(bundle(app_id, src_v1), &[])?;
    assert_eq!(rt2.scene(t2)?.text_content(1), "boot=1");
    let stats2 = rt2.stencil_cache_stats();
    assert_eq!(stats2.hits, 1);
    assert_eq!(stats2.misses, 0);
    assert_eq!(stats2.compiles, 0);
    assert!(stats2.cache_bytes > 0);
    rt2.close(t2)?;
    drop(rt2);

    // 4. Corrupt cache file on disk must be rejected, invalidated, and cleanly regenerated.
    std::fs::write(&cache_path, b"CVST0001_corrupted_stencil_bytes").unwrap();
    let mut rt3 = Runtime::new(dir.path().into(), Duration::from_secs(10))?;
    let t3 = rt3.activate(bundle(app_id, src_v1), &[])?;
    assert_eq!(rt3.scene(t3)?.text_content(1), "boot=1");
    let stats3 = rt3.stencil_cache_stats();
    assert_eq!(stats3.invalidations, 1);
    assert_eq!(stats3.misses, 1);
    assert_eq!(stats3.compiles, 1);
    rt3.close(t3)?;
    drop(rt3);

    // 5. Changed source digest with same artifact_id invalidates old cache and runs new source.
    let src_v2 = r#"
        cavettoEmit(JSON.stringify([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "text", "", "boot=v2"],
            ["insert", 1, 2, null]
        ]));
    "#;
    let mut rt4 = Runtime::new(dir.path().into(), Duration::from_secs(10))?;
    let t4 = rt4.activate(bundle(app_id, src_v2), &[])?;
    assert_eq!(rt4.scene(t4)?.text_content(1), "boot=v2");
    let stats4 = rt4.stencil_cache_stats();
    assert_eq!(stats4.invalidations, 1);
    assert_eq!(stats4.misses, 1);
    rt4.close(t4)?;
    Ok(())
}

#[cfg(feature = "devtools")]
#[test]
fn sm5_live_debugger_breakpoint_step_eval_and_sibling_responsiveness() -> Result<(), String> {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();

    // Line numbers in app_src are explicit so breakpoint verification is exact:
    // 1: const factor = 5;
    // 2: let calls = 0;
    // 3: function compute(delta) {
    // 4:   let total = 10 + delta;
    // 5:   let scaled = total * factor;
    // 6:   return scaled;
    // 7: }
    let app_src = [
        "const factor = 5;",
        "let calls = 0;",
        "function compute(delta) {",
        "  let total = 10 + delta;",
        "  let scaled = total * factor;",
        "  return scaled + delta;",
        "}",
        "cavettoEmit(JSON.stringify([",
        "  ['create', 1, 'fragment', '', ''],",
        "  ['create', 2, 'text', '', 'idle'],",
        "  ['insert', 1, 2, null],",
        "  ['event', 2, 'click', true]",
        "]));",
        "globalThis.__cavettoDispatchEvent = ([ev]) => {",
        "  calls++;",
        "  const res = compute(Number(ev.text || 7));",
        "  cavettoEmit(JSON.stringify([['text', 2, 'res=' + res + ';calls=' + calls]]));",
        "};",
    ]
    .join("\n");

    let mut rt_a = Runtime::new(dir_a.path().into(), Duration::from_secs(10))?;
    let mut rt_b = Runtime::new(dir_b.path().into(), Duration::from_secs(10))?;

    let target_a = rt_a.activate(bundle("sm5:target-a", &app_src), &[])?;
    let target_b = rt_b.activate(bundle("sm5:sibling-b", APP), &[])?;
    let ctrl_a = rt_a.debug_control(target_a)?;

    // Set breakpoint on line 5 (`let scaled = total * factor;`) inside `compute`.
    ctrl_a.set_breakpoint("sm5:target-a", 5)?;

    let scene_a = rt_a.scene(target_a)?;
    let click_a = HostEvent {
        event_id: 1,
        event_type: "click".into(),
        target_node_id: 2,
        origin_node_id: None,
        public_id: None,
        window_id: "main".into(),
        scene_revision: scene_a.revision(),
        frame_id: None,
        phase: cavetto_scene_mutation::contract::EventPhase::Target,
        point: None,
        key: None,
        modifiers: None,
        text: Some("7".into()),
        value: None,
        checked: None,
        input_epoch: None,
        scroll_delta: None,
        scroll_offset: None,
        pointer_capture: false,
        sequence: 1,
        timestamp_monotonic_ns: 0,
    };

    // Trigger dispatch on Target A in a background thread so we can inspect/step while paused.
    let dispatch_handle = std::thread::spawn(move || -> Result<(Runtime, cavetto_spidermonkey::Target), String> {
        rt_a.dispatch(target_a, &[click_a])?;
        Ok((rt_a, target_a))
    });

    struct ResumeGuard(Option<(cavetto_spidermonkey::DebugControl, std::thread::JoinHandle<Result<(Runtime, cavetto_spidermonkey::Target), String>>)>);
    impl Drop for ResumeGuard {
        fn drop(&mut self) {
            if let Some((ctrl, handle)) = self.0.take() {
                if ctrl.is_paused() {
                    let _ = ctrl.step_or_continue("continue", Duration::from_secs(2));
                }
                let _ = handle.join();
            }
        }
    }
    let mut guard = ResumeGuard(Some((ctrl_a.clone(), dispatch_handle)));

    let frames = ctrl_a
        .wait_until_paused(Duration::from_secs(5))
        .expect("Target A must pause at breakpoint on line 5");
    assert_eq!(frames[0]["functionName"], "compute");
    assert_eq!(frames[0]["location"]["lineNumber"], 5);
    let scopes = frames[0]["scopes"].as_array().expect("frame scopes");
    let find_var = |name: &str| {
        scopes
            .iter()
            .find_map(|s| s["variables"].get(name).cloned())
    };
    assert_eq!(find_var("total").unwrap()["value"], 17);
    assert_eq!(find_var("delta").unwrap()["value"], 7);

    // Full paused VM snapshot through the real DevTools path.
    let snapshot = ctrl_a.snapshot(Duration::from_secs(5))?;
    assert_eq!(snapshot["reason"], "breakpoint");
    assert_eq!(snapshot["frames"][0]["functionName"], "compute");
    assert_eq!(snapshot["frames"][0]["location"]["lineNumber"], 5);
    assert!(snapshot["breakpoints"]
        .as_array()
        .unwrap()
        .iter()
        .any(|bp| bp["file"] == "sm5:target-a" && bp["lines"].as_array().unwrap().contains(&json!(5))));

    // Write a paused frame variable through the real Debugger.Environment path.
    let written = ctrl_a.set_variable_in_frame(0, "total", &json!(50), Duration::from_secs(5))?;
    assert_eq!(written["name"], "total");
    assert_eq!(written["value"]["value"], 50);
    let missing = ctrl_a
        .set_variable_in_frame(0, "no_such_binding", &json!(1), Duration::from_secs(5))
        .expect_err("missing binding must fail explicitly");
    assert!(missing.contains("not found"), "{missing}");
    let bad_frame = ctrl_a
        .set_variable_in_frame(9, "total", &json!(1), Duration::from_secs(5))
        .expect_err("out-of-range frame must fail explicitly");
    assert!(bad_frame.contains("out of range"), "{bad_frame}");
    let empty_name = ctrl_a
        .set_variable_in_frame(0, "   ", &json!(1), Duration::from_secs(5))
        .expect_err("empty variable name must fail explicitly");
    assert!(empty_name.contains("empty variable name"), "{empty_name}");
    let const_write = ctrl_a
        .set_variable_in_frame(0, "factor", &json!(9), Duration::from_secs(5))
        .expect_err("const binding must reject writes");
    assert!(!const_write.is_empty(), "const write error must be reported");
    // Snapshot after mutation must reflect the live scope value rather than the initial pause cache.
    let refreshed = ctrl_a.snapshot(Duration::from_secs(5))?;
    let refreshed_scopes = refreshed["frames"][0]["scopes"].as_array().expect("refreshed scopes");
    let refreshed_total = refreshed_scopes
        .iter()
        .find_map(|s| s["variables"].get("total").cloned())
        .expect("total in refreshed snapshot");
    assert_eq!(refreshed_total["value"], 50);

    // Evaluate real expression inside paused frame (reading closed-over + local vars).
    let eval_res = ctrl_a.eval_in_frame(0, "total + factor", Duration::from_secs(5))?;
    assert_eq!(eval_res["result"]["value"], 55);

    // Sibling app B must remain completely responsive while Target A is paused at breakpoint!
    let sibling_reply = rt_b.message(target_b, &json!("time"))?;
    assert!(sibling_reply.as_u64().is_some());

    // Verify application code STILL cannot bypass SECURITY CSP eval restriction during pause!
    let sec_err = ctrl_a.eval_in_frame(0, "globalThis.__cavettoDebugEvalWithPermit", Duration::from_secs(5))?;
    assert_eq!(sec_err["result"]["type"], "undefined");

    // Step over to line 6 (`return scaled + delta;`), verify `scaled` reflects the written variable.
    ctrl_a.step_or_continue("step_over", Duration::from_secs(5))?;
    let stepped = ctrl_a.active_frames().expect("must remain paused after step_over");
    assert_eq!(stepped[0]["location"]["lineNumber"], 6);
    let scaled_eval = ctrl_a.eval_in_frame(0, "scaled", Duration::from_secs(5))?;
    assert_eq!(scaled_eval["result"]["value"], 250);

    // Resume execution and verify Target A completed its DOM mutation cleanly.
    ctrl_a.step_or_continue("continue", Duration::from_secs(5))?;
    let (_, dispatch_handle) = guard.0.take().unwrap();
    let (mut rt_a, target_a) = dispatch_handle.join().unwrap()?;
    assert_eq!(rt_a.scene(target_a)?.text_content(1), "res=257;calls=1");

    rt_a.close(target_a)?;
    rt_b.close(target_b)?;
    Ok(())
}

#[test]
fn engine_initialization_does_not_consume_the_turn_budget() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let core = Runtime::new(root.path().into(), Duration::from_millis(250))?;
    assert_eq!(core.eval_isolated("1 + 2".into())?, "3");
    assert!(core
        .eval_isolated("while (true) {}".into())
        .unwrap_err()
        .contains("budget"));
    Ok(())
}

#[test]
fn app_turn_budget_is_scoped_to_the_installation_and_generation() -> Result<(), String> {
    const SOURCE: &str = r#"
        globalThis.__cavettoReceive = request => {
            if (request === "loop") while (true) {}
            return JSON.stringify(request);
        };
    "#;
    let root = tempfile::tempdir().unwrap();
    let default = Duration::from_secs(5);
    let limit = Duration::from_millis(150);
    let mut runtime = Runtime::new(root.path().into(), default)?;
    let app = bundle("limited", SOURCE);
    let peer = Bundle::from_trusted_manifest(
        &json!({
            "artifact_id": app.artifact_id(),
            "installation": "other",
            "artifact_digest": format!("{:x}", Sha256::digest(SOURCE.as_bytes())),
        })
        .to_string(),
        SOURCE.into(),
    )?;
    runtime.set_app_turn_budget(&app, limit)?;
    assert!(runtime.set_app_turn_budget(&app, Duration::ZERO).is_err());
    assert!(runtime.set_app_turn_budget(&app, default * 2).is_err());
    let a = runtime.activate(app.clone(), &[])?;
    let b = runtime.activate(peer, &[])?;
    let owner = runtime.subject(a)?.clone();
    assert_eq!(runtime.app_turn_budget(a)?, limit);
    assert_eq!(runtime.app_turn_budget(b)?, default);

    let started = std::time::Instant::now();
    let [ok, timeout, duplicate] = runtime.messages([
        (b, &json!("peer")),
        (a, &json!("loop")),
        (b, &json!("duplicate")),
    ]);
    assert_eq!(ok?, "peer");
    assert_eq!(
        timeout.unwrap_err(),
        "SpiderMonkey execution budget exceeded"
    );
    assert!(started.elapsed() < default);
    assert!(duplicate.unwrap_err().contains("duplicate"));
    assert!(!owner.is_live());
    assert!(runtime.app_turn_budget(a).is_err());
    assert_eq!(runtime.message(b, &json!("still live"))?, "still live");

    let recovered = runtime.reload(a, app.clone(), &[])?;
    assert_eq!(runtime.app_turn_budget(recovered)?, limit);
    assert!(runtime.app_turn_budget(a).is_err());
    let started = std::time::Instant::now();
    let failed = runtime.reload(recovered, bundle("limited", "while (true) {}"), &[]);
    assert_eq!(
        failed.unwrap_err(),
        "SpiderMonkey execution budget exceeded"
    );
    assert!(started.elapsed() < default);
    assert_eq!(runtime.message(recovered, &json!("old"))?, "old");
    runtime.set_app_turn_budget(&app, default)?;
    assert_eq!(runtime.app_turn_budget(recovered)?, limit);
    let reset = runtime.reload(recovered, app, &[])?;
    assert_eq!(runtime.app_turn_budget(reset)?, default);
    Ok(())
}

#[test]
fn worker_limits_count_live_generations_across_overlapping_groups() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(root.path().into(), Duration::from_secs(2))?;
    let a = bundle("a", APP);
    let b = bundle("b", APP);
    let c = bundle("c", APP);
    let d = bundle("d", APP);
    runtime.set_app_worker_limits(
        Some(3),
        &[("pair", 2, &[&a, &b, &c]), ("other", 1, &[&c, &d])],
    )?;
    let x = runtime.activate(a.clone(), &[])?;
    let y = runtime.activate(b.clone(), &[])?;
    assert_eq!(runtime.app_worker_owners(Some("pair"))?, [x, y]);
    let [left, right] = runtime.messages([(x, &json!("probe")), (y, &json!("probe"))]);
    assert_eq!(left?["status"], "denied");
    assert_eq!(right?["status"], "denied");
    assert!(runtime.set_app_worker_limits(Some(1), &[]).is_err());
    assert!(runtime
        .set_app_worker_limits(None, &[("small", 1, &[&a, &b])])
        .is_err());
    assert!(runtime
        .activate(c.clone(), &[])
        .unwrap_err()
        .contains("pair"));
    assert!(runtime
        .reload(x, a.clone(), &[])
        .unwrap_err()
        .contains("pair"));
    runtime.dispatch(x, &[click("ok")])?;
    assert_eq!(runtime.scene(x)?.text_content(1), "denied1ok");
    let z = runtime.activate(d.clone(), &[])?;
    assert_eq!(runtime.app_worker_owners(None)?, [x, y, z]);
    assert!(runtime
        .activate(bundle("free", APP), &[])
        .unwrap_err()
        .contains("runtime"));
    runtime.close(x)?;
    assert!(runtime
        .activate(c.clone(), &[])
        .unwrap_err()
        .contains("other"));
    runtime.close(z)?;
    assert!(runtime
        .activate(bundle("c", "throw Error('startup')"), &[])
        .is_err());
    let c1 = runtime.activate(c.clone(), &[])?;
    assert_eq!(runtime.app_worker_owners(Some("other"))?, [c1]);
    assert_eq!(runtime.app_worker_owners(Some("pair"))?, [y, c1]);
    assert!(runtime.dispatch(c1, &[click("fail")]).is_err());
    assert_eq!(runtime.app_worker_owners(None)?, [y]);
    let c2 = runtime.reload(c1, c, &[])?;
    assert_eq!(runtime.app_worker_owners(Some("other"))?, [c2]);
    runtime.set_app_worker_limits(None, &[])?;
    assert!(runtime.app_worker_owners(Some("other")).is_err());
    runtime.activate(d, &[])?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn thread_cpu_is_sampled_on_the_owning_generation() -> Result<(), String> {
    const SOURCE: &str = r#"
        globalThis.__cavettoReceive = n => {
            let sum = 0;
            for (let i = 0; i < n; ++i) sum += i;
            return JSON.stringify(sum);
        };
    "#;
    let root = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(root.path().into(), Duration::from_secs(3))?;
    let app = bundle("cpu", SOURCE);
    let a = runtime.activate(app.clone(), &[])?;
    let b = runtime.activate(app.clone(), &[])?;
    let before = runtime.app_thread_cpu_time(a)?.unwrap();
    let peer = runtime.app_thread_cpu_time(b)?.unwrap();
    assert_eq!(runtime.message(a, &json!(5000000))?, 12499997500000_u64);
    let after = runtime.app_thread_cpu_time(a)?.unwrap();
    assert!(after > before);
    assert_eq!(runtime.app_thread_cpu_time(b)?, Some(peer));
    eprintln!("owner CPU delta {:?}, peer checkpoint unchanged", after - before);
    let next = runtime.reload(a, app, &[])?;
    assert!(runtime.app_thread_cpu_time(a).is_err());
    assert!(runtime.app_thread_cpu_time(next)?.is_some());
    runtime.close(next)?;
    assert!(runtime.app_thread_cpu_time(next).is_err());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn live_thread_cpu_by_installation_and_group() -> Result<(), String> {
    use std::collections::BTreeMap;
    let root = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(root.path().into(), Duration::from_secs(3))?;
    let app = bundle("meter", APP);
    let peer = Bundle::from_trusted_manifest(
        &json!({
            "artifact_id": app.artifact_id(),
            "installation": "other",
            "artifact_digest": format!("{:x}", Sha256::digest(APP.as_bytes())),
        })
        .to_string(),
        APP.into(),
    )?;
    runtime.set_app_worker_limits(Some(3), &[("pair", 2, &[&app])])?;
    let a = runtime.activate(app.clone(), &[])?;
    let b = runtime.activate(app, &[])?;
    let c = runtime.activate(peer, &[])?;
    let snapshot = |runtime: &Runtime, group| -> Result<_, String> {
        let mut owners = BTreeMap::new();
        for target in runtime.app_worker_owners(group)? {
            let subject = runtime.subject(target)?;
            let key = (subject.app().to_owned(), subject.installation().to_owned());
            let cpu = runtime.app_thread_cpu_time(target)?.ok_or("CPU unavailable")?;
            *owners.entry(key).or_insert(Duration::ZERO) += cpu;
        }
        Ok(owners)
    };
    let all = snapshot(&runtime, None)?;
    let pair = snapshot(&runtime, Some("pair"))?;
    let key = ("meter".to_owned(), "bundled:meter".to_owned());
    let sum = runtime.app_thread_cpu_time(a)?.unwrap() + runtime.app_thread_cpu_time(b)?.unwrap();
    assert_eq!(pair.len(), 1);
    assert_eq!(pair[&key], sum);
    assert_eq!(all.len(), 2);
    assert_eq!(all[&key], sum);
    let total: Duration = all.values().sum();
    assert_eq!(total, sum + runtime.app_thread_cpu_time(c)?.unwrap());
    eprintln!("live CPU {total:?}, pair {pair:?}, all {all:?}");
    runtime.close(a)?;
    assert_eq!(snapshot(&runtime, Some("pair"))?[&key], runtime.app_thread_cpu_time(b)?.unwrap());
    Ok(())
}

#[test]
fn gc_heap_policy_rejects_unsafe_limits_before_activation() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(root.path().into(), Duration::from_secs(3))?;
    let app = bundle("heap", APP);
    for bytes in [0, (16 << 20) - 1, (128 << 20) + 1, u32::MAX] {
        assert!(runtime.set_app_gc_heap_bytes(&app, bytes).is_err());
    }
    runtime.set_app_gc_heap_bytes(&app, 16 << 20)?;
    let target = runtime.activate(app, &[])?;
    runtime.dispatch(target, &[click("ok")])?;
    assert_eq!(runtime.scene(target)?.text_content(1), "denied1ok");
    Ok(())
}

#[test]
fn gc_heap_limit_is_per_installation_and_reloadable() -> Result<(), String> {
    // A fixed number of linked objects keeps GC cells live. No grow-until-OOM
    // loop or external backing stores. The default VM must finish this workload.
    let source = String::from(APP)
        + r#"
        const dispatch = globalThis.__cavettoDispatchEvent;
        globalThis.__cavettoDispatchEvent = events => {
            if (events[0].text === "heap") {
                let head = null;
                for (let i = 0; i < 500000; ++i) head = {i, head};
                globalThis.retained = head;
            }
            dispatch(events);
        };
    "#;
    let app = bundle("heap", &source);
    let peer = Bundle::from_trusted_manifest(
        &json!({
            "artifact_id": "heap",
            "installation": "other",
            "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
        })
        .to_string(),
        source,
    )?;
    let root = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(root.path().into(), Duration::from_secs(5))?;
    runtime.set_app_gc_heap_bytes(&app, 16 << 20)?;
    let a = runtime.activate(app.clone(), &[])?;
    let b = runtime.activate(peer, &[])?;
    let owner = runtime.subject(a)?.clone();
    let error = runtime.dispatch(a, &[click("heap")]).unwrap_err();
    assert_eq!(error, "SpiderMonkey out of memory");
    assert!(!owner.is_live());
    runtime.dispatch(b, &[click("heap")])?;
    assert_eq!(runtime.scene(b)?.text_content(1), "denied1heap");
    runtime.close(b)?;
    let recovered = runtime.reload(a, app.clone(), &[])?;
    runtime.dispatch(recovered, &[click("ok")])?;
    assert_eq!(runtime.scene(recovered)?.text_content(1), "denied1ok");
    runtime.set_app_gc_heap_bytes(&app, 128 << 20)?;
    let reset = runtime.reload(recovered, app, &[])?;
    runtime.dispatch(reset, &[click("heap")])?;
    Ok(())
}

#[test]
fn lifecycle_changes_live_budget_without_replacing_the_generation() -> Result<(), String> {
    use cavetto_spidermonkey::{ExecutionPhase, LifecycleUpdate};
    use std::time::Instant;
    let root = tempfile::tempdir().unwrap();
    let original = Duration::from_secs(2);
    let mut runtime = Runtime::new(root.path().into(), original)?;
    let app = bundle(
        "lifecycle-budget",
        r#"
        globalThis.count = 0;
        globalThis.__cavettoReceive = () => JSON.stringify(++count);
    "#,
    );
    let target = runtime.activate(app.clone(), &[])?;
    let subject = runtime.subject(target)?.clone();
    let update = |sequence, phase, turn_budget| LifecycleUpdate {
        sequence,
        phase,
        turn_budget,
        requested_at: Instant::now(),
        expires_at: Instant::now() + Duration::from_secs(5),
    };
    let background = runtime.update_target_lifecycle(
        target,
        update(
            1,
            ExecutionPhase::Background,
            Some(Duration::from_millis(100)),
        ),
    )?;
    assert_eq!(background.turn_budget, Duration::from_millis(100));
    assert_eq!(runtime.message(target, &json!(null))?, 1);
    let before = runtime.target_lifecycle(target)?;
    assert!(runtime
        .update_target_lifecycle(target, update(1, ExecutionPhase::Foreground, None))
        .is_err());
    assert_eq!(runtime.target_lifecycle(target)?, before);
    runtime.update_target_lifecycle(target, update(2, ExecutionPhase::Foreground, None))?;
    assert_eq!(runtime.app_turn_budget(target)?, original);
    assert_eq!(runtime.subject(target)?, &subject);
    assert_eq!(runtime.message(target, &json!(null))?, 2);
    let resumed = runtime.target_lifecycle(target)?;
    assert_eq!(
        (
            resumed.phase_changes,
            resumed.background_turns,
            resumed.foreground_turns
        ),
        (2, 1, 1)
    );
    assert_eq!(resumed.completed_turns, 2);
    assert!(resumed.resume_latency.is_some());
    // Original future-generation policy remains separate from this live override.
    runtime.set_app_turn_budget(&app, Duration::from_millis(200))?;
    assert_eq!(runtime.app_turn_budget(target)?, original);
    let next = runtime.reload(target, app, &[])?;
    let before = runtime.target_lifecycle(next)?;
    assert!(runtime
        .update_target_lifecycle(target, update(3, ExecutionPhase::Background, None))
        .is_err());
    assert_eq!(runtime.target_lifecycle(next)?, before);
    assert_eq!(runtime.app_turn_budget(next)?, Duration::from_millis(200));
    runtime.update_target_lifecycle(
        next,
        update(
            1,
            ExecutionPhase::Background,
            Some(Duration::from_millis(50)),
        ),
    )?;
    runtime.update_target_lifecycle(next, update(2, ExecutionPhase::Foreground, None))?;
    assert_eq!(runtime.app_turn_budget(next)?, Duration::from_millis(200));
    let before = runtime.target_lifecycle(next)?;
    assert!(runtime
        .update_target_lifecycle(
            next,
            update(
                3,
                ExecutionPhase::Background,
                Some(Duration::from_millis(500))
            )
        )
        .is_err());
    assert_eq!(runtime.target_lifecycle(next)?, before);
    runtime.close(next)?;
    Ok(())
}
