//! Offscreen Rune input and CPU paint with the actual showcase's Scene batches.
//! From the root after npm ci:
//! cargo test --locked -p cavetto-rune-host-renderer --test uikit_drawer -- --ignored
#![cfg(not(target_family = "wasm"))]

use cavetto_rune_host_renderer::{view, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
};
use parking_lot::{Condvar, Mutex};
use rune::{BackGestureEvent, BackSwipeEdge, Env, Key, KeyEvent, Mods, Runtime, TouchPhase};
use serde_json::Value;
use std::{
    process::Command,
    sync::{mpsc::Sender, Arc},
};

#[derive(Default)]
struct Events(Mutex<Vec<HostEvent>>);

impl UiEventSink for Events {
    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0.lock().extend(events);
        Ok(())
    }
}

fn key(rt: &mut Runtime<RuneView>, key: Key) {
    let event = KeyEvent {
        key,
        mods: Mods::default(),
    };
    rt.key(event.clone());
    rt.key_up(event);
    rt.frame(0.);
}

fn focused(rt: &Runtime<RuneView>, target: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.focused && e.key.as_deref() == Some(target))
}

fn frame(rt: &mut Runtime<RuneView>) -> Vec<u8> {
    rt.capture_subtree_pixels("cavetto-surface")
        .unwrap()
        .rgba()
        .to_vec()
}

fn panel_drag(
    rt: &mut Runtime<RuneView>,
    sink: &Events,
    panel: &str,
    background: &str,
    handle: &str,
) {
    let rect = |rt: &Runtime<RuneView>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(panel))
            .unwrap()
            .rect
    };
    let initial = rect(rt);
    assert!(focused(rt, handle));
    let (x, y) = (initial[2] - 40., 310.);
    // A short drag must leave the original panel usable, even after release.
    rt.pointer_down(x, y);
    rt.pointer_move(x - 20., y);
    rt.pointer_up(x - 20., y);
    rt.frame(0.);
    assert_eq!(rect(rt), initial);
    assert!(focused(rt, handle), "short drag moved focus off the handle");
    assert!(sink.0.lock().is_empty());
    rt.pointer_down(x, y);
    rt.frame(0.);
    // Freeze the showcase clock while comparing whole-surface pixels.
    let open = frame(rt);
    for distance in [35., 80., 150.] {
        rt.pointer_move(x - distance, y);
        rt.frame(0.);
        let preview = frame(rt);
        let changed = open
            .chunks_exact(4)
            .zip(preview.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        println!("panel dx {}: {:?}, {} pixels", -distance, rect(rt), changed);
        assert_eq!(rect(rt)[0], -distance);
        assert!(changed > 0);
        assert!(sink.0.lock().is_empty());
    }
    key(rt, Key::Escape);
    rt.pointer_up(x - 150., y);
    rt.frame(0.);
    assert_eq!(rect(rt), initial);
    assert!(focused(rt, handle), "Escape moved focus off the handle");
    assert!(frame(rt) == open);
    assert!(sink.0.lock().is_empty());
    rt.pointer_down(x, y);
    rt.pointer_move(x - 180., y);
    rt.frame(0.);
    rt.frame(1. / 60.);
    assert_eq!(rect(rt)[0], -180.);
    rt.pointer_move(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.);
    assert_eq!(rect(rt), initial);
    assert!(
        focused(rt, handle),
        "reversed drag moved focus off the handle"
    );
    assert!(sink.0.lock().is_empty());
    // Make the real showcase panel scrollable without changing its children.
    rt.set_viewport((1000., 190.), 1.);
    rt.frame(0.);
    let start = rt.scroll_offset_f64(panel).unwrap().1;
    let behind = rt.scroll_offset_f64(background).unwrap();
    rt.touch(8, TouchPhase::Started, x, 92., 0.);
    rt.touch(8, TouchPhase::Moved, x - 1., 24., 0.2);
    rt.frame(1. / 60.);
    rt.touch(8, TouchPhase::Ended, x - 1., 24., 0.4);
    rt.frame(1. / 60.);
    let end = rt.scroll_offset_f64(panel).unwrap().1;
    println!("panel vertical: {start} -> {end}");
    assert!(end > start);
    assert_eq!(rt.scroll_offset_f64(background).unwrap(), behind);
    assert_eq!(rect(rt)[0], 0.);
    assert!(sink.0.lock().is_empty());
    rt.set_viewport((1000., 720.), 1.);
    rt.frame(0.);
    for (n, ending) in [(1u32, TouchPhase::Cancelled), (2, TouchPhase::Ended)] {
        let t = f64::from(n);
        rt.touch(n.into(), TouchPhase::Started, x, y, t);
        rt.touch(n.into(), TouchPhase::Moved, x - 180., y, t + 0.25);
        rt.frame(0.);
        assert_eq!(rect(rt)[0], -180.);
        rt.touch(n.into(), ending, x - 180., y, t + 0.5);
        rt.frame(0.);
        if n == 1 {
            assert!(focused(rt, handle), "touch cancellation moved focus");
            assert!(sink.0.lock().is_empty());
        } else {
            // No open-position flash on release. If the owner ignores
            // dismissal, the panel must still return to its usable position.
            assert!(rect(rt)[0] < 0.);
            rt.frame(1. / 60.);
            assert!(rect(rt)[0] < 0.);
            for _ in 0..90 {
                rt.frame(1. / 60.);
            }
        }
        assert_eq!(rect(rt), initial);
    }
}

#[test]
#[ignore = "builds the showcase and requires npm ci and Node 22.12+"]
fn drawer_from_showcase() {
    let output = Command::new("node")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args([
            "--experimental-strip-types",
            "tests/ts/run-uikit-drawer.ts",
            "--fixture",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let batches: Value = serde_json::from_slice(&output.stdout).unwrap();
    let shared = Arc::new((
        Mutex::new(UiHostState {
            generation: 1,
            ..Default::default()
        }),
        Condvar::new(),
    ));
    let sink = Arc::new(Events::default());
    let mut rt = Runtime::new(
        RuneView::new(shared.clone(), sink.clone()),
        view,
        (1000., 720.),
        Env::new(false, 1.),
    );
    rt.poll = Some(|view, _, tx| view.poll(tx));
    let publish = |rt: &mut Runtime<RuneView>, step: &str| {
        for batch in batches[step].as_array().unwrap() {
            shared
                .0
                .lock()
                .scene
                .apply_batch(batch.as_array().unwrap())
                .unwrap();
        }
        rt.update(|view, tx| {
            view.refresh_with_focus(true, tx);
            tx.instant();
        });
        rt.frame(0.);
    };
    let id = |public: &str| {
        let node = shared.0.lock().scene.find_by_public_id(public).unwrap();
        format!("cvt-1-{node}")
    };
    let only_event = |public: &str, kind: &str| {
        let mut events = sink.0.lock();
        assert_eq!(events.len(), 1, "{public} {kind}: {events:?}");
        let event = events.pop().unwrap();
        assert_eq!(event.public_id.as_deref(), Some(public));
        assert_eq!(event.event_type, kind);
        event.value
    };
    publish(&mut rt, "mount");
    for (button, step) in [
        ("tab-overlays-btn", "overlays"),
        ("showcase-open-drawer-btn", "open"),
    ] {
        let (x, y) = rt.find(&id(button)).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.);
        only_event(button, "click");
        publish(&mut rt, step);
    }
    let handle = id("showcase-drawer-handle");
    let opener = id("showcase-open-drawer-btn");
    assert!(focused(&rt, &id("showcase-close-drawer-btn")));
    key(&mut rt, Key::Tab);
    assert!(focused(&rt, &handle));
    for width in [240., 1000.] {
        rt.set_viewport((width, 720.), 1.);
        rt.frame(0.);
        let track = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(&handle))
            .unwrap();
        assert_eq!(track.role, "slider");
        assert_eq!(
            track.accessible_name.as_deref(),
            Some("Slide left to close")
        );
        let [x, _, w, h] = track.visible;
        println!("viewport {width}: handle {:?}", track.visible);
        assert!(
            x >= 24. && x + w <= width - 24. && w >= 48. && h >= 48.,
            "{width}: {:?}",
            track.visible
        );
    }
    let panel = id("showcase-drawer");
    let started = BackGestureEvent::Started {
        touch_y: 44.,
        edge: BackSwipeEdge::Left,
    };
    let progress = |progress| BackGestureEvent::Progressed {
        progress,
        touch_y: 44.,
        edge: BackSwipeEdge::Left,
    };
    let rect = |rt: &Runtime<RuneView>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(&panel))
            .unwrap()
            .rect
    };
    let at_rest = rect(&rt);
    let original = frame(&mut rt);
    assert!(!rt.back_gesture(progress(0.2)), "no active system gesture");
    assert!(rt.back_gesture(started));
    for p in [0.25, 0.75, 0.5] {
        assert!(rt.back_gesture(progress(p)));
        rt.frame(0.);
        println!("system back {p}: {:?}", rect(&rt));
        assert_eq!(rect(&rt)[0], -at_rest[2] * p);
        assert!(sink.0.lock().is_empty());
    }
    assert!(frame(&mut rt) != original);
    assert!(rt.back_gesture(BackGestureEvent::Cancelled));
    rt.frame(0.);
    assert_eq!(rect(&rt), at_rest);
    assert!(frame(&mut rt) == original);
    assert!(focused(&rt, &handle));
    assert!(sink.0.lock().is_empty());
    assert!(!rt.back_gesture(BackGestureEvent::Cancelled));
    // Reusing the drawer key across publications cannot transfer a gesture.
    let owner = shared
        .0
        .lock()
        .scene
        .find_by_public_id("showcase-drawer")
        .unwrap();
    for (name, end) in [
        ("Renamed", BackGestureEvent::Committed),
        ("Restored", BackGestureEvent::Cancelled),
    ] {
        assert!(rt.back_gesture(started));
        assert!(rt.back_gesture(progress(0.5)));
        rt.frame(0.);
        assert_eq!(rect(&rt)[0], -at_rest[2] * 0.5);
        shared
            .0
            .lock()
            .scene
            .apply_batch(&[serde_json::json!(["attr", owner, "name", name])])
            .unwrap();
        rt.update(|view, tx| assert!(view.poll(tx)));
        rt.frame(0.);
        assert_eq!(rect(&rt), at_rest);
        assert!(rt.back_gesture(progress(0.8)));
        rt.frame(0.);
        assert_eq!(rect(&rt), at_rest);
        assert!(rt.back_gesture(end));
        rt.frame(0.);
        assert!(focused(&rt, &handle));
        assert!(sink.0.lock().is_empty());
        assert!(!rt.back_gesture(BackGestureEvent::Committed));
    }
    // The owner may decline a request. The handle must remain usable.
    key(&mut rt, Key::End);
    assert!(sink.0.lock().is_empty());
    key(&mut rt, Key::Home);
    let close_request = || {
        assert_eq!(
            only_event("showcase-drawer-handle", "change")
                .unwrap()
                .as_f64(),
            Some(0.)
        );
    };
    close_request();
    // Older Android can send a standalone commit. Rune then dispatches Escape.
    assert!(!rt.back_gesture(BackGestureEvent::Committed));
    key(&mut rt, Key::Escape);
    only_event("showcase-drawer", "dismiss");
    let (x, y) = rt.find(&handle).unwrap();
    let pixels =
        |rt: &mut Runtime<RuneView>| rt.capture_subtree_pixels(&handle).unwrap().rgba().to_vec();
    // The open side of the midpoint must not produce a change on release.
    rt.pointer_down(x + 100., y);
    rt.pointer_move(x + 1., y);
    rt.pointer_up(x + 1., y);
    rt.frame(0.);
    assert!(sink.0.lock().is_empty());
    for action in ["pointer", "escape", "reverse", "commit"] {
        rt.pointer_down(x + 100., y);
        rt.frame(0.);
        let before = pixels(&mut rt);
        rt.pointer_move(x - 100., y);
        rt.frame(0.);
        let preview = pixels(&mut rt);
        let changed = before
            .chunks_exact(4)
            .zip(preview.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 0, "preview did not change");
        println!("{action}: {changed} pixels changed during drag");
        assert!(sink.0.lock().is_empty());
        let end = match action {
            "pointer" => {
                rt.cancel_pointer();
                x - 100.
            }
            "escape" => {
                key(&mut rt, Key::Escape);
                x - 100.
            }
            "reverse" => x + 100.,
            "commit" => x - 1.,
            _ => unreachable!(),
        };
        rt.pointer_move(end, y);
        rt.pointer_up(end, y);
        rt.frame(0.);
        if action != "commit" {
            let events = sink.0.lock();
            assert!(events.is_empty(), "{action}: {events:?}");
            drop(events);
            assert!(pixels(&mut rt) == before, "{action} left a stale preview");
        }
    }
    close_request();
    // A real child press must still move focus. Start the panel test with
    // keyboard focus on the handle, away from the modal's default button.
    let close = id("showcase-close-drawer-btn");
    let (x, y) = rt.find(&close).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.);
    only_event("showcase-close-drawer-btn", "click");
    assert!(focused(&rt, &close));
    key(&mut rt, Key::Tab);
    panel_drag(&mut rt, &sink, &panel, &id("showcase-scroll-body"), &handle);
    only_event("showcase-drawer", "dismiss");
    key(&mut rt, Key::Home);
    close_request();
    rt.update(|view, _| view.motion().lock().reduce_motion.enabled = true);
    rt.pointer_down(280., 310.);
    rt.pointer_move(100., 310.);
    rt.frame(0.);
    rt.pointer_up(100., 310.);
    rt.frame(0.);
    only_event("showcase-drawer", "dismiss");
    assert_eq!(rt.find(&panel).unwrap().0, 160.);
    // Replace the publication while the controlled panel remains mounted.
    // The old pointer cannot dismiss even a panel with the same numeric key.
    rt.pointer_down(280., 310.);
    rt.pointer_move(100., 310.);
    rt.frame(0.);
    assert!(
        !rt.back_gesture(started),
        "panel drag already owns the offset"
    );
    shared
        .0
        .lock()
        .scene
        .apply_batch(&[serde_json::json!(["attr", owner, "name", "Updated drawer"])])
        .unwrap();
    rt.update(|view, tx| {
        view.refresh_with_focus(true, tx);
        tx.instant();
    });
    rt.frame(0.);
    rt.pointer_up(100., 310.);
    rt.frame(0.);
    assert!(sink.0.lock().is_empty());
    assert_eq!(rt.find(&panel).unwrap().0, 160.);
    // The owner accepts this predictive gesture with reduced motion on.
    assert!(rt.back_gesture(started));
    assert!(rt.back_gesture(progress(0.8)));
    rt.frame(0.);
    assert_eq!(rect(&rt), at_rest);
    assert!(rt.back_gesture(BackGestureEvent::Committed));
    rt.frame(0.);
    only_event("showcase-drawer", "dismiss");
    publish(&mut rt, "close");
    assert!(!rt.back_gesture(started));
    assert!(!rt.back_gesture(BackGestureEvent::Committed));
    assert!(sink.0.lock().is_empty());
    assert!(rt.find(&handle).is_none());
    assert!(focused(&rt, &opener));
}
