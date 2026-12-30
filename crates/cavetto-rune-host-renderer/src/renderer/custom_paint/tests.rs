//! Real CPU frames and hit tests. Window evidence is collected separately.
use super::*;
use crate::RuneView;
use cavetto_motion::ClockMode;
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{publish_ui_host_state, UiEventSink, UiHostState},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, RendererKind, Runtime};
use serde_json::json;
use std::sync::{mpsc::Sender, Arc};

#[derive(Default)]
struct Clicks(Mutex<Vec<u64>>);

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
                .filter(|e| e.event_type == "click")
                .map(|e| e.target_node_id),
        );
        Ok(())
    }
}

fn build(commands: Value) -> (Runtime<RuneView>, Arc<Clicks>) {
    build_named("custom_paint", commands)
}

fn build_named(name: &str, commands: Value) -> (Runtime<RuneView>, Arc<Clicks>) {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["insert", 1, 2, null]),
            json!(["attr", 2, "width", 200]),
            json!(["attr", 2, "height", 180]),
            json!(["attr", 2, "background", "#ffffff"]),
            json!(["create", 3, "element", name, ""]),
            json!(["attr", 3, "id", "painting"]),
            json!(["attr", 3, "paintCommands", commands]),
            json!(["event", 3, "click", true]),
            json!(["insert", 2, 3, null]),
        ])
        .unwrap();
    let host = UiHostState {
        scene,
        generation: 1,
        ..Default::default()
    };
    let clicks = Arc::new(Clicks::default());
    let state = RuneView::new(Arc::new((Mutex::new(host), Condvar::new())), clicks.clone());
    state
        .motion()
        .lock()
        .clock
        .set_mode(ClockMode::DeterministicTest);
    let mut rt = Runtime::new(state, crate::view, (200., 180.), Env::new(false, 1.));
    rt.set_renderer_kind(RendererKind::Cpu);
    rt.frame(0.);
    crate::frame_drawn(&rt);
    (rt, clicks)
}

fn pixels(rt: &mut Runtime<RuneView>) -> Vec<u8> {
    let frame = rt.capture_subtree_pixels("cavetto-surface").unwrap();
    assert_eq!(frame.size(), (200, 180));
    frame.rgba().to_vec()
}

fn rgb(frame: &[u8], x: usize, y: usize) -> &[u8] {
    let pos = (y * 200 + x) * 4;
    &frame[pos..pos + 3]
}

#[test]
fn default_bounds_order_and_click_target() {
    let red = json!({"r":1,"g":0,"b":0,"a":1});
    let blue = json!({"r":0,"g":0,"b":1,"a":1});
    let (mut rt, clicks) = build(json!([
        {"kind":"rect","x":10,"y":10,"w":80,"h":50,"radius":10,"color":red},
        {"kind":"line","x1":12,"y1":155,"x2":180,"y2":155,"width":4,"color":blue},
        {"kind":"text","x":16,"y":14,"text":"Overlay","size":18,"color":blue},
        {"kind":"rect","x":10,"y":12,"w":25,"h":36,"color":red},
        {"kind":"rect","x":120,"y":152,"w":24,"h":24,"color":red},
    ]));
    let bounds = rt.state.shared.0.lock().painted_bounds[&3].clone();
    assert_eq!((bounds.width, bounds.height), (200., 160.));
    let frame = pixels(&mut rt);
    assert_eq!(rgb(&frame, 10, 10), [255; 3]);
    assert_eq!(rgb(&frame, 20, 20), [255, 0, 0]);
    assert_eq!(rgb(&frame, 45, 155), [0, 0, 255]);
    assert_eq!(rgb(&frame, 122, 158), [255, 0, 0]);
    assert_eq!(rgb(&frame, 122, 161), [255; 3]);
    let ink = |x: usize| (15..46).any(|y| rgb(&frame, x, y)[2] > 110);
    assert!((16..34).all(|x| !ink(x)));
    assert!((35..85).any(ink));
    rt.pointer_down(36., 26.);
    rt.pointer_up(36., 26.);
    rt.frame(0.);
    assert_eq!(*clicks.0.lock(), [3]);
}

#[test]
fn fill_holes_beziers_stroke_caps_and_dashes() {
    let c = json!({"r":0,"g":0,"b":0,"a":1});
    let (mut rt, _) = build(json!([
        {"kind":"path","color":c,"fill":true,"fill_rule":"evenodd","stroke_width":4,
         "line_join":"bevel","ops":[
            {"op":"move_to","x":10,"y":10},{"op":"line_to","x":90,"y":10},
            {"op":"line_to","x":90,"y":90},{"op":"line_to","x":10,"y":90},{"op":"close"},
            {"op":"move_to","x":30,"y":30},{"op":"line_to","x":70,"y":30},
            {"op":"line_to","x":70,"y":70},{"op":"line_to","x":30,"y":70},{"op":"close"}]},
        {"kind":"path","color":c,"line_cap":"square","line_join":"round","stroke_width":6,
            "ops":[{"op":"move_to","x":100,"y":60},
                {"op":"curve_to","x":140,"y":60,"cx":120,"cy":20},
                {"op":"cubic_to","x":180,"y":60,"cp1x":140,"cp1y":100,"cp2x":180,"cp2y":100}]},
        {"kind":"path","color":c,"line_cap":"butt","dash":[10,10],
         "ops":[{"op":"move_to","x":10,"y":120},{"op":"line_to","x":190,"y":120}]}
    ]));
    let frame = pixels(&mut rt);
    let dark = |x, y| rgb(&frame, x, y)[0] < 64;
    assert!(dark(9, 50));
    assert!(dark(20, 50));
    assert!(!dark(50, 50));
    assert!(dark(120, 40));
    assert!(dark(160, 90));
    assert!(dark(15, 120));
    assert!(!dark(25, 120));
    assert!(dark(35, 120));
}

fn clipped_paint(name: &str, width: u32, height: u32) -> (Runtime<RuneView>, Arc<Clicks>) {
    let (mut rt, clicks) = build_named(
        name,
        json!([
            {"kind":"rect","x":0,"y":0,"w":200,"h":160,"color":{"r":1,"g":0,"b":0,"a":1}},
            {"kind":"rect","x":52,"y":36,"w":12,"h":12,"color":{"r":0,"g":0,"b":1,"a":1}}
        ]),
    );
    let before = pixels(&mut rt);
    assert_eq!(rgb(&before, 20, 40), [255, 0, 0], "{name}");
    assert_eq!(rgb(&before, 56, 40), [0, 0, 255], "{name}");
    let rect =
        |x: u32, y: u32| json!({"kind":"clip_rect","x":x,"y":y,"width":width,"height":height});
    let mut scene = rt.state.scene.clone();
    scene
        .apply_batch(&[json!(["motion",3,{"op":"submit_track","track":{
            "track_id":"paint-clip","identity":{"scene_id":"main","element_id":"painting"},
            "channel":"clip_rect","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
            "from":rect(20, 10),"to":rect(60, 50)
        }}])])
        .unwrap();
    publish_ui_host_state(&rt.state.shared, &scene, 1, |_| {});
    rt.update(|view, tx| {
        view.refresh(true);
        view.motion().lock().advance_ms(100.);
        view.refresh(true);
        tx.instant();
    });
    rt.frame(0.);
    crate::frame_drawn(&rt);
    let view = &rt.state;
    assert!(
        view.stream
            .has_clip_rect(&view.scene, view.scene.node(3).unwrap()),
        "{name}: missing active clip_rect sample"
    );
    (rt, clicks)
}

fn assert_paint_press(
    rt: &mut Runtime<RuneView>,
    clicks: &Clicks,
    down: [f32; 2],
    up: [f32; 2],
    expected: &[u64],
) {
    rt.pointer_down(down[0], down[1]);
    rt.frame(0.);
    assert!(clicks.0.lock().is_empty(), "down {down:?}");
    rt.pointer_up(up[0], up[1]);
    rt.frame(0.);
    let actual = std::mem::take(&mut *clicks.0.lock());
    assert_eq!(actual.as_slice(), expected, "down {down:?}, up {up:?}");
}

#[test]
fn paint_clip_keeps_local_ink_and_checks_both_press_points() {
    for name in ["custom_paint", "custom-paint", "canvas", "chart"] {
        let (mut rt, clicks) = clipped_paint(name, 80, 60);
        let frame = pixels(&mut rt);
        // At 100 ms the local mask is [40, 120) by [30, 90).
        for (x, y, color) in [
            (38, 40, [255; 3]),
            (42, 40, [255, 0, 0]),
            (56, 40, [0, 0, 255]),
            (96, 70, [255, 0, 0]),
            (118, 40, [255, 0, 0]),
            (122, 40, [255; 3]),
            (70, 28, [255; 3]),
            (70, 32, [255, 0, 0]),
            (70, 88, [255, 0, 0]),
            (70, 92, [255; 3]),
        ] {
            assert_eq!(rgb(&frame, x, y), color, "{name} ({x},{y})");
        }
        let inside = [42., 40.];
        let outside = [38., 40.];
        assert_paint_press(&mut rt, &clicks, outside, outside, &[]);
        assert_paint_press(&mut rt, &clicks, outside, inside, &[]);
        assert_paint_press(&mut rt, &clicks, inside, outside, &[]);
        assert_paint_press(&mut rt, &clicks, inside, inside, &[3]);
        assert_paint_press(&mut rt, &clicks, [56., 40.], [56., 40.], &[3]);
        for point in [[120., 40.], [70., 90.], [70., 28.]] {
            assert_paint_press(&mut rt, &clicks, point, point, &[]);
        }
    }
}

#[test]
fn empty_paint_clip_hides_ink_and_rejects_clicks() {
    for (width, height) in [(0, 60), (80, 0)] {
        let (mut rt, clicks) = clipped_paint("custom_paint", width, height);
        let frame = pixels(&mut rt);
        for (x, y) in [(40, 30), (56, 40), (96, 70), (20, 40)] {
            assert_eq!(rgb(&frame, x, y), [255; 3], "{width}x{height} ({x},{y})");
            let point = [x as f32, y as f32];
            assert_paint_press(&mut rt, &clicks, point, point, &[]);
        }
    }
}

fn update_paint(rt: &mut Runtime<RuneView>, batch: &[Value]) {
    let mut scene = rt.state.scene.clone();
    scene.apply_batch(batch).unwrap();
    publish_ui_host_state(&rt.state.shared, &scene, 1, |_| {});
    rt.update(|view, tx| {
        view.refresh(true);
        tx.instant();
    });
    rt.frame(0.);
    crate::frame_drawn(rt);
}

#[test]
fn a_wide_mask_cannot_leave_unclickable_overflow_outside_its_owner() {
    let (mut rt, clicks) = build_named("panel", json!([]));
    update_paint(
        &mut rt,
        &[
            json!(["event", 3, "click", false]),
            json!(["attr", 3, "width", 40]),
            json!(["attr", 3, "height", 40]),
            json!(["create", 4, "element", "button", ""]),
            json!(["attr", 4, "width", 120]),
            json!(["attr", 4, "height", 40]),
            json!(["attr", 4, "background", "#ff0000"]),
            json!(["event", 4, "click", true]),
            json!(["insert", 3, 4, null]),
        ],
    );
    let outside = [80., 12.];
    assert_eq!(rgb(&pixels(&mut rt), 80, 12), [255, 0, 0]);
    assert_paint_press(&mut rt, &clicks, outside, outside, &[4]);
    let rect = |w: u32| json!({"kind":"clip_rect","x":0,"y":0,"width":w,"height":40});
    update_paint(
        &mut rt,
        &[json!(["motion",3,{"op":"submit_track","track":{
            "track_id":"wide-clip","identity":{"scene_id":"main","element_id":"painting"},
            "channel":"clip_rect","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
            "from":rect(120),"to":rect(100)
        }}])],
    );
    let frame = pixels(&mut rt);
    assert_eq!(rgb(&frame, 80, 12), [255; 3]);
    assert_eq!(rgb(&frame, 24, 12), [255, 0, 0]);
    assert_paint_press(&mut rt, &clicks, outside, outside, &[]);
    assert_paint_press(&mut rt, &clicks, [24., 12.], [24., 12.], &[4]);
    update_paint(
        &mut rt,
        &[json!(["motion",3,{"op":"control_track","track_id":"wide-clip","action":"cancel"}])],
    );
    assert_eq!(rgb(&pixels(&mut rt), 80, 12), [255, 0, 0]);
    assert_paint_press(&mut rt, &clicks, outside, outside, &[4]);
}

#[test]
fn complex_label_clip_checks_child_pixels_both_press_points_and_cancel() {
    let (mut rt, clicks) = build_named("label", json!([]));
    update_paint(
        &mut rt,
        &[
            json!(["attr", 3, "width", 160]),
            json!(["attr", 3, "height", 40]),
            json!(["create", 4, "element", "panel", ""]),
            json!(["attr", 4, "width", 160]),
            json!(["attr", 4, "height", 40]),
            json!(["attr", 4, "background", "#ff0000"]),
            json!(["insert", 3, 4, null]),
        ],
    );
    assert_element_clip(rt, clicks, true);
}

#[test]
fn standalone_label_clip_checks_both_press_points_and_cancel() {
    for name in ["label", "text", "span", "paragraph", "p"] {
        let (mut rt, clicks) = build_named(name, json!([]));
        update_paint(
            &mut rt,
            &[
                json!(["attr", 3, "label", "Standalone label"]),
                json!(["attr", 3, "width", 160]),
                json!(["attr", 3, "height", 40]),
            ],
        );
        assert_element_clip(rt, clicks, false);
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn standalone_image_clip_checks_pixels_both_press_points_and_cancel() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let png = rune::FramePixels {
        width: 2,
        height: 1,
        scale: 1.,
        rgba: [255u8, 0, 0, 255].repeat(2).into(),
    }
    .to_png()
    .expect("encode test image");
    let uri = format!("data:image/png;base64,{}", STANDARD.encode(png));
    for overflow in [None, Some("scroll")] {
        let (mut rt, clicks) = build_named("image", json!([]));
        update_paint(
            &mut rt,
            &[
                json!(["attr", 3, "src", uri]),
                json!(["attr", 3, "overflow", overflow]),
                json!(["attr", 3, "fit", "fill"]),
                json!(["attr", 3, "width", 160]),
                json!(["attr", 3, "height", 40]),
            ],
        );
        rt.state.images.settle_offscreen();
        if rt.state.images.completed() {
            rt.update(|_, tx| tx.instant());
            rt.frame(0.);
            crate::frame_drawn(&rt);
        }
        assert_element_clip(rt, clicks, true);
    }
}

#[test]
fn media_surface_masks_both_live_texture_updates_and_presses() {
    let (mut rt, clicks) = build_named("media_surface", json!([]));
    let source = cavetto_scene_mutation::ui_backend::UiMediaStream::new();
    let mut scene = rt.state.scene.clone();
    let rect = |x: u32| json!({"kind":"clip_rect","x":x,"y":0,"width":64,"height":40});
    scene
        .apply_batch(&[
            json!(["attr", 3, "surfaceId", "painting"]),
            json!(["attr", 3, "width", 160]),
            json!(["attr", 3, "height", 40]),
            json!(["motion",3,{"op":"submit_track","track":{
                "track_id":"texture-clip","identity":{"scene_id":"main","element_id":"painting"},
                "channel":"clip_rect","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
                "from":rect(12),"to":rect(20)
            }}]),
        ])
        .unwrap();
    publish_ui_host_state(&rt.state.shared, &scene, 1, |host| {
        assert!(host.bind_media(0, "painting", Some(&source)));
    });
    rt.update(|view, tx| {
        view.refresh(true);
        view.motion().lock().advance_ms(100.);
        view.refresh(true);
        tx.instant();
    });
    for color in [[255u8, 0, 0, 255], [0, 0, 255, 255]] {
        assert!(source.publish(16, 4, color.repeat(64).into()));
        rt.frame(0.);
        crate::frame_drawn(&rt);
        let frame = pixels(&mut rt);
        assert_eq!(rgb(&frame, 14, 8), [255; 3]);
        assert_eq!(rgb(&frame, 18, 8), &color[..3]);
        assert_eq!(rgb(&frame, 82, 8), [255; 3]);
        assert_paint_press(&mut rt, &clicks, [14., 8.], [18., 8.], &[]);
        assert_paint_press(&mut rt, &clicks, [18., 8.], [18., 8.], &[3]);
    }
}

fn assert_element_clip(mut rt: Runtime<RuneView>, clicks: Arc<Clicks>, red_fill: bool) {
    let outside = [8., 8.];
    let inside = [24., 8.];
    let left = [14., 8.];
    let right = [18., 8.];
    let check_pixels = |rt: &mut Runtime<RuneView>, clipped: bool| {
        if red_fill {
            let frame = pixels(rt);
            for x in [8, 14, 18, 24, 78, 82] {
                let expected = if clipped && !(16..80).contains(&x) {
                    [255, 255, 255]
                } else {
                    [255, 0, 0]
                };
                assert_eq!(rgb(&frame, x, 8), expected, "x={x}, clipped={clipped}");
            }
        }
    };
    check_pixels(&mut rt, false);
    assert_paint_press(&mut rt, &clicks, outside, outside, &[3]);
    assert_paint_press(&mut rt, &clicks, inside, inside, &[3]);
    assert_paint_press(&mut rt, &clicks, left, left, &[3]);
    assert_paint_press(&mut rt, &clicks, right, right, &[3]);
    let rect = |x: u32| json!({"kind":"clip_rect","x":x,"y":0,"width":64,"height":40});
    update_paint(
        &mut rt,
        &[json!(["motion",3,{"op":"submit_track","track":{
            "track_id":"label-clip","identity":{"scene_id":"main","element_id":"painting"},
            "channel":"clip_rect","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
            "from":rect(12),"to":rect(20)
        }}])],
    );
    rt.update(|view, tx| {
        view.motion().lock().advance_ms(100.);
        view.refresh(true);
        tx.instant();
    });
    rt.frame(0.);
    crate::frame_drawn(&rt);
    let view = &rt.state;
    assert!(view
        .stream
        .has_clip_rect(&view.scene, view.scene.node(3).unwrap()));
    check_pixels(&mut rt, true);
    assert_paint_press(&mut rt, &clicks, left, left, &[]);
    assert_paint_press(&mut rt, &clicks, right, right, &[3]);
    assert_paint_press(&mut rt, &clicks, outside, outside, &[]);
    assert_paint_press(&mut rt, &clicks, outside, inside, &[]);
    assert_paint_press(&mut rt, &clicks, inside, outside, &[]);
    assert_paint_press(&mut rt, &clicks, inside, inside, &[3]);

    rt.pointer_down(inside[0], inside[1]);
    rt.frame(0.);
    update_paint(&mut rt, &[json!(["attr", 2, "name", "Repaint"])]);
    rt.pointer_up(inside[0], inside[1]);
    rt.frame(0.);
    assert_eq!(std::mem::take(&mut *clicks.0.lock()), vec![3]);

    rt.pointer_down(inside[0], inside[1]);
    rt.frame(0.);
    update_paint(
        &mut rt,
        &[
            json!(["event", 3, "click", false]),
            json!(["event", 3, "click", true]),
        ],
    );
    rt.pointer_up(inside[0], inside[1]);
    rt.frame(0.);
    assert!(clicks.0.lock().is_empty());

    rt.pointer_down(outside[0], outside[1]);
    rt.frame(0.);
    assert!(clicks.0.lock().is_empty());
    update_paint(
        &mut rt,
        &[json!(["motion",3,{"op":"control_track","track_id":"label-clip","action":"cancel"}])],
    );
    check_pixels(&mut rt, false);
    let view = &rt.state;
    assert!(!view
        .stream
        .has_clip_rect(&view.scene, view.scene.node(3).unwrap()));
    rt.pointer_up(outside[0], outside[1]);
    rt.frame(0.);
    assert!(clicks.0.lock().is_empty());
    assert_paint_press(&mut rt, &clicks, outside, outside, &[3]);
}

#[test]
fn clipped_container_press_survives_repaint_but_not_a_new_listener() {
    let ordinary = [
        "panel",
        "row",
        "column",
        "button",
        "checkbox",
        "switch",
        "list",
        "divider",
        "spacer",
        "surface",
        "media-surface",
    ];
    let scrolling = [
        "button",
        "checkbox",
        "switch",
        "divider",
        "spacer",
        "media_surface",
        "custom_paint",
        "label",
    ];
    for (name, scroll) in ordinary
        .into_iter()
        .map(|name| (name, false))
        .chain(scrolling.into_iter().map(|name| (name, true)))
    {
        let (mut rt, clicks) = build_named(name, json!([]));
        let mut attrs = vec![
            json!(["attr", 3, "width", 160]),
            json!(["attr", 3, "height", 40]),
            json!(["attr", 3, "background", "#ff0000"]),
        ];
        if scroll {
            attrs.push(json!(["attr", 3, "overflow", "scroll"]));
        }
        update_paint(&mut rt, &attrs);
        assert_element_clip(rt, clicks, true);
    }
}

#[test]
fn clip_stays_on_the_viewport_while_content_and_hits_scroll() {
    for (name, constraint) in [
        ("scroll", "height"),
        ("column", "height"),
        ("list", "height"),
        ("scroll", "maxHeight"),
        ("column", "maxHeight"),
    ] {
        let (mut rt, clicks) = build_named(name, json!([]));
        rt.set_wheel_glide(false);
        let mut nodes = vec![
            json!(["event", 3, "click", false]),
            json!(["attr", 3, "width", 160]),
            json!(["attr", 3, constraint, 40]),
        ];
        if name != "scroll" {
            nodes.push(json!(["attr", 3, "overflow", "scroll"]));
        }
        for (id, color) in [(4, "#ff0000"), (5, "#0000ff")] {
            nodes.extend([
                json!(["create", id, "element", "panel", ""]),
                json!(["attr", id, "width", 160]),
                json!(["attr", id, "height", 40]),
                json!(["attr", id, "flexShrink", 0]),
                json!(["attr", id, "background", color]),
                json!(["event", id, "click", true]),
                json!(["insert", 3, id, null]),
            ]);
        }
        update_paint(&mut rt, &nodes);
        let key = crate::node_key(1, 3);
        assert_eq!(rt.scroll_max_f64(&key).unwrap().1, 40.);
        let rect = |x| json!({"kind":"clip_rect","x":x,"y":4,"width":64,"height":28});
        update_paint(
            &mut rt,
            &[json!(["motion",3,{"op":"submit_track","track":{
                "track_id":"viewport-clip","identity":{"scene_id":"main","element_id":"painting"},
                "channel":"clip_rect","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
                "from":rect(12),"to":rect(20)
            }}])],
        );
        let inside = [24., 12.];
        let outside = [8., 12.];
        let frame = pixels(&mut rt);
        assert_eq!(rgb(&frame, 24, 12), [255, 0, 0]);
        assert_eq!(rgb(&frame, 8, 12), [255; 3]);
        assert_paint_press(&mut rt, &clicks, inside, inside, &[4]);

        rt.wheel(24., 12., -1000.);
        for _ in 0..8 {
            rt.frame(1. / 60.);
        }
        assert_eq!(rt.scroll_offset_f64(&key).unwrap().1, 40.);
        let frame = pixels(&mut rt);
        assert_eq!(rgb(&frame, 24, 12), [0, 0, 255]);
        assert_eq!(rgb(&frame, 8, 12), [255; 3]);
        assert_eq!(rgb(&frame, 24, 36), [255; 3]);
        assert_paint_press(&mut rt, &clicks, outside, inside, &[]);
        assert_paint_press(&mut rt, &clicks, inside, outside, &[]);
        assert_paint_press(&mut rt, &clicks, inside, inside, &[5]);

        update_paint(
            &mut rt,
            &[
                json!(["motion",3,{"op":"control_track","track_id":"viewport-clip","action":"cancel"}]),
            ],
        );
        assert_eq!(rt.scroll_offset_f64(&key).unwrap().1, 40.);
        assert_eq!(rgb(&pixels(&mut rt), 8, 12), [0, 0, 255]);
        assert_paint_press(&mut rt, &clicks, outside, outside, &[5]);
    }
}

#[test]
fn translated_chart_never_adopts_a_press_from_outside_or_a_retired_listener() {
    let (mut rt, clicks) = clipped_paint("chart", 80, 60);
    update_paint(
        &mut rt,
        &[json!(["attr", 3, "transform2d", {"translateX":16,"translateY":8}])],
    );
    let frame = pixels(&mut rt);
    assert_eq!(rgb(&frame, 52, 50), [255; 3]);
    assert_eq!(rgb(&frame, 60, 50), [255, 0, 0]);
    assert_eq!(rgb(&frame, 72, 48), [0, 0, 255]);
    let inside = [60., 50.];
    let outside = [52., 50.];
    assert_paint_press(&mut rt, &clicks, outside, inside, &[]);
    assert_paint_press(&mut rt, &clicks, inside, outside, &[]);
    assert_paint_press(&mut rt, &clicks, inside, inside, &[3]);

    rt.pointer_down(52., 50.);
    rt.frame(0.);
    update_paint(
        &mut rt,
        &[json!(["motion",3,{"op":"control_track","track_id":"paint-clip","action":"cancel"}])],
    );
    assert_eq!(rgb(&pixels(&mut rt), 52, 50), [255, 0, 0]);
    rt.pointer_up(52., 50.);
    rt.frame(0.);
    assert!(clicks.0.lock().is_empty());
    assert_paint_press(&mut rt, &clicks, outside, outside, &[3]);

    rt.pointer_down(60., 50.);
    rt.frame(0.);
    update_paint(
        &mut rt,
        &[
            json!(["event", 3, "click", false]),
            json!(["event", 3, "click", true]),
        ],
    );
    rt.pointer_up(60., 50.);
    rt.frame(0.);
    assert!(clicks.0.lock().is_empty());
    assert_paint_press(&mut rt, &clicks, inside, inside, &[3]);
}

#[test]
fn scene_motion_replaces_path_segments_while_retaining_stroke() {
    let blue = json!({"r":0,"g":0,"b":1,"a":1});
    let (mut rt, _) = build(json!([
        {"kind":"path","stroke_width":6,"color":{"r":1,"g":0,"b":0,"a":1},
            "ops":[{"op":"move_to","x":10,"y":10},{"op":"line_to","x":180,"y":10}]},
        {"kind":"path","stroke_width":14,"color":blue,"ops":[]},
        {"kind":"path","stroke_width":6,"color":blue,
            "ops":[{"op":"move_to","x":16,"y":100},{"op":"curve_to","x":176,"y":100,"cx":96,"cy":60}]},
        {"kind":"path","stroke_width":6,"color":blue,
            "ops":[{"op":"move_to","x":16,"y":120},
                {"op":"cubic_to","x":176,"y":120,"cp1x":16,"cp1y":100,"cp2x":176,"cp2y":100}]},
        {"kind":"path","stroke_width":6,"color":blue,
            "ops":[{"op":"move_to","x":16,"y":140},{"op":"line_to","x":176,"y":140},
                {"op":"line_to","x":176,"y":120}]}
    ]));
    let path = |y| {
        json!({"kind":"path_ops","segments":[
        {"op":"move_to","x":10,"y":y},{"op":"line_to","x":180,"y":y}]})
    };
    let mut scene = rt.state.scene.clone();
    scene
        .apply_batch(&[json!(["motion",3,{"op":"submit_track","track":{
            "track_id":"slide","identity":{"scene_id":"main","element_id":"painting"},
            "channel":"path_progress","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
            "from":path(20),"to":path(100)
        }}])])
        .unwrap();
    publish_ui_host_state(&rt.state.shared, &scene, 1, |_| {});
    rt.update(|view, tx| {
        view.refresh(true);
        view.motion().lock().advance_ms(100.);
        view.refresh(true);
        tx.instant();
    });
    rt.frame(0.);
    crate::frame_drawn(&rt);
    let frame = pixels(&mut rt);
    assert_eq!(rgb(&frame, 96, 10), [255; 3]);
    assert_eq!(rgb(&frame, 96, 61), [255, 0, 0]);
    assert_eq!(rgb(&frame, 96, 66), [255; 3]);
    // The empty path did not overpaint the moving line. Both curves and
    // the extra line segment still use their declared geometry.
    for y in [80, 105, 140] {
        assert_eq!(rgb(&frame, 96, y), [0, 0, 255]);
    }
}

#[test]
fn short_static_paths_do_not_share_the_animated_paths_cost() {
    let color = json!({"r":0,"g":0,"b":0,"a":1});
    let start = json!({"op":"move_to","x":1,"y":1});
    let line = json!({"op":"line_to","x":2,"y":2});
    let mut items = vec![json!({"kind":"path","color":color,"ops":[start,line]}); 64];
    let mut ops = vec![line; 64];
    ops[0] = start;
    items.push(json!({"kind":"path","color":color,"ops":ops}));
    let mut motion = vec![PathSegment::LineTo { x: 3., y: 3. }; 64];
    motion[0] = PathSegment::MoveTo { x: 1., y: 1. };
    let visual = VisualProps {
        motion_path: Some(motion),
        ..Default::default()
    };
    assert!(draw(&items, &visual).is_some());
}

#[test]
fn malformed_geometry_and_excessive_work_fail_before_drawing() {
    let visual = VisualProps::default();
    let c = json!({"r":0,"g":0,"b":0,"a":1});
    assert!(draw(&[json!({"kind":"bogus","color":c})], &visual).is_none());
    assert!(draw(
        &[json!({"kind":"rect","color":c,"x":1e100,"y":1,"w":1,"h":1})],
        &visual
    )
    .is_none());
    let ops = vec![json!({"op":"close"}); MAX_OPS / 2 + 1];
    let path = json!({"kind":"path","color":c,"ops":ops});
    let paths = [path.clone(), path];
    assert!(draw(&paths, &visual).is_none());
    let visual = VisualProps {
        motion_path: Some(vec![PathSegment::Close; MAX_OPS / 2 + 1]),
        ..Default::default()
    };
    assert!(draw(&paths, &visual).is_none());
    let text =
        json!({"kind":"text","color":c,"x":0,"y":0,"size":12,"text":"z".repeat(MAX_TEXT_BYTES+1)});
    assert!(draw(&[text], &visual).is_none());
}
