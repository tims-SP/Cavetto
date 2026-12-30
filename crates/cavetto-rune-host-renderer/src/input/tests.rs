use super::*;
use rune::{Ime, Key, KeyEvent, Mods};
use serde_json::json;

fn form() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "input", ""]),
            json!(["attr", 2, "id", "title"]),
            json!(["attr", 2, "value", "标题"]),
            json!(["event", 2, "input", true]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "textarea", ""]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
    scene
}

#[test]
fn delayed_echo_keeps_focus_and_unacknowledged_ime_edits() {
    let mut scene = form();
    let mut input = InputState::default();
    input.sync(&scene, 4);
    input.focused = Some(2);
    let field = input.fields.get_mut(&2).unwrap();
    field.edit.insert("12");
    field.epoch = 2;
    field.pending = true;
    field.edit.ime(&Ime::Preedit("ni".into(), None, Vec::new()));
    assert!(field.edit.preedit().is_some());

    scene
        .apply_batch(&[
            json!(["attr", 2, "value", "标题1"]),
            json!(["attr", 2, "inputEpoch", 1]),
        ])
        .unwrap();
    input.sync(&scene, 4);
    assert_eq!(input.focused, Some(2));
    let local = &input.fields[&2];
    assert_eq!(local.edit.text, "标题12");
    assert!(local.edit.preedit().is_some());
    assert!(local.pending);

    scene
        .apply_batch(&[
            json!(["attr", 2, "value", "标题12"]),
            json!(["attr", 2, "inputEpoch", 2]),
        ])
        .unwrap();
    input.sync(&scene, 4);
    let local = input.fields.get_mut(&2).unwrap();
    assert!(!local.pending);
    assert!(local.edit.preedit().is_some());
    local.edit.ime(&Ime::Commit("你".into()));
    assert_eq!(local.edit.text, "标题12你");
}

#[test]
fn editor_reset_does_not_leak_undo_or_composition_into_a_new_mount() {
    for (generation, changes) in [
        (
            1,
            vec![
                json!(["event", 2, "input", false]),
                json!(["event", 2, "input", true]),
            ],
        ),
        (1, vec![json!(["attr", 2, "id", "other"])]),
        (2, Vec::new()),
    ] {
        let mut scene = form();
        let mut input = InputState::default();
        input.sync(&scene, 1);
        let local = input.fields.get_mut(&2).unwrap();
        local.edit.insert("private");
        local.edit.ime(&Ime::Preedit("ni".into(), None, Vec::new()));
        local.pending = true;
        local.epoch = 1;
        scene.apply_batch(&changes).unwrap();
        input.sync(&scene, generation);
        let fresh = input.fields.get_mut(&2).unwrap();
        assert_eq!(fresh.edit.text, "标题");
        assert!(fresh.edit.preedit().is_none());
        assert!(!fresh.pending);
        assert_eq!(fresh.epoch, 0);
        fresh.edit.key(
            &KeyEvent {
                key: Key::Command('z'),
                mods: Mods::CTRL,
            },
            None,
        );
        assert_eq!(fresh.edit.text, "标题");
    }
}

#[test]
fn disabling_cancels_composition_while_read_only_preserves_copy_focus() {
    let mut scene = form();
    let mut input = InputState::default();
    input.sync(&scene, 5);
    input.focused = Some(2);
    let field = input.fields.get_mut(&2).unwrap();
    field.edit.ime(&Ime::Preedit("ni".into(), None, Vec::new()));
    scene
        .apply_batch(&[json!(["attr", 2, "readOnly", true])])
        .unwrap();
    input.sync(&scene, 5);
    assert_eq!(input.focused, Some(2));
    assert!(input.fields[&2].edit.preedit().is_none());
    scene
        .apply_batch(&[json!(["attr", 2, "disabled", true])])
        .unwrap();
    input.sync(&scene, 5);
    assert_eq!(input.focused, None);
}

#[test]
fn rune_single_line_and_multiline_clipboard_policies() {
    for (pasted, expected) in [
        ("a\r\nb", "标题a b"),
        ("\r\n甲\n\r\u{2028}\u{2029}乙\r\n", "标题甲 乙"),
        ("a \nb\r c \r\n d", "标题a b c  d"),
        ("a\t\nb\u{2028}c\u{2029}d", "标题a\t b c d"),
        ("\r\n\u{2028}\u{2029}", "标题"),
    ] {
        let mut input = InputState::default();
        input.sync(&form(), 1);
        let field = input.fields.get_mut(&2).unwrap();
        field.edit.paste(pasted);
        assert_eq!(field.edit.text, expected, "{pasted:?}");
    }

    let mut input = InputState::default();
    input.sync(&form(), 1);
    let area = input.fields.get_mut(&3).unwrap();
    area.edit.paste("first\r\n第二行");
    assert_eq!(area.edit.text, "first\n第二行");
    area.edit.key(
        &KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        },
        None,
    );
    assert_eq!(area.edit.text, "first\n第二行\n");
    area.edit.paste("\r\n\r\n  third\t");
    assert_eq!(area.edit.text, "first\n第二行\n\n\n  third\t");
}

#[test]
fn placeholder_tracks_inherited_ink_and_explicit_surfaces() {
    use fields::placeholder_color;
    let dark = Color::srgb(0x272926);
    let light = Color::srgb(0xf4f1ea);
    assert_eq!(placeholder_color(dark, None), Color::srgb(0x585a55));
    assert_eq!(placeholder_color(light, None), Color::srgb(0xb9bbb3));
    for n in 0..=255 {
        let surface = Color::srgb(n * 0x010101);
        let ink = placeholder_color(dark, Some(surface));
        let a = surface.luminance() + 0.05;
        let b = ink.luminance() + 0.05;
        assert!(a.max(b) / a.min(b) >= 4.5, "{}", surface.hex());
    }
}

#[test]
fn scroll_gestures_never_escape_a_modal_or_mounted_application() {
    let mut shell = Scene::default();
    shell
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "scroll", ""]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "column", ""]),
            json!(["attr", 3, "id", "slot"]),
            json!(["insert", 2, 3, null]),
        ])
        .unwrap();
    assert_eq!(scroll_viewport(&shell, 3), Some(2));
    let mut app = Scene::default();
    app.apply_batch(&[
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "button", ""]),
        json!(["attr", 2, "role", "link"]),
        json!(["insert", 1, 2, null]),
    ])
    .unwrap();
    let mount = |app: &Scene| shell.mount_surfaces(&[("slot", app, 2)], 3).unwrap();
    let prefix = 2_u64 << 32;
    assert_eq!(scroll_viewport(&mount(&app), prefix | 2), None);
    app.apply_batch(&[
        json!(["create", 3, "element", "overlay_scope", ""]),
        json!(["attr", 3, "overlayScope", "modal"]),
        json!(["insert", 1, 3, null]),
        json!(["insert", 3, 2, null]),
        json!(["create", 4, "element", "column", ""]),
        json!(["attr", 4, "overflow", "scroll"]),
        json!(["insert", 1, 4, null]),
        json!(["insert", 4, 3, null]),
    ])
    .unwrap();
    assert_eq!(scroll_viewport(&mount(&app), prefix | 2), Some(prefix | 3));
    app.apply_batch(&[json!(["attr", 3, "open", false])])
        .unwrap();
    assert_eq!(scroll_viewport(&mount(&app), prefix | 2), None);
    app.apply_batch(&[json!(["remove", 3, 2])]).unwrap();
    assert_eq!(scroll_viewport(&mount(&app), prefix | 2), None);
}
