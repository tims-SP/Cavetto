//! Editor masks must affect real Rune input without replacing the editor.
use super::*;
use cavetto_motion::ClockMode;

fn update(rt: &mut Runtime<RuneView>, changes: &[serde_json::Value]) {
    rt.update(|view, tx| {
        view.shared.0.lock().scene.apply_batch(changes).unwrap();
        view.refresh(true);
        tx.instant();
    });
    rt.frame(0.);
}

fn start(rt: &mut Runtime<RuneView>, width: u32) {
    let rect = |w| json!({"kind":"clip_rect","x":48,"y":0,"width":w,"height":42});
    update(
        rt,
        &[json!(["motion",2,{"op":"submit_track","track":{
            "track_id":"field-mask","identity":{"scene_id":"main","element_id":"entry"},
            "channel":"clip_rect","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
            "from":rect(width),"to":rect(64)
        }}])],
    );
}

fn click(rt: &mut Runtime<RuneView>, x: f32) {
    rt.pointer_down(x, 20.);
    rt.pointer_up(x, 20.);
    rt.frame(0.);
}

fn bounds(rt: &Runtime<RuneView>) -> [f32; 4] {
    let key = node_key(1, 2);
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key.as_str()))
        .unwrap()
        .rect
}

#[test]
fn clipped_editor_picks_use_the_visible_slice_and_preserve_composition() {
    for kind in ["input", "textarea"] {
        let (mut rt, _) = runtime_with_entry(kind);
        rt.state
            .motion()
            .lock()
            .clock
            .set_mode(ClockMode::DeterministicTest);
        rt.set_renderer_kind(rune::RendererKind::Cpu);
        update(&mut rt, &[json!(["attr", 2, "background", "#ff0000"])]);
        start(&mut rt, 96);
        assert_eq!(bounds(&rt), [0., 0., 216., 42.]);
        let frame = rt.capture_subtree_pixels("cavetto-surface").unwrap();
        let pixels = frame.rgba();
        let color = |x: usize| {
            let i = (20 * 360 + x) * 4;
            &pixels[i..i + 3]
        };
        assert_eq!(color(20), [255; 3]);
        assert_eq!(color(72), [255, 0, 0]);
        assert_eq!(color(168), [255; 3]);
        click(&mut rt, 20.);
        click(&mut rt, 168.);
        assert_eq!(rt.state.inputs.focused, None);
        click(&mut rt, 72.);
        assert_eq!(rt.state.inputs.focused, Some(2));

        rt.ime(Ime::Preedit("ni".into(), None, Vec::new()));
        rt.frame(0.);
        assert!(rt.state.inputs.fields[&2].edit.preedit().is_some());
        update(
            &mut rt,
            &[json!(["motion",2,{"op":"control_track","track_id":"field-mask","action":"cancel"}])],
        );
        assert_eq!(rt.state.inputs.focused, Some(2));
        assert!(rt.state.inputs.fields[&2].edit.preedit().is_some());
        rt.ime(Ime::Commit("你".into()));
        rt.frame(0.);
        assert_eq!(rt.state.inputs.fields[&2].edit.text, "你");
    }
}

#[test]
fn empty_clip_does_not_turn_the_editor_into_a_disabled_control() {
    for kind in ["input", "textarea"] {
        let (mut rt, _) = runtime_with_entry(kind);
        rt.state
            .motion()
            .lock()
            .clock
            .set_mode(ClockMode::DeterministicTest);
        key(&mut rt, Key::Tab);
        assert_eq!(rt.state.inputs.focused, Some(2));
        start(&mut rt, 0);
        assert_eq!(rt.state.inputs.focused, Some(2));
        rt.paste("text");
        rt.frame(0.);
        assert_eq!(rt.state.inputs.fields[&2].edit.text, "text");
        click(&mut rt, 300.);
        assert_eq!(rt.state.inputs.focused, None);
        click(&mut rt, 80.);
        assert_eq!(rt.state.inputs.focused, None);
    }
}

#[test]
fn relative_clip_tracks_the_current_allocation_without_replacing_the_editor() {
    for kind in ["input", "textarea"] {
        let (mut rt, _) = runtime_with_entry(kind);
        rt.state
            .motion()
            .lock()
            .clock
            .set_mode(ClockMode::DeterministicTest);
        update(
            &mut rt,
            &[
                json!(["attr", 1, "width", 320]),
                json!(["attr", 2, "width", "50%"]),
            ],
        );
        assert_eq!(bounds(&rt), [0., 0., 160., 42.]);
        start(&mut rt, 96);
        // No extra frame to pick up the first layout read or a changed width.
        assert_eq!(bounds(&rt), [0., 0., 160., 42.]);
        click(&mut rt, 24.);
        assert_eq!(rt.state.inputs.focused, None);
        click(&mut rt, 72.);
        assert_eq!(rt.state.inputs.focused, Some(2));
        rt.ime(Ime::Preedit("ni".into(), None, Vec::new()));
        rt.frame(0.);
        update(&mut rt, &[json!(["attr", 1, "width", 280])]);
        assert_eq!(bounds(&rt), [0., 0., 140., 42.]);
        update(&mut rt, &[json!(["attr", 2, "width", "full"])]);
        assert_eq!(bounds(&rt), [0., 0., 280., 42.]);
        update(
            &mut rt,
            &[
                json!(["attr", 1, "direction", "row"]),
                json!(["attr", 2, "width", "auto"]),
                json!(["attr", 2, "flex", 1]),
            ],
        );
        // The 100-point sibling owns the rest of the row.
        assert_eq!(bounds(&rt), [0., 0., 180., 42.]);
        update(
            &mut rt,
            &[
                json!(["attr", 2, "flex", null]),
                json!(["attr", 2, "flexGrow", 1]),
                json!(["attr", 3, "flexGrow", 1]),
                json!(["attr", 3, "minWidth", 0]),
            ],
        );
        // Each receives half the remaining width. Only a single-line
        // input has 16 points of padding on the layout box itself.
        let width = if kind == "input" { 148. } else { 140. };
        assert_eq!(bounds(&rt), [0., 0., width, 42.]);
        assert_eq!(rt.state.inputs.focused, Some(2));
        assert!(rt.state.inputs.fields[&2].edit.preedit().is_some());
        update(
            &mut rt,
            &[json!(["motion",2,{"op":"control_track","track_id":"field-mask","action":"cancel"}])],
        );
        assert_eq!(bounds(&rt), [0., 0., width, 42.]);
        rt.ime(Ime::Commit("你".into()));
        rt.frame(0.);
        assert_eq!(rt.state.inputs.fields[&2].edit.text, "你");
    }
}

#[test]
fn intrinsic_clip_measures_in_flow_and_keeps_one_input_target() {
    for kind in ["input", "textarea"] {
        let (mut rt, sink) = runtime_with_entry(kind);
        rt.state
            .motion()
            .lock()
            .clock
            .set_mode(ClockMode::DeterministicTest);
        update(&mut rt, &[json!(["attr", 2, "height", null])]);
        let before = bounds(&rt);
        assert_eq!(before[2], 216.);
        assert!(before[3] >= if kind == "input" { 36. } else { 80. });
        start(&mut rt, 96);
        assert_eq!(bounds(&rt), before);
        click(&mut rt, 20.);
        assert_eq!(rt.state.inputs.focused, None);
        click(&mut rt, 72.);
        assert_eq!(rt.state.inputs.focused, Some(2));
        rt.ime(Ime::Preedit("ni".into(), None, Vec::new()));
        rt.frame(0.);
        assert!(rt.state.inputs.fields[&2].edit.preedit().is_some());
        update(
            &mut rt,
            &[json!(["motion",2,{"op":"control_track","track_id":"field-mask","action":"cancel"}])],
        );
        assert_eq!(rt.state.inputs.focused, Some(2));
        rt.ime(Ime::Commit("你".into()));
        rt.frame(0.);
        assert_eq!(rt.state.inputs.fields[&2].edit.text, "你");
        assert_eq!(
            sink.0
                .lock()
                .iter()
                .filter(|event| event.event_type == "input")
                .count(),
            1
        );
    }
}

#[test]
fn clipped_single_line_tracks_width_changes_from_content() {
    let (mut rt, _) = runtime_with_entry("input");
    rt.state
        .motion()
        .lock()
        .clock
        .set_mode(ClockMode::DeterministicTest);
    update(
        &mut rt,
        &[
            json!(["attr", 1, "direction", "row"]),
            json!(["attr", 2, "width", "auto"]),
            json!(["attr", 2, "value", "A"]),
        ],
    );
    let narrow = bounds(&rt);
    start(&mut rt, 96);
    assert_eq!(bounds(&rt), narrow);
    update(&mut rt, &[json!(["attr", 2, "value", "A longer value"])]);
    let wide = bounds(&rt);
    assert!(wide[2] > narrow[2]);
    update(
        &mut rt,
        &[json!(["motion",2,{"op":"control_track","track_id":"field-mask","action":"cancel"}])],
    );
    assert_eq!(bounds(&rt), wide);
}
