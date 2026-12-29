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
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["insert", 1, 2, null]),
            json!(["attr", 2, "width", 200]),
            json!(["attr", 2, "height", 180]),
            json!(["attr", 2, "background", "#ffffff"]),
            json!(["create", 3, "element", "custom_paint", ""]),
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
