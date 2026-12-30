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
        let key = node_key(1, 2);
        let item = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .unwrap();
        assert_eq!(item.rect, [0., 0., 216., 42.]);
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
