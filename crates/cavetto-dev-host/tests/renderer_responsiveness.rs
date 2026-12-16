//! Two independent GPUI roots in one test window. Virtual motion time is
//! intentionally separate from elapsed Host time and display timing.
#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]

use cavetto_foundation_app::{Workspace, BOARD, FEED};
use cavetto_gpui_host_renderer::{render_scene_tree, HostStateTable};
use cavetto_motion::*;
use cavetto_scene_mutation::Scene;
use gpui::{
    div, point, prelude::*, px, Context, Modifiers, TestAppContext, TestDispatcher, Window,
};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

fn spring(velocity: f32, to: f32) -> MotionTrackDescriptor {
    MotionTrackDescriptor {
        track_id: "action".into(),
        identity: MotionIdentity {
            scene_id: "local".into(),
            element_id: "card".into(),
            scope_id: None,
            shared_id: None,
        },
        channel: MotionPropertyChannel::Left,
        driver: DriverKind::Spring {
            preset: SpringPreset::Snappy,
        },
        from: MotionValue::Scalar { value: 0. },
        to: MotionValue::Scalar { value: to },
        initial_velocity: vec![velocity],
        interruption: InterruptionPolicy::RetargetPreserveVelocity,
        composition: CompositionRule::Replace,
        priority: 0,
        delay_ms: 0,
        repeat_count: None,
        auto_reverse: false,
        reduce_motion_fallback: None,
        declared_fallback: None,
        group_id: None,
        source: None,
    }
}

#[test]
fn release_velocity_and_retarget_follow_elapsed_time_across_cadences() {
    fn sample(steps: &[f64], velocity: f32) -> f32 {
        let mut motion = MotionDomain::default();
        motion.clock.set_mode(ClockMode::DeterministicTest);
        motion.submit_track(spring(velocity, 110.)).unwrap();
        for dt in steps {
            motion.advance_ms(*dt);
        }
        let MotionValue::Scalar { value } = motion.tracks["action"].current_value else {
            panic!()
        };
        for target in [40., 120., 30., 90.] {
            let before = motion.tracks["action"].clone();
            motion.submit_track(spring(0., target)).unwrap();
            let after = &motion.tracks["action"];
            assert_eq!(before.current_velocity, after.current_velocity);
            assert_eq!(before.current_value, after.current_value);
            motion.advance_ms(24.);
        }
        motion.advance_ms(2000.);
        assert!(!motion.needs_frame());
        value
    }
    let regular = sample(&[16.; 6], 0.);
    let high = sample(&[8.; 12], 0.);
    let mixed = sample(&[16., 16., 8., 8., 16., 16., 8., 8.], 0.);
    assert_eq!((regular, regular), (high, mixed));
    assert!(sample(&[16.; 6], 300.) > regular);
    assert!(sample(&[16.; 6], -300.) < regular);
}

fn scene() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "panel", ""]),
            json!(["attr", 2, "width", 120]),
            json!(["attr", 2, "height", 80]),
            json!(["attr", 2, "overflow", "hidden"]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "button", ""]),
            json!(["attr", 3, "position", "absolute"]),
            json!(["attr", 3, "id", "card"]),
            json!(["attr", 3, "sharedId", "article"]),
            json!(["attr", 3, "top", 10]),
            json!(["attr", 3, "width", 60]),
            json!(["attr", 3, "height", 40]),
            json!(["event", 3, "click", true]),
            json!(["insert", 2, 3, null]),
        ])
        .unwrap();
    scene
}

struct Root {
    scene: Scene,
    state: Rc<RefCell<HostStateTable>>,
    events: Rc<RefCell<Vec<u64>>>,
}
struct Pair {
    panels: Rc<[Root; 2]>,
    mounted: usize,
}
impl Render for Pair {
    fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = div().flex().size_full();
        for (index, root) in self.panels.iter().take(self.mounted).enumerate() {
            let sink = root.events.clone();
            let tree = render_scene_tree(
                &root.scene,
                root.state.clone(),
                "window".into(),
                Rc::new(move |chain| {
                    sink.borrow_mut()
                        .extend(chain.iter().map(|e| e.target_node_id))
                }),
                win,
                cx,
            );
            row = row.child(div().id(index).w(px(240.)).h(px(120.)).child(tree));
        }
        row
    }
}

#[test]
fn simultaneous_roots_share_only_declared_geometry_and_route_moving_hits() {
    let temp = std::env::temp_dir().join(format!("cavetto-pair-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp).unwrap();
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/foundation/feed.xml");
    let mut apps = Workspace::open(&temp.join("private"), &fixture, &temp).unwrap();
    let apps_pair = [FEED, BOARD].map(|name| apps.subject(name).unwrap());
    let host = apps.presentation();
    let mounts = apps_pair
        .clone()
        .map(|owner| host.mount(&owner, scene(), true).unwrap());
    let panels = Rc::new(mounts.map(|id| {
        let mut state = HostStateTable::new();
        state
            .motion_domain
            .clock
            .set_mode(ClockMode::DeterministicTest);
        state.motion_domain.submit_track(spring(0., 120.)).unwrap();
        Root {
            scene: host.scene(id).unwrap().clone(),
            state: Rc::new(RefCell::new(state)),
            events: Default::default(),
        }
    }));
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (view, win) = app.add_window_view(|_, _| Pair {
        panels: panels.clone(),
        mounted: 2,
    });
    let start = Instant::now();
    for _ in 0..6 {
        for root in panels.iter() {
            root.state.borrow_mut().motion_domain.advance_ms(16.);
        }
        win.update(|w, _| w.refresh());
        win.run_until_parked();
    }
    println!("IR18 six paired GPUI test refreshes {:?}", start.elapsed());
    let mut overlay = MotionDomain::default();
    for (index, root) in panels.iter().enumerate() {
        let scene = host.scene(mounts[index]).unwrap();
        let hs = root.state.borrow();
        assert_eq!(hs.reconciliations, 1);
        assert!(hs.shared_bounds(scene, 3, "private", "x").is_none());
        assert!(hs
            .shared_bounds(&panels[1 - index].scene, 3, "article", "x")
            .is_none());
        let snapshot = hs
            .shared_bounds(scene, 3, "article", ["src", "dst"][index])
            .unwrap();
        let x = snapshot.rect.x;
        let y = snapshot.rect.y + 10.;
        let clip = hs.bounds_by_node[&2].x + 120.;
        assert!(
            x < clip && x + snapshot.rect.width > clip,
            "expected partially clipped button {x} {clip}"
        );
        overlay.update_layout_snapshot(snapshot);
        drop(hs);
        win.simulate_click(point(px(clip + 2.), px(y)), Modifiers::none());
        assert!(
            root.events.borrow().is_empty(),
            "click outside clip escaped"
        );
        win.simulate_click(point(px(x + 2.), px(y)), Modifiers::none());
        assert_eq!(*root.events.borrow(), vec![3]);
        assert_eq!(
            host.route(mounts[index], scene.revision(), 3, "click")
                .unwrap(),
            &apps_pair[index]
        );
        host.focus(mounts[index], 3).unwrap();
        assert_eq!(host.focused(), Some((mounts[index], 3)));
        assert!(win.update(|window, _| root.state.borrow().entries[&3]
            .focus_handle
            .is_focused(window)));
    }
    overlay
        .start_shared_transition(
            "nav",
            "article",
            "src",
            "dst",
            ProxyKind::LiveProxy,
            SpringPreset::Smooth,
        )
        .unwrap();
    overlay.advance_ms(40.);
    assert_eq!(overlay.presentation_snapshot().proxies.len(), 1);
    let before = overlay.presentation_snapshot().proxies[0].bounds;
    overlay
        .start_shared_transition(
            "nav",
            "article",
            "dst",
            "src",
            ProxyKind::LiveProxy,
            SpringPreset::Smooth,
        )
        .unwrap();
    overlay.advance_ms(0.);
    assert_eq!(overlay.presentation_snapshot().proxies[0].bounds, before);
    assert!(host.unmount(mounts[1]));
    overlay.evict_virtualized_element("dst", "target unmounted");
    assert!(overlay.presentation_snapshot().proxies.is_empty());
    assert!(host.scene(mounts[1]).is_err());
    assert!(host.scene(mounts[0]).is_ok());
    // The trusted Host applies Core's restored focus when withdrawing the
    // destination. Enabling reduced Motion must not steal it or issue a click.
    let (owner, node) = host.focused().unwrap();
    assert_eq!(owner, mounts[0]);
    let focus = {
        let mut state = panels[0].state.borrow_mut();
        state.motion_domain.submit_track(spring(0., 10.)).unwrap();
        state.reduce_motion_override = Some(true);
        state.entries[&node].focus_handle.clone()
    };
    win.update(|window, cx| {
        view.update(cx, |v, _| v.mounted = 1);
        window.focus(&focus, cx);
        window.refresh();
    });
    win.run_until_parked();
    {
        let mut state = panels[0].state.borrow_mut();
        assert!(state.reduce_motion);
        state.motion_domain.advance_ms(0.);
        assert!(!state.motion_domain.needs_frame());
        assert_eq!(
            state.motion_domain.tracks["action"].current_value,
            MotionValue::Scalar { value: 10. }
        );
    }
    win.update(|window, _| window.refresh());
    win.run_until_parked();
    assert!(win.update(|window, _| focus.is_focused(window)));
    let focused = panels[0].state.borrow().bounds_by_node[&3].clone();
    win.update(|window, cx| window.blur(cx));
    win.run_until_parked();
    let blurred = panels[0].state.borrow().bounds_by_node[&3].clone();
    println!("IR20 focused {focused:?} blurred {blurred:?}");
    assert_eq!(blurred.x, 10.);
    assert_eq!(focused.x, blurred.x);
    assert_eq!(focused.width, blurred.width);
    win.update(|window, cx| window.focus(&focus, cx));
    win.run_until_parked();
    assert_eq!(*panels[0].events.borrow(), vec![3]);
    win.simulate_keystrokes("enter");
    assert_eq!(*panels[0].events.borrow(), vec![3, 3]);
    assert_eq!(*panels[1].events.borrow(), vec![3]);
    drop(apps);
    std::fs::remove_dir_all(&temp).unwrap();
}
