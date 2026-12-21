//! Run explicitly with devtools on a desktop. Click the board button once.
#![cfg(all(feature = "devtools", target_os = "linux"))]

use cavetto_rune_host_renderer::harness::benchmark::{run_window, Input};
use cavetto_spidermonkey::{Bundle, Runtime};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn bundle(id: &str, source: &str) -> Bundle {
    let manifest = json!({
        "artifact_id": id,
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap()
}

const READER: &str = r#"globalThis.__cavettoReceive = n => {
  return JSON.stringify(n + 1);
};
cavettoEmit(JSON.stringify([["create",1,"fragment","",""]]));
"#;

const BOARD: &str = r#"cavettoEmit(JSON.stringify([
  ["create",1,"fragment","",""],
  ["create",2,"element","button",""],
  ["attr",2,"label","Click board"],
  ["attr",2,"width",300],["attr",2,"height",120],
  ["event",2,"click",true],["insert",1,2,null]
]));
globalThis.__cavettoDispatchEvent = ([event]) => {
  if (event.event_type !== "click") throw Error("expected click");
  cavettoEmit(JSON.stringify([["attr",2,"label","Board updated"]]));
};
"#;

#[test]
#[ignore = "requires a live Rune window and native pointer input"]
fn native_click_updates_board_during_reader_breakpoint() -> Result<(), String> {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&root).map_err(|e| e.to_string())?;
    let mut runtime = Runtime::new(root.clone(), Duration::from_secs(2))?;
    let a = runtime.activate(bundle("reader", READER), &[])?;
    let b = runtime.activate(bundle("board", BOARD), &[])?;
    let debug = runtime.debug_control(a)?;
    debug.set_breakpoint("reader", 2)?;
    let initial = runtime.scene(b)?.clone();
    let [mut reader, mut board] = runtime.message_ports([a, b])?;
    let result = std::thread::scope(|scope| {
        let pending = scope.spawn(move || reader.message(&json!(7)));
        let frames = debug
            .take_pause_frames(Duration::from_secs(5))
            .expect("reader breakpoint");
        let held = debug.clone();
        let (tx, input) = mpsc::sync_channel::<Input>(1);
        let (result, rx) = mpsc::sync_channel(1);
        scope.spawn(move || {
            if let Ok(click) = input.recv_timeout(Duration::from_secs(35)) {
                let events = [click.event];
                let reply = board.dispatch(&click.origin, &events).cloned();
                if reply.is_ok() {
                    assert!(board.dispatch(&click.origin, &events).is_err());
                }
                drop(result.send(reply));
            }
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut sent = false;
        let mut ready = false;
        let window = run_window(
            "Cavetto paused reader",
            (480., 320.),
            initial,
            move |draw| {
                if held.active_frames().as_ref() != Some(&frames) || Instant::now() >= deadline {
                    return Err("reader resumed or board click timed out".into());
                }
                let scene = &draw.host.scene;
                if sent
                    && scene
                        .node(2)
                        .is_some_and(|node| node.attrs["label"] == "Board updated")
                    && draw.host.painted_bounds.contains_key(&2)
                {
                    println!(
                        "board painted at frame {} while reader paused",
                        draw.host.frame_seq
                    );
                    return Ok(None);
                }
                if !ready {
                    let rect = draw.host.painted_bounds.get(&2).ok_or("missing button")?;
                    println!(
                        "board ready {} {}",
                        rect.x + rect.width / 2.,
                        rect.y + rect.height / 2.
                    );
                    ready = true;
                }
                for click in draw.inputs {
                    if !sent
                        && click.event.event_type == "click"
                        && click.event.point.is_some()
                        && click.event.target_node_id == 2
                        && click.origin.same_snapshot(scene)
                    {
                        tx.try_send(click).map_err(|e| e.to_string())?;
                        sent = true;
                    }
                }
                match rx.try_recv() {
                    Ok(reply) => reply.map(Some),
                    Err(mpsc::TryRecvError::Empty) => Ok(Some(scene.clone())),
                    Err(mpsc::TryRecvError::Disconnected) => Err("board stopped".into()),
                }
            },
        );
        debug.disconnect();
        assert_eq!(pending.join().unwrap()?, json!(8));
        window
    });
    drop(runtime);
    std::fs::remove_dir_all(root).map_err(|e| e.to_string())?;
    result
}
