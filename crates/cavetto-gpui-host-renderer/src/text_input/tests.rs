//! GPUI dispatch tests. OS clipboard, XIM and scale are tested on X11 separately.
use super::*;
use cavetto_scene_mutation::contract::HostEvent;
use gpui::{point, px, Modifiers, TestAppContext, TestDispatcher};
use serde_json::json;

struct Form {
    scene: Scene,
    host: Rc<RefCell<HostStateTable>>,
    events: Rc<RefCell<Vec<HostEvent>>>,
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let events = self.events.clone();
        crate::render_scene_tree(
            &self.scene,
            self.host.clone(),
            "window".into(),
            Rc::new(move |chain| events.borrow_mut().extend(chain)),
            window,
            cx,
        )
    }
}

fn form(kind: &str) -> Form {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", kind, ""]),
            json!(["attr", 2, "id", "note"]),
            json!(["attr", 2, "position", "absolute"]),
            json!(["attr", 2, "left", 20]),
            json!(["attr", 2, "top", 20]),
            json!(["attr", 2, "width", 320]),
            json!(["attr", 2, "height", 80]),
            json!(["attr", 2, "value", ""]),
            json!(["event", 2, "input", true]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    Form {
        scene,
        host: Rc::new(RefCell::new(HostStateTable::new())),
        events: Rc::new(RefCell::new(Vec::new())),
    }
}

#[test]
fn typing_sends_complete_edits_and_preserves_local_input_until_latest_reply() {
    let form = form("input");
    let host = form.host.clone();
    let events = form.events.clone();
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (view, win) = app.add_window_view(|_, _| form);
    win.simulate_click(point(px(80.), px(45.)), Modifiers::none());
    win.simulate_keystrokes("a b c");
    let value = || host.borrow().entries[&2].input.value.clone();
    assert_eq!(value(), "abc");
    assert_eq!(events.borrow().len(), 3);
    for (index, edit) in events.borrow().iter().enumerate() {
        let expected = &"abc"[..=index];
        assert_eq!(edit.input_epoch, Some(index as u64 + 1));
        assert_eq!(edit.event_type, "input");
        assert_eq!(edit.public_id.as_deref(), Some("note"));
        assert_eq!(edit.text.as_deref(), Some(expected));
        assert_eq!(edit.value.as_ref().and_then(Value::as_str), Some(expected));
    }

    for (epoch, text, expected) in [(1, "a", "abc"), (2, "ab", "abc"), (3, "ABC", "ABC")] {
        win.update(|window, cx| {
            view.update(cx, |v, _| {
                v.scene
                    .apply_batch(&[
                        json!(["attr", 2, "inputEpoch", epoch]),
                        json!(["attr", 2, "value", text]),
                    ])
                    .unwrap()
            });
            window.refresh();
        });
        win.run_until_parked();
        assert_eq!(value(), expected);
    }
    win.simulate_keystrokes("home right shift-right x");
    assert_eq!(value(), "AxC");
    assert_eq!(events.borrow().last().unwrap().input_epoch, Some(4));
}

#[test]
fn textarea_paste_is_multiline_and_an_old_handler_cannot_edit_a_rebound_node() {
    let form = form("textarea");
    let original = form.scene.clone();
    let host = form.host.clone();
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (view, win) = app.add_window_view(|_, _| form);
    win.simulate_click(point(px(80.), px(45.)), Modifiers::none());
    win.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("a\r\n中文👩🏽‍💻".into()));
    });
    win.simulate_keystrokes("ctrl-v backspace enter b");
    let value = || host.borrow().entries[&2].input.value.clone();
    assert_eq!(value(), "a\n中文\nb");
    let original_focus = host.borrow().entries[&2].focus_handle.clone();
    assert!(host.borrow().owns_text_input(&original, 2, &original_focus));

    win.update(|window, cx| {
        view.update(cx, |v, _| {
            v.scene
                .apply_batch(&[
                    json!(["event", 2, "input", false]),
                    json!(["attr", 2, "value", "new"]),
                    json!(["attr", 2, "readOnly", true]),
                    json!(["event", 2, "input", true]),
                ])
                .unwrap()
        });
        window.refresh();
    });
    win.run_until_parked();
    assert!(!host.borrow().owns_text_input(&original, 2, &original_focus));
    win.simulate_click(point(px(80.), px(45.)), Modifiers::none());
    win.simulate_keystrokes("ctrl-a ctrl-x ctrl-v x backspace delete enter");
    assert_eq!(value(), "new");
    assert_eq!(host.borrow().entries[&2].input.local_epoch, 0);
}

#[test]
fn textarea_wheel_changes_hit_testing_without_editing_or_moving_the_caret() {
    let form = form("textarea");
    let host = form.host.clone();
    let events = form.events.clone();
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (_view, win) = app.add_window_view(|_, _| form);
    let start = point(px(32.), px(32.));
    let text = "aa\nbb\ncc\ndd\nee\nff\ngg\nhh";
    win.simulate_click(start, Modifiers::none());
    win.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.into())));
    win.simulate_keystrokes("ctrl-v");
    let top = || {
        host.borrow().text_fields[&2]
            .layout
            .as_ref()
            .unwrap()
            .index_at(start)
    };
    let first_visible = top();
    assert!(first_visible > 0);
    win.simulate_event(gpui::ScrollEvent {
        position: start,
        delta: gpui::ScrollDelta::Lines(point(0., 12.)),
        ..Default::default()
    });
    assert_eq!(top(), 0);
    assert_eq!(host.borrow().entries[&2].input.cursor, text.len());
    assert_eq!(events.borrow().len(), 1);
    win.simulate_click(start, Modifiers::none());
    assert_eq!(host.borrow().entries[&2].input.cursor, 0);
    win.simulate_keystrokes("pagedown");
    assert!(host.borrow().entries[&2].input.cursor > 0);
    win.simulate_keystrokes("pageup");
    assert_eq!(host.borrow().entries[&2].input.cursor, 0);
    win.simulate_keystrokes("ctrl-end");
    assert_eq!(top(), first_visible);
    assert_eq!(events.borrow().len(), 1);
}
