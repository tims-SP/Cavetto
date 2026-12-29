//! M1-SCHED: compare host batch completion with independent ports, one Runtime.
//! Headless synthetic events, isolated app storage, no network or debugger.
use cavetto_core::presentation::{Presentation, Skin};
use cavetto_scene_mutation::{contract::HostEvent, ui_backend::build_dispatch_chain, Scene};
use cavetto_spidermonkey::{Bundle, Runtime, Target};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const STORAGE: &[&str] = &["storage.app"];
const LIMIT: Duration = Duration::from_millis(500);
const SHELL: &str = r#"
cavettoEmit(JSON.stringify([
    ["create",1,"fragment","",""], ["create",2,"element","column",""],
    ["attr",2,"id","slot"], ["insert",1,2,null]
]));
"#;
const LOAD: &str = r#"
cavettoEmit(JSON.stringify([
    ["create",1,"fragment","",""], ["create",2,"text","","busy"], ["insert",1,2,null]
]));
globalThis.__cavettoReceive = marker => {
    if (marker === null) return JSON.stringify("idle");
    const saved = __cavettoCapabilityCall("storage.app", "set",
        JSON.stringify({key:"draft", value:marker}));
    if (!saved.ok) throw Error("marker");
    const end = Date.now() + 1500;
    for (let i = 0; i < 100000000 && Date.now() < end; ++i) {}
    return JSON.stringify("finished");
};
"#;

const EDITOR: &str = r#"
const call = (op, value) => __cavettoCapabilityCall("storage.app", op,
    JSON.stringify({key:"draft", value}));
function edit(value) {
    if (!call("set", value).ok) throw Error("save");
    cavettoEmit(JSON.stringify([["text", 3, value]]));
}
let pending = null;
globalThis.__cavettoReceive = value => {
    if (value?.type === "drain") {
        const reply = pending;
        pending = null;
        return JSON.stringify(reply);
    }
    if (value !== null) edit(value);
    return JSON.stringify(call("get").value);
};
globalThis.__cavettoDispatchEvent = ([event]) => {
    edit(event.text);
    pending = event.text;
};
cavettoEmit(JSON.stringify([
    ["create",1,"fragment","",""], ["create",2,"element","input",""],
    ["insert",1,2,null], ["event",2,"input",true],
    ["create",3,"text","","ready"], ["insert",1,3,null]
]));
"#;

fn bundle(id: &str, source: &str) -> Result<Bundle, String> {
    let manifest = json!({
        "artifact_id": id,
        "artifact_digest": format!("{:x}", Sha256::digest(source)),
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), source.into())
}

fn input(scene: &Scene, text: &str, seq: &mut u64) -> Vec<HostEvent> {
    let chain = build_dispatch_chain(
        scene,
        2,
        "input",
        "headless",
        None,
        None,
        Some(text.into()),
        None,
        None,
        scene.revision(),
        seq,
        Some(*seq + 1),
        false,
        0,
    );
    assert!(!chain.is_empty());
    chain
}

// Observe a real committed value through this target's declared capability.
fn observer(
    rt: &Runtime,
    target: Target,
) -> Result<impl Fn(&str) -> Result<(), String> + Send, String> {
    let gateway = rt.generation(target)?.gateway();
    let owner = rt.subject(target)?.clone();
    Ok(move |expected: &str| {
        for _ in 0..250 {
            let v = gateway.invoke(
                owner.generation(),
                "storage.app",
                "get",
                &json!({"key":"draft"}),
            )?;
            if v["value"] == expected {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Err("missing commit".into())
    })
}

// Isolate port timing from shared Linux disk latency. Each of the 32 saves
// still uses the real gateway, file sync, rename and directory sync.
fn scheduling_root() -> tempfile::TempDir {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        match tempfile::Builder::new()
            .prefix("cavetto-sibling-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/dev/shm")
        {
            Ok(dir) => {
                eprintln!("sibling storage under /dev/shm");
                return dir;
            }
            Err(err) => eprintln!("using default temporary storage: {err}"),
        }
    }
    tempfile::tempdir().unwrap()
}

#[test]
fn foreground_saves_during_peer_budget_and_survives_retirement() -> Result<(), String> {
    let root = scheduling_root();
    let mut rt = Runtime::new(root.path().into(), Duration::from_secs(3))?;
    let load = bundle("load", LOAD)?;
    let editor = bundle("editor", EDITOR)?;
    rt.set_app_turn_budget(&load, LIMIT)?;
    let a = rt.activate(load.clone(), STORAGE)?;
    let b = rt.activate(editor.clone(), STORAGE)?;
    let mut seq = 0;
    let original = rt.scene(b)?.clone();
    let initial = input(&original, "initial", &mut seq);
    rt.dispatch(b, &initial)?;
    assert_eq!(rt.message(b, &Value::Null)?, "initial");

    // A cannot acquire another worker. Switch the same slot between live
    // roots and dispatch actual HostEvents to B through the default API.
    let shell = rt.activate(bundle("shell", SHELL)?, &[])?;
    let mut host = Presentation::default();
    host.switch_skin(rt.subject(shell)?, Skin::columns(), |_| Ok(()))?;
    let home = host.mount_home(rt.subject(shell)?, rt.scene(shell)?.clone())?;
    let foreground = host.mount(rt.subject(b)?, rt.scene(b)?.clone(), true)?;
    let background = host.mount(rt.subject(a)?, rt.scene(a)?.clone(), true)?;
    rt.set_app_worker_limits(None, &[("busy", 1, &[&load])])?;
    let slots = [("slot", foreground, 1)];
    let mut switches = Vec::new();
    for i in 0..16 {
        let start = Instant::now();
        assert!(rt
            .reload(a, load.clone(), STORAGE)
            .unwrap_err()
            .contains("busy"));
        let rev = i * 2 + 1;
        let prior = host.compose_active(home, &[("slot", background, 1)], rev)?;
        let current = host.compose_active(home, &slots, rev + 1)?;
        let target = (1u64 << 32) | 2;
        assert!(host
            .route_slot(
                home,
                &slots,
                target,
                prior.revision(),
                current.revision(),
                "input"
            )
            .is_err());
        let (owner, mount, node) =
            host.route_slot(home, &slots, target, rev + 1, current.revision(), "input")?;
        assert_eq!((owner, mount, node), (rt.subject(b)?, foreground, 2));
        let value = format!("entry-{i}");
        let events = input(rt.scene(b)?, &value, &mut seq);
        rt.dispatch(b, &events)?;
        assert_eq!(rt.scene(b)?.text_content(3), value);
        assert_eq!(rt.message(b, &Value::Null)?, value);
        host.sync_scene(rt.subject(b)?, foreground, rt.scene(b)?.clone())?;
        switches.push(start.elapsed());
    }
    switches.sort();
    eprintln!(
        "16 rejected reloads and slot round trips: p50={:?} max={:?}",
        switches[7], switches[15]
    );
    assert_eq!(rt.app_worker_owners(Some("busy"))?, [a]);

    // A finite burst of duplicate submissions cannot queue additional turns
    // for A in a batch or displace the final request for B.
    let mut burst = [(a, &Value::Null); 64];
    burst[63] = (b, &Value::Null);
    let replies = rt.messages(burst);
    assert_eq!(replies[0].as_ref().unwrap(), "idle");
    assert!(replies[1..63]
        .iter()
        .all(|r| r.as_ref().unwrap_err().contains("duplicate")));
    assert_eq!(replies[63].as_ref().unwrap(), "entry-15");

    let observe = observer(&rt, b)?;
    let start = Instant::now();
    let (saved, batch) = std::thread::scope(|scope| {
        let check = scope.spawn(|| observe("batch").map(|()| start.elapsed()));
        let [slow, fast] = rt.messages([(a, &json!("first")), (b, &json!("batch"))]);
        let returned = start.elapsed();
        assert_eq!(fast.unwrap(), "batch");
        assert!(slow.unwrap_err().contains("budget"));
        (check.join().unwrap(), returned)
    });
    let saved = saved?;
    eprintln!(
        "B committed={saved:?}, batch returned={batch:?}, gap={:?}",
        batch.saturating_sub(saved)
    );
    assert!(saved < batch);

    assert!(rt.app_worker_owners(Some("busy"))?.is_empty());
    assert!(rt.message_ports([a, b]).is_err());
    let a = rt.reload(a, load, STORAGE)?;
    let owner = rt.subject(a)?.clone();
    let before = rt.app_thread_cpu_time(b)?;
    let ready = observer(&rt, a)?;
    assert!(rt.message_ports([b, b]).is_err());
    let [mut slow, mut fast] = rt.message_ports([a, b])?;
    let drain = json!({"type":"drain"});
    let mut times = Vec::with_capacity(32);
    let start = Instant::now();
    let (ready_at, saved_at, expired_at) = std::thread::scope(|scope| {
        let task = scope.spawn(move || {
            let outcome = slow.message(&json!("second"));
            let expired_at = start.elapsed();
            let retired = slow.scene().clone();
            assert!(slow.dispatch(&retired, &[]).is_err());
            assert!(outcome.unwrap_err().contains("budget"));
            expired_at
        });
        ready("second")?;
        let ready_at = start.elapsed();
        for i in 0..32 {
            let text = format!("pane-{}-{i}", i % 2);
            let now = Instant::now();
            let scene = fast.scene().clone();
            let events = input(&scene, &text, &mut seq);
            let updated = fast.dispatch(&scene, &events)?;
            assert_eq!(updated.text_content(3), text);
            assert_eq!(fast.message(&drain)?, text);
            assert!(fast.dispatch(&scene, &events).is_err());
            assert_eq!(fast.message(&drain)?, Value::Null);
            assert_eq!(fast.message(&Value::Null)?, text);
            times.push(now.elapsed());
        }
        // Compare port completion times. A thread's exit also includes its
        // post-retirement checks and can race the foreground observation.
        let saved_at = start.elapsed();
        Ok::<_, String>((ready_at, saved_at, task.join().unwrap()))
    })?;
    times.sort();
    eprintln!(
        "B saves={} p50={:?} p95={:?} max={:?}",
        times.len(),
        times[15],
        times[30],
        times[31]
    );
    if let (Some(start), Some(end)) = (before, rt.app_thread_cpu_time(b)?) {
        eprintln!("B worker CPU={:?}", end.saturating_sub(start));
    }
    assert!(
        saved_at < expired_at,
        "B did not finish before A's budget: A ready={ready_at:?}, B done={saved_at:?}, A expired={expired_at:?}"
    );
    assert!(!owner.is_live());
    assert!(rt.app_worker_owners(Some("busy"))?.is_empty());
    assert!(rt.message(a, &Value::Null).is_err());
    rt.close(a)?;
    assert!(rt.message_ports([a, b]).is_err());
    assert_eq!(rt.message(b, &Value::Null)?, "pane-1-31");
    assert!(rt.dispatch(b, &initial).is_err());
    let next = input(rt.scene(b)?, "after", &mut seq);
    rt.dispatch(b, &next)?;
    let fresh = rt.reload(b, editor, STORAGE)?;
    assert!(rt.message_ports([b]).is_err());
    let [mut recovered] = rt.message_ports([fresh])?;
    let current = recovered.scene().clone();
    assert_eq!(original.revision(), current.revision());
    assert!(current.accepts_host_event(&initial[0]));
    assert!(recovered.dispatch(&original, &initial).is_err());
    assert_eq!(recovered.message(&drain)?, Value::Null);
    assert_eq!(recovered.message(&Value::Null)?, "after");
    let events = input(&current, "recovered", &mut seq);
    recovered.dispatch(&current, &events)?;
    assert_eq!(recovered.message(&drain)?, "recovered");
    assert_eq!(recovered.message(&Value::Null)?, "recovered");
    rt.close(shell)?;
    rt.close(fresh)?;
    assert!(rt.message_ports([fresh]).is_err());
    assert!(rt.app_worker_owners(None)?.is_empty());
    Ok(())
}
