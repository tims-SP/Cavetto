//! Roving focus for rectangular button grids. Rune supplies one Tab stop;
//! movement between rows must preserve the column, including disabled slots.
use super::{category, flag, focusable, node_key, NodeCategory, RuneView, Scene, SceneNode};
use rune::{Direction, El, Key, KeyEvent, Tx};

struct Grid {
    columns: usize,
    cells: Vec<Option<u64>>,
}

fn role(node: &SceneNode, expected: &str) -> bool {
    node.attrs.get("role").and_then(|v| v.as_str()) == Some(expected)
}

impl Grid {
    // Only claim arrow keys in a direct grid > row > button structure. An
    // editor, nested grid, overlay or embedded surface retains its own keys.
    fn read(scene: &Scene, grid: &SceneNode) -> Option<Self> {
        if !role(grid, "grid") || category(grid) != NodeCategory::Column || flag(grid, "disabled") {
            return None;
        }
        let mut cells = Vec::new();
        let mut width = None;
        for &row_id in &grid.children {
            let row = scene.node(row_id)?;
            if !role(row, "row")
                || category(row) != NodeCategory::Row
                || !scene.same_surface(grid.id, row_id)
                || flag(row, "disabled")
            {
                return None;
            }
            let columns = row.children.len();
            if columns == 0 || *width.get_or_insert(columns) != columns {
                return None;
            }
            for &cell_id in &row.children {
                let cell = scene.node(cell_id)?;
                if !role(cell, "gridcell") || !scene.same_surface(grid.id, cell_id) {
                    return None;
                }
                match category(cell) {
                    NodeCategory::Column if cell.children.is_empty() && !focusable(cell) => {
                        cells.push(None)
                    }
                    NodeCategory::Button
                        if cell.children.iter().all(|id| {
                            scene.node(*id).is_some_and(|leaf| {
                                category(leaf) == NodeCategory::Text
                                    && leaf.children.is_empty()
                                    && !focusable(leaf)
                            })
                        }) =>
                    {
                        // An unavailable row still occupies its columns. Never
                        // send Rune to a button omitted by a hidden ancestor.
                        let available = focusable(cell) && scene.input_path(cell_id, grid.id);
                        cells.push(available.then_some(cell_id))
                    }
                    _ => return None,
                }
            }
        }
        Some(Self {
            columns: width?,
            cells,
        })
    }

    fn navigate(&self, view: &RuneView, event: &KeyEvent, tx: &mut Tx) -> bool {
        let m = event.mods;
        if m.alt || m.shift {
            return false;
        }
        let Some(id) = view.inputs.focused else {
            return false;
        };
        let Some(index) = self.cells.iter().position(|cell| *cell == Some(id)) else {
            return false;
        };
        let edge = m.cmd || m.ctrl || m.logo;
        let first = if edge {
            0
        } else {
            index / self.columns * self.columns
        };
        let last = if edge {
            self.cells.len()
        } else {
            first + self.columns
        };
        let backward = (event.key == Key::Left) != (tx.key_direction() == Direction::Rtl);
        let target = match event.key {
            Key::Home => self.cells[first..last].iter().flatten().next(),
            Key::End => self.cells[first..last].iter().rev().flatten().next(),
            Key::Left | Key::Right if !edge && backward => {
                self.cells[..index].iter().rev().flatten().next()
            }
            Key::Left | Key::Right if !edge => self.cells[index + 1..].iter().flatten().next(),
            Key::Up if !edge => self.cells[..=index]
                .iter()
                .rev()
                .step_by(self.columns)
                .skip(1)
                .flatten()
                .next(),
            Key::Down if !edge => self.cells[index..]
                .iter()
                .step_by(self.columns)
                .skip(1)
                .flatten()
                .next(),
            _ => return false,
        };
        if let Some(&id) = target {
            tx.focus(node_key(view.generation, id), true);
        }
        true
    }
}

pub(super) fn navigation(view: &RuneView, node: &SceneNode, el: El) -> El {
    let Some(grid) = Grid::read(&view.scene, node) else {
        return el;
    };
    let snapshot = view.scene.clone();
    let generation = view.generation;
    el.focus_group()
        .no_focus_follows()
        .on_key_preview(move |view: &mut RuneView, event, tx| {
            view.generation == generation
                && view.scene.same_snapshot(&snapshot)
                && grid.navigate(view, event, tx)
        })
}

#[cfg(test)]
mod tests {
    use super::Grid;
    use cavetto_scene_mutation::Scene;
    use serde_json::json;

    #[test]
    fn only_direct_buttons_from_the_same_surface_join_grid_navigation() {
        let mut shell = Scene::default();
        shell
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["attr", 2, "role", "grid"]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "row", ""]),
                json!(["attr", 3, "id", "slot"]),
                json!(["attr", 3, "role", "row"]),
                json!(["insert", 2, 3, null]),
            ])
            .unwrap();
        let mut app = Scene::default();
        app.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 4, "element", "button", ""]),
            json!(["attr", 4, "role", "gridcell"]),
            json!(["insert", 1, 4, null]),
        ])
        .unwrap();
        let composed = shell.mount_surfaces(&[("slot", &app, 1)], 2).unwrap();
        assert!(Grid::read(&composed, composed.node(2).unwrap()).is_none());
        for kind in ["input", "textarea", "overlay_scope", "button"] {
            let mut scene = shell.clone();
            let mut batch = vec![
                json!(["create", 4, "element", kind, ""]),
                json!(["attr", 4, "role", "gridcell"]),
                json!(["insert", 3, 4, null]),
            ];
            if kind == "overlay_scope" {
                batch.push(json!(["attr", 4, "overlayScope", "dialog"]));
            }
            scene.apply_batch(&batch).unwrap();
            assert_eq!(
                Grid::read(&scene, scene.node(2).unwrap()).is_some(),
                kind == "button"
            );
        }
    }
}
