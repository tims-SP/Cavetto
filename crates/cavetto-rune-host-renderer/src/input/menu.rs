//! Word-prefix navigation for a flat group of menu commands.
//! Rune still owns focus, activation, arrow navigation, dismissal and scrolling.

use super::{category, focusable, node_key, NodeCategory, RuneView, Scene, SceneNode};
use rune::{El, Key};
use rune_headless::list_nav::{type_select, TypeAhead};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Search {
    target: Option<u64>,
    typing: TypeAhead,
}

impl Search {
    pub(super) fn blur(&mut self, id: u64) {
        // A prefix match records its destination before Rune blurs the old
        // row. Only leaving the matched row ends the search.
        if self.target == Some(id) {
            *self = Self::default();
        }
    }
}

// Accept direct menu items or the UI Kit's single layout column. Mixed
// content, editors and embedded surfaces keep their own keyboard behavior.
fn commands(scene: &Scene, menu: &SceneNode) -> Option<Vec<u64>> {
    let children = match menu.children.as_slice() {
        [id] if category(scene.node(*id)?) == NodeCategory::Column => {
            let column = scene.node(*id)?;
            if focusable(column) || !scene.same_surface(menu.id, *id) {
                return None;
            }
            &column.children
        }
        children => children,
    };
    let mut items = Vec::new();
    let mut multi_word = false;
    for &id in children {
        let item = scene.node(id)?;
        if item.kind == "text" {
            continue;
        }
        if category(item) != NodeCategory::Button
            || !item
                .attrs
                .get("role")
                .is_some_and(|role| role == "menuitem")
            || !scene.same_surface(menu.id, id)
            || !item
                .children
                .iter()
                .all(|child| scene.node(*child).is_some_and(|n| n.kind == "text"))
        {
            return None;
        }
        if focusable(item) && scene.input_path(id, menu.id) {
            multi_word |= label(scene, id)?.unicode_words().nth(1).is_some();
            items.push(id);
        }
    }
    multi_word.then_some(items)
}

fn label(scene: &Scene, id: u64) -> Option<&str> {
    let attrs = &scene.node(id)?.attrs;
    attrs.get("name").or_else(|| attrs.get("label"))?.as_str()
}

pub(super) fn word_navigation(view: &RuneView, menu: &SceneNode, group: El) -> El {
    let Some(items) = commands(&view.scene, menu) else {
        return group;
    };
    let generation = view.generation;
    let origin = view.scene.clone();
    let scope = node_key(generation, menu.id);
    group.on_key_preview(move |view: &mut RuneView, event, tx| {
        if generation != view.generation || !view.scene.same_snapshot(&origin) {
            return false;
        }
        let search = &mut view.inputs.menu_search;
        let m = event.mods;
        let Key::Text(text) = &event.key else {
            search.typing.reset();
            return false;
        };
        if m.ctrl
            || m.alt
            || m.cmd
            || m.logo
            || text.trim().is_empty()
            || text.chars().any(char::is_control)
        {
            search.typing.reset();
            return false;
        }
        let Some(at) = items.iter().position(|id| Some(*id) == view.inputs.focused) else {
            return false;
        };
        if search.target != view.inputs.focused {
            search.typing.reset();
        }
        let prefix = search.typing.step(text, tx.clock());
        let name = |i: usize| label(&origin, items[i]).unwrap_or_default();
        // Full labels take precedence over individual words. Keep each row
        // a single stop even when several words match the same prefix.
        let target = type_select(&prefix, Some(at), items.len(), name).or_else(|| {
            type_select(&prefix, Some(at), items.len(), |i| {
                name(i)
                    .unicode_words()
                    .find(|word| type_select(&prefix, None, 1, |_| word).is_some())
                    .unwrap_or_default()
            })
        });
        if let Some(i) = target {
            let key = node_key(generation, items[i]);
            tx.focus_in(scope.clone(), key.clone(), true);
            tx.scroll_into_view_in(scope.clone(), key);
            search.target = Some(items[i]);
        } else {
            search.typing.reset();
        }
        true
    })
}
