//! A real Rune focus group, with separate focus and activation assertions.
use super::{key, node_key, open_choices, Events, RuneView};
use rune::{Key, Runtime};
use serde_json::json;
use std::sync::Arc;

fn commands() -> (Runtime<RuneView>, Arc<Events>) {
    let (mut rt, sink) = open_choices(false);
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[
                json!(["attr", 5, "label", "Select Inspect"]),
                json!(["attr", 6, "label", "Select Missing"]),
                json!(["attr", 7, "label", "Select Measure"]),
                json!(["create", 8, "element", "button", ""]),
                json!(["attr", 8, "role", "menuitem"]),
                json!(["attr", 8, "label", "Show More Maps"]),
                json!(["event", 8, "click", true]),
                json!(["insert", 4, 8, null]),
            ])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(0.);
    (rt, sink)
}

#[test]
fn menu_word_search_moves_without_activating_and_skips_disabled_rows() {
    let (mut rt, sink) = commands();
    assert_eq!(rt.state.inputs.focused, Some(5));
    let mut type_to = |text: &str, id| {
        key(&mut rt, Key::Text(text.into()));
        assert_eq!(rt.state.inputs.focused, Some(id), "{text}");
        assert!(sink.0.lock().is_empty());
    };
    type_to("M", 7);
    type_to("m", 8);
    type_to("m", 7);
    key(&mut rt, Key::Home);
    key(&mut rt, Key::Text("m".into()));
    key(&mut rt, Key::Text("o".into()));
    assert_eq!(rt.state.inputs.focused, Some(8));
    assert!(sink.0.lock().is_empty());
    key(&mut rt, Key::Enter);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "click");
    assert_eq!(events[0].target_node_id, 8);
}

#[test]
fn returning_to_the_same_menu_row_starts_a_new_prefix() {
    for away in [None, Some(5), Some(8)] {
        let (mut rt, sink) = commands();
        rt.update(|view, _| {
            view.shared
                .0
                .lock()
                .scene
                .apply_batch(&[
                    json!(["event", 7, "focus", true]),
                    json!(["event", 7, "blur", true]),
                ])
                .unwrap();
            assert!(view.refresh(false));
        });
        rt.frame(0.);
        // Install listeners before typing. Changing the scene mid-search
        // would reset the prefix independently of the focus transition.
        key(&mut rt, Key::Text("m".into()));
        assert_eq!(rt.state.inputs.focused, Some(7));
        rt.update(|_, tx| match away {
            Some(id) => tx.focus(node_key(1, id), true),
            None => tx.blur(),
        });
        rt.frame(0.);
        // The open menu traps focus. After a blur Rune focuses the first
        // enabled item by the next frame, even without an explicit target.
        assert_eq!(rt.state.inputs.focused, Some(away.unwrap_or(5)));
        rt.update(|_, tx| tx.focus(node_key(1, 7), true));
        rt.frame(0.);
        assert_eq!(rt.state.inputs.focused, Some(7));
        // A stale "mi" would only match the disabled Missing row.
        key(&mut rt, Key::Text("i".into()));
        assert_eq!(rt.state.inputs.focused, Some(5), "after {away:?}");
        let events = sink.0.lock();
        let transitions: Vec<_> = events
            .iter()
            .map(|event| (event.target_node_id, event.event_type.as_str()))
            .collect();
        assert_eq!(
            transitions,
            [(7, "focus"), (7, "blur"), (7, "focus"), (7, "blur")],
            "only focus changes, no activation or dismissal after {away:?}"
        );
    }
}

#[test]
fn menu_search_prefers_full_labels_and_resets_on_timeout_and_navigation() {
    let (mut rt, sink) = commands();
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[json!(["attr", 8, "label", "Measure Résumé"])])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(0.);
    key(&mut rt, Key::Text("m".into()));
    assert_eq!(rt.state.inputs.focused, Some(8));
    for _ in 0..75 {
        rt.frame(1. / 60.);
    }
    key(&mut rt, Key::Text("i".into()));
    assert_eq!(rt.state.inputs.focused, Some(5));
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.inputs.focused, Some(7));
    key(&mut rt, Key::Text("RÉ".into()));
    assert_eq!(rt.state.inputs.focused, Some(8));
    assert!(sink.0.lock().is_empty());
    key(&mut rt, Key::Escape);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "dismiss");
    assert_eq!(events[0].target_node_id, 4);
}

#[test]
fn menu_updates_clear_prefix_and_space_commits_only_on_release() {
    use rune::{KeyEvent, Mods};

    let (mut rt, sink) = commands();
    rt.key(KeyEvent {
        key: Key::Text("m".into()),
        mods: Mods::CTRL,
    });
    rt.frame(0.);
    assert_eq!(rt.state.inputs.focused, Some(5));
    key(&mut rt, Key::Text("m".into()));
    assert_eq!(rt.state.inputs.focused, Some(7));
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[json!(["attr", 8, "label", "Select Mix"])])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(0.);
    key(&mut rt, Key::Text("i".into()));
    assert_eq!(rt.state.inputs.focused, Some(5));
    key(&mut rt, Key::Text(" ".into()));
    assert!(sink.0.lock().is_empty());
    rt.key_up(KeyEvent {
        key: Key::Text(" ".into()),
        mods: Mods::default(),
    });
    rt.frame(0.);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "click");
    assert_eq!(events[0].target_node_id, 5);
}
