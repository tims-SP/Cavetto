//! CPU layout, raster and hit tests. These do not claim physical display evidence.
use super::*;
use cavetto_motion::ClockMode;
use cavetto_scene_mutation::{
    contract::{EventPhase, HostEvent},
    ui_backend::{publish_ui_host_state, UiEventSink, UiHostState},
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, RendererKind, Runtime};
use serde_json::{json, Value};
use std::sync::{mpsc::Sender, Arc};

#[derive(Default)]
struct Clicks(Mutex<Vec<(u64, EventPhase)>>);

impl UiEventSink for Clicks {
    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0.lock().extend(
            events
                .into_iter()
                .filter(|event| event.event_type == "click")
                .map(|event| (event.target_node_id, event.phase)),
        );
        Ok(())
    }
}

fn scene() -> Scene {
    let mut scene = Scene::default();
    let mut ops = vec![
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "panel", ""]),
        json!(["insert", 1, 2, null]),
        json!(["attr", 2, "width", 320]),
        json!(["attr", 2, "height", 100]),
        json!(["attr", 2, "background", "#ffffff"]),
        json!(["event", 2, "click", true]),
    ];
    for (id, name, left, width, color) in [
        (3, "thumb", 8, 40, "#ff0000"),
        (4, "detail", 228, 80, "#0000ff"),
    ] {
        ops.extend([
            json!(["create", id, "element", "panel", ""]),
            json!(["insert", 2, id, null]),
            json!(["attr", id, "id", name]),
            json!(["attr", id, "sharedId", "hero"]),
            json!(["attr", id, "position", "absolute"]),
            json!(["attr", id, "left", left]),
            json!(["attr", id, "top", 20]),
            json!(["attr", id, "width", width]),
            json!(["attr", id, "height", 48]),
            json!(["attr", id, "background", color]),
            json!(["event", id, "click", true]),
        ]);
    }
    ops.extend([
        json!(["create", 5, "element", "panel", ""]),
        json!(["insert", 3, 5, null]),
        json!(["attr", 5, "height", 12]),
        json!(["attr", 5, "width", 14]),
        json!(["attr", 5, "background", "#00ff00"]),
    ]);
    scene.apply_batch(&ops).unwrap();
    scene
}

fn transition(from: &str, to: &str) -> Value {
    json!(["motion",null,{"op":"shared_transition","session_id":"move","shared_id":"hero",
        "source_element_id":from,"target_element_id":to,"proxy_kind":"live_proxy","preset":{"preset":"smooth"}}])
}

fn build() -> (Runtime<RuneView>, Arc<Clicks>) {
    build_in(crate::view, (320., 100.))
}

fn build_in(
    root: fn(&RuneView, &mut rune::Cx<RuneView>) -> El,
    viewport: (f32, f32),
) -> (Runtime<RuneView>, Arc<Clicks>) {
    let shared = Arc::new((
        Mutex::new(UiHostState {
            scene: scene(),
            generation: 3,
            ..Default::default()
        }),
        Condvar::new(),
    ));
    let clicks = Arc::new(Clicks::default());
    let view = RuneView::new(shared, clicks.clone());
    view.motion()
        .lock()
        .clock
        .set_mode(ClockMode::DeterministicTest);
    let mut rt = Runtime::new(view, root, viewport, Env::new(false, 1.));
    rt.set_renderer_kind(RendererKind::Cpu);
    rt.frame(0.);
    crate::frame_drawn(&rt);
    (rt, clicks)
}

fn draw(rt: &mut Runtime<RuneView>, delta_ms: f64, changes: &[Value]) -> Vec<u8> {
    if !changes.is_empty() {
        let mut scene = rt.state.scene.clone();
        scene.apply_batch(changes).unwrap();
        publish_ui_host_state(&rt.state.shared, &scene, 3, |_| {});
    }
    rt.update(|view, tx| {
        view.refresh(true);
        view.motion().lock().advance_ms(delta_ms);
        view.refresh(true);
        tx.instant();
    });
    rt.frame(0.);
    crate::frame_drawn(rt);
    rt.capture_subtree_pixels("cavetto-surface")
        .unwrap()
        .rgba()
        .to_vec()
}

fn pixel(image: &[u8], x: usize, y: usize) -> &[u8] {
    let pos = (320 * y + x) * 4;
    &image[pos..pos + 3]
}

#[test]
fn actual_live_content_reflows_and_updates_but_never_captures_the_pointer() {
    let (mut rt, clicks) = build();
    let image = draw(&mut rt, 80., &[transition("thumb", "detail")]);
    assert_eq!(
        rt.state.drawn_live_proxies(),
        1,
        "{:?}",
        rt.state.motion().lock().diagnostics
    );
    let pixels: Vec<_> = (49..228)
        .filter(|x| pixel(&image, *x, 50) == [255, 0, 0])
        .collect();
    assert!(
        (41..80).contains(&pixels.len()),
        "observed red pixels: {pixels:?}"
    );
    let x = pixels[0] + 6;
    assert_eq!(pixel(&image, x, 26), [0, 255, 0]);
    assert_eq!(rt.state.shared.0.lock().painted_bounds[&3].x, 8.);
    rt.pointer_down(x as f32, 50.);
    rt.pointer_up(x as f32, 50.);
    rt.frame(0.);
    assert_eq!(*clicks.0.lock(), [(2, EventPhase::Target)]);
    let image = draw(&mut rt, 0., &[json!(["attr", 5, "background", "#ff00ff"])]);
    assert_eq!(pixel(&image, x, 26), [255, 0, 255]);
    let image = draw(&mut rt, 0., &[transition("detail", "thumb")]);
    assert_eq!(pixel(&image, x, 50), [0, 0, 255]);
    let image = draw(&mut rt, 2000., &[]);
    assert_eq!(rt.state.drawn_live_proxies(), 0);
    assert_eq!(pixel(&image, x, 50), [255, 255, 255]);
    assert_eq!(
        rt.state.motion().lock().sessions["move"].status,
        SessionStatus::Completed
    );
}

fn surface_origin(rt: &Runtime<RuneView>) -> [f32; 2] {
    let surface = rt
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(renderer::SURFACE_KEY))
        .unwrap();
    [surface.rect[0], surface.rect[1]]
}

#[test]
fn inset_surface_projects_in_local_space_but_keeps_window_hits_and_snapshots() {
    fn inset(view: &RuneView, cx: &mut rune::Cx<RuneView>) -> El {
        col()
            .w_full()
            .h_full()
            .pl(17.)
            .pt(40.)
            .child(crate::view(view, cx).grow(1.))
    }
    let (mut rt, clicks) = build_in(inset, (337., 140.));
    let image = draw(&mut rt, 80., &[transition("thumb", "detail")]);
    assert_eq!(surface_origin(&rt), [17., 40.]);
    let proxy = rt.state.motion().lock().sessions["move"]
        .proxy
        .as_ref()
        .unwrap()
        .bounds;
    let painted = rt
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref().is_some_and(|key| key.starts_with(PREFIX)))
        .unwrap();
    assert_eq!(proxy.y, 60.);
    for (actual, expected) in
        painted
            .rect
            .into_iter()
            .zip([proxy.x, proxy.y, proxy.width, proxy.height])
    {
        assert!((actual - expected).abs() < 1., "{actual} != {expected}");
    }
    let x = proxy.x.round() as usize - 17 + 6;
    assert_eq!(pixel(&image, x, 26), [0, 255, 0]);
    assert_eq!(pixel(&image, x, 50), [255, 0, 0]);
    let bounds = rt.state.shared.0.lock().painted_bounds[&3].clone();
    assert_eq!((bounds.x, bounds.y), (25., 60.));
    rt.pointer_down(28., 64.);
    rt.pointer_up(28., 64.);
    rt.frame(0.);
    // The panel also subscribes to click. It must receive only the
    // bubbled event, never a second independent activation.
    assert_eq!(
        *clicks.0.lock(),
        [(3, EventPhase::Target), (2, EventPhase::Bubble)]
    );
}

#[test]
fn stale_opt_in_duplicate_or_stateful_content_retires_only_this_proxy() {
    for invalid in [
        vec![json!(["attr", 3, "sharedId", "private"])],
        vec![json!(["attr", 4, "hidden", true])],
        vec![json!(["attr", 5, "id", "thumb"])],
        vec![
            json!(["create", 6, "element", "input", ""]),
            json!(["insert", 3, 6, null]),
        ],
    ] {
        let (mut rt, _) = build();
        draw(&mut rt, 60., &[transition("thumb", "detail")]);
        assert_eq!(rt.state.drawn_live_proxies(), 1);
        draw(&mut rt, 0., &invalid);
        assert_eq!(rt.state.drawn_live_proxies(), 0, "{invalid:?}");
        let motion = rt.state.motion();
        let domain = motion.lock();
        assert_eq!(domain.sessions["move"].status, SessionStatus::Evicted);
        assert_eq!(domain.diagnostics.len(), 1);
        assert_eq!(domain.diagnostics[0].code, "MOTION_PROXY_UNSUPPORTED");
    }
}

#[test]
fn delayed_workspace_cannot_replace_current_pixels_hit_target_or_proxy() {
    let (mut rt, clicks) = build();
    let original = rt.state.scene.clone();
    let mut shell = original.clone();
    shell
        .apply_batch(&[
            json!(["attr", 3, "left", 28]),
            transition("thumb", "detail"),
        ])
        .unwrap();
    let mut provider = Scene::default();
    provider
        .apply_batch(&[json!(["create", 1, "fragment", "", ""])])
        .unwrap();
    let current = shell
        .mount_surfaces(&[("detail", &provider, 1)], 3)
        .unwrap();
    publish_ui_host_state(&rt.state.shared, &current, 3, |_| {});
    let active = draw(&mut rt, 80., &[]);
    assert_eq!(rt.state.drawn_live_proxies(), 1);
    assert_eq!(pixel(&active, 12, 50), [255; 3]);

    let foreign = scene().mount_surfaces(&[], current.revision()).unwrap();
    for late in [original, foreign] {
        publish_ui_host_state(&rt.state.shared, &late, 3, |_| {});
        rt.update(|view, tx| {
            assert!(!view.refresh_with_focus(true, tx));
            tx.instant();
        });
        rt.frame(0.);
        crate::frame_drawn(&rt);
        assert!(rt.state.scene.same_snapshot(&current));
        assert_eq!(rt.state.drawn_live_proxies(), 1);
        assert_eq!(rt.state.shared.0.lock().painted_bounds[&3].x, 28.);
        let pixels = rt.capture_subtree_pixels("cavetto-surface").unwrap();
        assert!(
            pixels.rgba()[..] == active[..],
            "obsolete workspace changed the frame"
        );
    }
    // The old thumb occupied this point. The current hit belongs to the panel.
    publish_ui_host_state(&rt.state.shared, &current, 3, |_| {});
    rt.pointer_down(12., 50.);
    rt.pointer_up(12., 50.);
    rt.frame(0.);
    assert_eq!(*clicks.0.lock(), [(2, EventPhase::Target)]);
}

#[test]
fn an_independent_root_with_a_lower_revision_cannot_inherit_a_proxy() {
    let (mut rt, _) = build();
    draw(&mut rt, 60., &[transition("thumb", "detail")]);
    assert_eq!(rt.state.drawn_live_proxies(), 1);
    let replacement = scene();
    assert!(replacement.revision() < rt.state.scene.revision());
    publish_ui_host_state(&rt.state.shared, &replacement, 3, |_| {});
    draw(&mut rt, 0., &[]);
    assert!(rt.state.scene.same_snapshot(&replacement));
    assert_eq!(rt.state.drawn_live_proxies(), 0);
    assert!(rt.state.motion().lock().sessions.is_empty());
}

#[test]
fn old_projection_is_not_reused_by_the_next_generation() {
    let (mut rt, _) = build();
    draw(&mut rt, 60., &[transition("thumb", "detail")]);
    assert_eq!(rt.state.drawn_live_proxies(), 1);
    publish_ui_host_state(&rt.state.shared, &scene(), 4, |_| {});
    let image = draw(&mut rt, 0., &[]);
    assert_eq!(rt.state.drawn_live_proxies(), 0);
    assert!(rt.state.motion().lock().sessions.is_empty());
    assert!((49..228).all(|x| pixel(&image, x, 50) == [255, 255, 255]));
}

#[test]
fn a_shared_container_cannot_repaint_a_private_mount() {
    let (mut rt, _) = build();
    let mut scene = rt.state.scene.clone();
    scene
        .apply_batch(&[
            json!(["attr", 5, "id", "slot"]),
            transition("thumb", "detail"),
        ])
        .unwrap();
    let mut provider = Scene::default();
    provider
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "panel", ""]),
            json!(["insert", 1, 2, null]),
            json!(["attr", 2, "id", "thumb"]),
            json!(["attr", 2, "sharedId", "hero"]),
            json!(["attr", 2, "background", "#000000"]),
            json!(["attr", 2, "width", 12]),
            json!(["attr", 2, "height", 12]),
        ])
        .unwrap();
    let composed = scene
        .mount_surfaces(&[("slot", &provider, 1)], scene.revision() + 1)
        .unwrap();
    publish_ui_host_state(&rt.state.shared, &composed, 3, |_| {});
    let image = draw(&mut rt, 60., &[]);
    assert_eq!(rt.state.drawn_live_proxies(), 0);
    assert!((49..228).all(|x| pixel(&image, x, 50) == [255, 255, 255]));
    let domain = rt.state.motion();
    assert!(domain.lock().sessions["move"]
        .eviction_reason
        .as_ref()
        .is_some_and(|s| s.contains("mounted")));
}

#[test]
fn remounting_unregistered_children_retires_only_their_layout() {
    let (mut rt, _) = build();
    draw(&mut rt, 60., &[transition("thumb", "detail")]);
    let motion = rt.state.motion();
    let count = motion.lock().layout_snapshots.len();
    let original = motion.lock().sessions["move"].clone();
    assert!(motion.lock().layout_snapshots.contains_key("node-5"));
    for id in 6..30 {
        draw(
            &mut rt,
            0.,
            &[
                json!(["remove", 3, id - 1]),
                json!(["create", id, "element", "panel", ""]),
                json!(["insert", 3, id, null]),
                json!(["attr", id, "width", 14]),
                json!(["attr", id, "height", 12]),
            ],
        );
        let domain = motion.lock();
        assert_eq!(domain.layout_snapshots.len(), count);
        assert!(domain.layout_snapshots.contains_key(&format!("node-{id}")));
        assert!(!domain
            .layout_snapshots
            .contains_key(&format!("node-{}", id - 1)));
        let session = &domain.sessions["move"];
        assert_eq!(session.status, SessionStatus::Active);
        assert_eq!(session.source_snapshot, original.source_snapshot);
        assert_eq!(session.target_snapshot, original.target_snapshot);
        assert_eq!(rt.state.drawn_live_proxies(), 1);
    }
}

#[test]
fn partial_and_empty_layouts_keep_only_still_mounted_owners_in_each_view() {
    let (mut rt, clicks) = build();
    let mut other = Runtime::new(
        RuneView::new(rt.state.shared.clone(), clicks),
        crate::view,
        (320., 100.),
        Env::new(false, 1.),
    );
    other.set_renderer_kind(RendererKind::Cpu);
    other.frame(0.);
    crate::frame_drawn(&other);
    let motion = rt.state.motion();
    let thumb = motion.lock().layout_snapshots["thumb"].clone();
    draw(&mut rt, 0., &[json!(["attr", 3, "hidden", true])]);
    assert!(!rt
        .state
        .shared
        .0
        .lock()
        .local_bounds_by_node
        .contains_key(&3));
    assert_eq!(motion.lock().layout_snapshots["thumb"], thumb);
    draw(&mut rt, 0., &[json!(["attr", 3, "id", "renamed"])]);
    assert!(!motion.lock().layout_snapshots.contains_key("thumb"));
    assert!(!motion.lock().layout_snapshots.contains_key("renamed"));
    draw(&mut rt, 0., &[json!(["remove", 1, 2])]);
    assert!(motion.lock().layout_snapshots.is_empty());
    assert_eq!(other.state.motion().lock().layout_snapshots["thumb"], thumb);
    draw(&mut other, 0., &[]);
    assert!(other.state.motion().lock().layout_snapshots.is_empty());
}

#[test]
fn replacing_a_provider_card_cannot_reuse_its_layout_or_retire_the_shell_card() {
    let (mut rt, _) = build();
    let mut shell = rt.state.scene.clone();
    shell
        .apply_batch(&[json!(["attr", 5, "id", "slot"])])
        .unwrap();
    let mut provider = scene();
    let compose =
        |provider: &Scene, rev| shell.mount_surfaces(&[("slot", provider, 7)], rev).unwrap();
    publish_ui_host_state(&rt.state.shared, &compose(&provider, 3), 3, |_| {});
    draw(&mut rt, 0., &[]);
    let motion = rt.state.motion();
    let shell_card = motion.lock().layout_snapshots["thumb"].clone();
    assert!(motion
        .lock()
        .layout_snapshots
        .contains_key("@surface/7/thumb"));
    provider
        .apply_batch(&[
            json!(["remove", 2, 3]),
            json!(["create", 6, "element", "panel", ""]),
            json!(["attr", 6, "id", "thumb"]),
            json!(["attr", 6, "hidden", true]),
            json!(["insert", 2, 6, null]),
        ])
        .unwrap();
    publish_ui_host_state(&rt.state.shared, &compose(&provider, 4), 3, |_| {});
    draw(&mut rt, 0., &[]);
    let domain = motion.lock();
    assert!(!domain.layout_snapshots.contains_key("@surface/7/thumb"));
    assert!(!domain.layout_snapshots.contains_key("@surface/7/node-5"));
    assert!(domain.layout_snapshots.contains_key("@surface/7/detail"));
    assert_eq!(domain.layout_snapshots["thumb"], shell_card);
}

#[test]
fn replacing_either_endpoint_by_name_cannot_inherit_a_live_capture() {
    for (id, name) in [(3, "thumb"), (4, "detail")] {
        let (mut rt, _) = build();
        draw(&mut rt, 60., &[transition("thumb", "detail")]);
        assert_eq!(rt.state.drawn_live_proxies(), 1);
        draw(
            &mut rt,
            0.,
            &[
                json!(["remove", 2, id]),
                json!(["create", 6, "element", "panel", ""]),
                json!(["insert", 2, 6, null]),
                json!(["attr", 6, "id", name]),
                json!(["attr", 6, "sharedId", "hero"]),
                json!(["attr", 6, "width", 32]),
                json!(["attr", 6, "height", 24]),
            ],
        );
        assert_eq!(rt.state.drawn_live_proxies(), 0);
        {
            let motion = rt.state.motion();
            let domain = motion.lock();
            assert_eq!(domain.sessions["move"].status, SessionStatus::Evicted);
            assert_eq!(domain.diagnostics.len(), 1);
            assert_eq!(domain.diagnostics[0].code, "MOTION_PROXY_UNSUPPORTED");
            assert_eq!(domain.layout_snapshots[name].rect.width, 32.);
        }
        // A fresh explicit request may use the replacement's own layout.
        draw(&mut rt, 0., &[transition("thumb", "detail")]);
        assert_eq!(rt.state.drawn_live_proxies(), 1);
    }
}

#[test]
fn removing_the_source_evicts_the_visible_layer_without_a_late_repaint() {
    let (mut rt, _) = build();
    draw(&mut rt, 60., &[transition("thumb", "detail")]);
    assert_eq!(rt.state.drawn_live_proxies(), 1);
    let image = draw(&mut rt, 0., &[json!(["remove", 2, 3])]);
    assert!((8..228).all(|x| pixel(&image, x, 50) == [255, 255, 255]));
    assert_eq!(rt.state.drawn_live_proxies(), 0);
    assert_eq!(
        rt.state.motion().lock().sessions["move"].status,
        SessionStatus::Evicted
    );
}

#[test]
fn moving_the_surface_mid_transition_keeps_the_same_window_sample_and_live_pixels() {
    thread_local! {
        static INSET: std::cell::Cell<[f32; 2]> = const { std::cell::Cell::new([12., 28.]) };
    }
    fn inset(view: &RuneView, cx: &mut rune::Cx<RuneView>) -> El {
        let [x, y] = INSET.get();
        col()
            .w_full()
            .h_full()
            .pl(x)
            .pt(y)
            .child(crate::view(view, cx).size(320., 100.))
    }
    let (mut rt, _) = build_in(inset, (352., 132.));
    draw(&mut rt, 80., &[transition("thumb", "detail")]);
    let sample = rt.state.motion().lock().sessions["move"]
        .proxy
        .as_ref()
        .unwrap()
        .bounds;
    for origin in [[2., 6.], [24., 16.], [12., 28.]] {
        INSET.set(origin);
        let image = draw(&mut rt, 0., &[]);
        assert_eq!(surface_origin(&rt), origin);
        let session = rt.state.motion().lock().sessions["move"].clone();
        assert_eq!(rt.state.drawn_live_proxies(), 1);
        assert_eq!(session.proxy.unwrap().bounds, sample);
        let target = session.target_snapshot.unwrap().rect;
        assert_eq!([target.x, target.y], [origin[0] + 228., origin[1] + 20.]);
        let layer = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref().is_some_and(|k| k.starts_with(PREFIX)))
            .unwrap();
        assert!(
            (layer.rect[0] - sample.x).abs() < 1. && (layer.rect[1] - sample.y).abs() < 1.,
            "origin {origin:?}, painted {:?}, motion {sample:?}",
            layer.rect
        );
        let x = (sample.x - origin[0]).round() as usize + 6;
        let y = (sample.y - origin[1]).round() as usize + 6;
        assert_eq!(pixel(&image, x, y), [0, 255, 0]);
    }
    draw(&mut rt, 2000., &[]);
    assert_eq!(rt.state.drawn_live_proxies(), 0);
}

#[test]
fn a_new_transition_uses_the_current_parent_inset_after_layout_moves() {
    thread_local! {
        static TOP: std::cell::Cell<f32> = const { std::cell::Cell::new(40.) };
    }
    fn inset(view: &RuneView, cx: &mut rune::Cx<RuneView>) -> El {
        col()
            .w_full()
            .h_full()
            .pt(TOP.get())
            .child(crate::view(view, cx).h(100.))
    }
    let (mut rt, _) = build_in(inset, (320., 140.));
    for top in [40., 16., 40.] {
        TOP.set(top);
        draw(&mut rt, 0., &[]);
        assert_eq!(surface_origin(&rt), [0., top]);
        assert_eq!(rt.state.shared.0.lock().painted_bounds[&3].y, top + 20.);
        let image = draw(&mut rt, 80., &[transition("thumb", "detail")]);
        let proxy = rt.state.motion().lock().sessions["move"]
            .proxy
            .as_ref()
            .unwrap()
            .bounds;
        let painted = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref().is_some_and(|key| key.starts_with(PREFIX)))
            .unwrap();
        assert_eq!(proxy.y, top + 20.);
        assert!((painted.rect[1] - proxy.y).abs() < 1.);
        assert_eq!(pixel(&image, proxy.x.round() as usize + 6, 26), [0, 255, 0]);
        draw(&mut rt, 2000., &[]);
        assert_eq!(rt.state.drawn_live_proxies(), 0);
    }
}

#[test]
fn rejected_parent_does_not_reserve_an_independent_child_projection() {
    let (mut rt, _) = build();
    draw(
        &mut rt,
        0.,
        &[
            json!(["attr", 5, "id", "mark"]),
            json!(["attr", 5, "sharedId", "icon"]),
            json!(["create", 6, "element", "panel", ""]),
            json!(["attr", 6, "id", "enlarged"]),
            json!(["attr", 6, "sharedId", "icon"]),
            json!(["attr", 6, "width", 24]),
            json!(["attr", 6, "height", 24]),
            json!(["insert", 4, 6, null]),
            // The parent is ineligible, but the green mark has no editor.
            json!(["create", 7, "element", "input", ""]),
            json!(["insert", 3, 7, null]),
        ],
    );
    let mut child = transition("mark", "enlarged");
    child[2]["shared_id"] = json!("icon");
    child[2]["session_id"] = json!("zoom");
    let image = draw(
        &mut rt,
        80.,
        &[transition("thumb", "detail"), child.clone()],
    );
    let motion = rt.state.motion();
    let domain = motion.lock();
    assert_eq!(domain.sessions["move"].status, SessionStatus::Evicted);
    assert_eq!(rt.state.drawn_live_proxies(), 1, "{:?}", domain.diagnostics);
    assert_eq!(domain.diagnostics.len(), 1);
    let rect = domain.sessions["zoom"].proxy.as_ref().unwrap().bounds;
    let x = rect.x.round() as usize + 6;
    assert!((49..228).contains(&x));
    assert_eq!(pixel(&image, x, 26), [0, 255, 0]);
    drop(domain);

    // Once the parent is eligible, the child cannot be copied a second time.
    draw(
        &mut rt,
        0.,
        &[
            json!(["remove", 3, 7]),
            transition("thumb", "detail"),
            child,
        ],
    );
    let domain = motion.lock();
    assert_eq!(rt.state.drawn_live_proxies(), 1);
    assert_eq!(domain.sessions["zoom"].status, SessionStatus::Evicted);
    assert!(domain.sessions["move"].proxy.is_some());
}

#[test]
fn moving_parent_keeps_a_partly_visible_proxy_at_its_window_sample() {
    thread_local! {
        static TOP: std::cell::Cell<f32> = const { std::cell::Cell::new(16.) };
    }
    fn inset(view: &RuneView, cx: &mut rune::Cx<RuneView>) -> El {
        col()
            .w_full()
            .h_full()
            .pt(TOP.get())
            .child(crate::view(view, cx).size(320., 100.))
    }
    let (mut rt, clicks) = build_in(inset, (320., 116.));
    draw(
        &mut rt,
        0.,
        &[json!(["attr", 3, "top", 76]), json!(["attr", 4, "top", 76])],
    );
    draw(&mut rt, 80., &[transition("thumb", "detail")]);
    let sample = rt.state.motion().lock().sessions["move"]
        .proxy
        .as_ref()
        .unwrap()
        .bounds;
    assert_eq!((sample.y, sample.height), (92., 48.));
    let x = sample.x.round() as usize + 6;
    assert!((49..228).contains(&x));
    for top in [8., 16.] {
        TOP.set(top);
        let image = draw(&mut rt, 0., &[]);
        assert_eq!(surface_origin(&rt), [0., top]);
        assert_eq!(rt.state.drawn_live_proxies(), 1);
        let layer = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref().is_some_and(|key| key.starts_with(PREFIX)))
            .unwrap();
        for (actual, expected) in
            layer
                .rect
                .into_iter()
                .zip([sample.x, sample.y, sample.width, sample.height])
        {
            assert!((actual - expected).abs() < 1., "{actual} != {expected}");
        }
        assert_eq!(
            rt.state.shared.0.lock().painted_bounds[&3].height,
            116. - top - 76.
        );
        assert_eq!(pixel(&image, x, 86 - top as usize), [255; 3]);
        assert_eq!(pixel(&image, x, 106 - top as usize), [255, 0, 0]);
        rt.pointer_down(x as f32, 106.);
        rt.pointer_up(x as f32, 106.);
        rt.frame(0.);
        assert_eq!(
            std::mem::take(&mut *clicks.0.lock()),
            [(2, EventPhase::Target)]
        );
    }
    draw(&mut rt, 2000., &[]);
    assert_eq!(rt.state.drawn_live_proxies(), 0);
}
