//! Predictive Back ownership when an open drawer's Scene is replaced.
use super::*;
use rune::{BackGestureEvent as Back, BackSwipeEdge};

const START: Back = Back::Started {
    touch_y: 16.,
    edge: BackSwipeEdge::Left,
};

fn publish(rt: &mut Runtime<RuneView>, batch: &[serde_json::Value]) {
    rt.update(|view, tx| {
        view.shared.0.lock().scene.apply_batch(batch).unwrap();
        assert!(view.poll(tx));
    });
    rt.frame(0.);
}

fn start_drawer_back() -> (Runtime<RuneView>, Arc<Events>) {
    let (mut rt, sink) = runtime();
    rt.poll = Some(|view, _, tx| view.poll(tx));
    publish(
        &mut rt,
        &[
            json!(["create", 4, "element", "overlay_scope", ""]),
            json!(["attr", 4, "overlayScope", "drawer"]),
            json!(["attr", 4, "modal", true]),
            json!(["attr", 4, "data-drawer-drag", true]),
            json!(["attr", 4, "width", 166]),
            json!(["event", 4, "dismiss", true]),
            json!(["insert", 1, 4, null]),
            json!(["insert", 4, 3, null]),
        ],
    );
    assert_eq!(rt.state.inputs.focused, Some(3));
    assert!(rt.back_gesture(START));
    assert!(rt.back_gesture(Back::Progressed {
        progress: 0.5,
        touch_y: 16.,
        edge: BackSwipeEdge::Left,
    }));
    rt.frame(0.);
    (rt, sink)
}

#[test]
fn a_new_start_resets_an_open_drawer_without_dismissing_it() {
    let (mut rt, sink) = start_drawer_back();
    assert!(matches!(
        rt.state.inputs.drawer_preview.get(&4),
        Some(crate::input::overlay::DrawerPreview::Back(offset)) if offset.get()[0] < 0.
    ));
    assert!(rt.back_gesture(START));
    rt.frame(0.);
    assert!(matches!(
        rt.state.inputs.drawer_preview.get(&4),
        Some(crate::input::overlay::DrawerPreview::Back(offset)) if offset.get() == [0., 0.]
    ));
    assert!(rt.back_gesture(Back::Cancelled));
    rt.frame(0.);
    assert!(rt.state.inputs.drawer_preview.is_empty());
    assert!(sink.0.lock().is_empty());
}

fn next_modal() -> [serde_json::Value; 8] {
    [
        json!(["create", 6, "element", "overlay_scope", ""]),
        json!(["attr", 6, "overlayScope", "modal"]),
        json!(["event", 6, "dismiss", true]),
        json!(["insert", 1, 6, null]),
        json!(["create", 7, "element", "button", ""]),
        json!(["attr", 7, "label", "Cancel"]),
        json!(["event", 7, "click", true]),
        json!(["insert", 6, 7, null]),
    ]
}

#[test]
fn old_commit_cannot_dismiss_a_new_modal() {
    let (mut rt, sink) = start_drawer_back();
    publish(&mut rt, &next_modal());
    assert_eq!(rt.state.inputs.focused, Some(7));
    // Mirror Android's Escape fallback if Rune declines a commit.
    let handled = rt.back_gesture(Back::Committed);
    if !handled {
        key(&mut rt, Key::Escape);
    }
    rt.frame(0.);
    assert!(sink.0.lock().is_empty(), "stale Back dismissed the modal");
    assert!(handled);
    assert_eq!(rt.state.inputs.focused, Some(7));

    // Only the old sequence is consumed. A standalone commit can now dismiss.
    assert!(!rt.back_gesture(Back::Committed));
    key(&mut rt, Key::Escape);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].target_node_id, 6);
    assert_eq!(events[0].event_type, "dismiss");
}

#[test]
fn a_committed_back_still_dismisses_an_unchanged_drawer_after_a_click() {
    let (mut rt, sink) = start_drawer_back();
    assert!(rt.back_gesture(Back::Committed));
    key(&mut rt, Key::Enter);
    assert_eq!(sink.0.lock().len(), 1);
    rt.frame(0.);
    rt.frame(0.);
    let events = sink.0.lock();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].event_type, "click");
    assert_eq!(events[1].target_node_id, 4);
    assert_eq!(events[1].event_type, "dismiss");
}

#[test]
fn a_committed_back_cannot_follow_the_click_ahead_of_it_into_a_modal() {
    let (mut rt, sink) = start_drawer_back();
    assert!(rt.back_gesture(Back::Committed));
    // A queued button action publishes its dialog in a follow-up poll
    // in the same frame, before Rune routes injected keys.
    rt.poll = Some(|view, _, tx| {
        if view.event_seq.get() > 0 && view.scene.node(6).is_none() {
            view.shared
                .0
                .lock()
                .scene
                .apply_batch(&next_modal())
                .unwrap();
        }
        view.poll(tx)
    });
    key(&mut rt, Key::Enter);
    rt.frame(0.);
    assert_eq!(rt.state.inputs.focused, Some(7));
    {
        let events = sink.0.lock();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].target_node_id, 3);
        assert_eq!(events[0].event_type, "click");
    }
    key(&mut rt, Key::Escape);
    let events = sink.0.lock();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].target_node_id, 6);
    assert_eq!(events[1].event_type, "dismiss");
}

#[test]
fn a_committed_drawer_back_cannot_close_the_next_modal() {
    let (mut rt, sink) = start_drawer_back();
    assert!(rt.back_gesture(Back::Committed));
    let before = sink.0.lock().len();

    // The owner publishes after Android's callback, before Rune routes keys.
    rt.state
        .shared
        .0
        .lock()
        .scene
        .apply_batch(&next_modal())
        .unwrap();
    rt.frame(0.);
    assert_eq!(rt.state.inputs.focused, Some(7));
    assert_eq!(sink.0.lock().len(), before, "Back reached the next Scene");

    key(&mut rt, Key::Escape);
    let events = sink.0.lock();
    assert_eq!(events.len(), before + 1);
    assert_eq!(events[before].target_node_id, 6);
    assert_eq!(events[before].event_type, "dismiss");
}

#[test]
fn removing_the_drawer_cannot_pop_the_new_page() {
    for end in [Back::Cancelled, Back::Committed] {
        let (mut rt, sink) = start_drawer_back();
        publish(&mut rt, &[json!(["remove", 1, 4])]);
        publish(
            &mut rt,
            &[
                json!(["create", 6, "element", "button", ""]),
                json!(["attr", 6, "label", "Next page"]),
                json!(["insert", 1, 6, null]),
            ],
        );
        assert!(rt.back_gesture(Back::Progressed {
            progress: 0.8,
            touch_y: 16.,
            edge: BackSwipeEdge::Left,
        }));
        assert!(rt.back_gesture(end));
        rt.frame(0.);
        assert!(!rt.back_gesture(START));
        assert!(!rt.back_gesture(Back::Committed));
        assert!(sink.0.lock().is_empty());
    }
}

#[test]
fn a_new_start_supersedes_a_missing_terminal_event() {
    let (mut rt, sink) = start_drawer_back();
    publish(&mut rt, &[json!(["attr", 4, "name", "Replacement"])]);
    assert!(rt.back_gesture(START));
    assert!(rt.back_gesture(Back::Committed));
    rt.frame(0.);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].target_node_id, 4);
    assert_eq!(events[0].event_type, "dismiss");
}

#[test]
fn commit_cannot_escape_into_an_unpolled_snapshot() {
    let (mut rt, sink) = start_drawer_back();
    rt.state
        .shared
        .0
        .lock()
        .scene
        .apply_batch(&[json!(["attr", 4, "name", "Replacement"])])
        .unwrap();
    assert!(rt.back_gesture(Back::Committed));
    rt.frame(0.);
    assert!(sink.0.lock().is_empty());
}

#[test]
fn a_reloaded_view_cannot_inherit_back_even_with_the_same_scene() {
    let (mut rt, sink) = start_drawer_back();
    rt.update(|view, tx| {
        view.shared.0.lock().generation += 1;
        assert!(view.poll(tx));
    });
    rt.frame(0.);
    assert!(rt.back_gesture(Back::Committed));
    rt.frame(0.);
    assert!(sink.0.lock().is_empty());
    assert!(rt.back_gesture(START));
    assert!(rt.back_gesture(Back::Cancelled));
}
