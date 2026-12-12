//! Non-destructive catalog. Edits are recipes; export creates a new file.
mod assets;
use crate::{input::Input, library::*, Share};
use assets::{Entry, EXTENSIONS};
use gpui::{
    div, img, prelude::*, px, rgb, Context, Entity, EventEmitter, Image, ImageFormat, ObjectFit,
    StyledImage, Window,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

pub struct Images {
    library: Library,
    files: Vec<String>,
    entries: BTreeMap<String, Entry>,
    metadata: BTreeMap<String, String>,
    selected: String,
    preview: Option<Arc<Image>>,
    tile_names: Vec<String>,
    tiles: BTreeMap<String, Arc<Image>>,
    tile_job: Option<gpui::Task<()>>,
    label: Entity<Input>,
    query: Entity<Input>,
    filter: String,
    notice: String,
    scan: u64,
    request: u64,
    hidden: bool,
    offset: usize,
}

impl EventEmitter<Share> for Images {}

impl Images {
    pub fn open(
        state: PathBuf,
        library: PathBuf,
        cx: &mut gpui::App,
    ) -> Result<Entity<Self>, String> {
        let library = Library::new(state, library)?;
        let entries = library.load("images.json")?;
        let files = library.scan(EXTENSIONS)?;
        Ok(cx.new(|cx: &mut Context<Self>| {
            let mut this = Self {
                entries,
                library,
                files: vec![],
                metadata: BTreeMap::new(),
                selected: String::new(),
                preview: None,
                tile_names: Vec::new(),
                tiles: BTreeMap::new(),
                tile_job: None,
                label: cx.new(|cx| Input::new("Label name", cx)),
                query: cx.new(|cx| Input::new("Search images", cx)),
                filter: String::new(),
                notice: String::new(),
                scan: 0,
                request: 0,
                hidden: false,
                offset: 0,
            };
            cx.subscribe(&this.query, |this, _, _: &crate::input::Submit, cx| {
                this.find(cx)
            })
            .detach();
            this.index(files, cx);
            this
        }))
    }

    pub fn select(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<(), String> {
        let name = self.library.relative(&path, EXTENSIONS)?;
        if !self.files.contains(&name) {
            self.files.push(name.clone());
        }
        self.hidden = self.entries.get(&name).is_some_and(|e| e.hidden);
        self.show(name, cx);
        Ok(())
    }

    fn refresh(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let files = self.library.scan(EXTENSIONS)?;
        self.index(files, cx);
        Ok(())
    }

    fn index(&mut self, files: Vec<String>, cx: &mut Context<Self>) {
        self.files = files;
        self.scan += 1;
        self.offset = 0;
        self.metadata.clear();
        self.tile_names.clear();
        self.tiles.clear();
        self.tile_job = None;
        let token = self.scan;
        let library = self.library.clone();
        let files = self.files.clone();
        cx.spawn(async move |entity, cx| {
            for chunk in files.chunks(32) {
                let names = chunk.to_vec();
                let lib = library.clone();
                let batch = cx
                    .background_spawn(async move {
                        names
                            .into_iter()
                            .map(|name| {
                                let meta = assets::metadata(&lib, &name).unwrap_or_else(|e| e);
                                (name, meta)
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                if !entity
                    .update(cx, |this, cx| {
                        if this.scan != token {
                            return false;
                        }
                        this.metadata.extend(batch);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        self.select_visible(cx);
    }

    fn select_visible(&mut self, cx: &mut Context<Self>) {
        let next = self
            .files
            .iter()
            .find(|f| **f == self.selected && self.matching(f))
            .or_else(|| self.files.iter().find(|f| self.matching(f)))
            .cloned();
        if let Some(name) = next {
            self.show(name, cx);
        } else {
            self.request += 1;
            self.selected.clear();
            self.preview = None;
            self.notice = if self.files.is_empty() {
                "Add PNG, JPEG, GIF, WebP or BMP to your library, then refresh.".into()
            } else {
                "No images match this view.".into()
            };
        }
    }

    fn show(&mut self, name: String, cx: &mut Context<Self>) {
        self.selected = name.clone();
        self.request += 1;
        let token = self.request;
        self.notice = "Preparing preview…".into();
        self.preview = None;
        let entry = self.entries.get(&name).cloned().unwrap_or_default();
        let lib = self.library.clone();
        let job = cx.background_spawn(async move { assets::preview(&lib, &name, &entry) });
        cx.spawn(async move |entity, cx| {
            let result = job.await;
            let _ = entity.update(cx, |this, cx| {
                if this.request != token {
                    return;
                }
                match result {
                    Ok((revision, data)) => {
                        this.notice.clear();
                        let entry = this.entries.entry(this.selected.clone()).or_default();
                        if revision != entry.revision {
                            if !entry.revision.is_empty() {
                                this.notice = "Source changed. Edits reset.".into();
                            }
                            entry.revision = revision;
                            entry.edits = Default::default();
                        }
                        this.preview = Some(Arc::new(Image::from_bytes(ImageFormat::Png, data)));
                    }
                    Err(e) => this.notice = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn change(&mut self, cx: &mut Context<Self>, redraw: bool, action: impl FnOnce(&mut Entry)) {
        let Some(entry) = self.entries.get_mut(&self.selected) else {
            return;
        };
        let previous = entry.clone();
        action(entry);
        if let Err(e) = self.library.store("images.json", &self.entries) {
            self.entries.insert(self.selected.clone(), previous);
            self.notice = e;
        } else if redraw {
            self.show(self.selected.clone(), cx);
        }
    }

    fn label(&mut self, group: &str, cx: &mut Context<Self>) {
        let key = self.label.read(cx).value().trim().to_owned();
        if key.is_empty() || key.len() > 128 {
            self.notice = "Enter a label up to 128 bytes.".into();
            return;
        }
        self.change(cx, false, |e| {
            let set = match group {
                "Album" => &mut e.albums,
                "Collection" => &mut e.collections,
                _ => &mut e.tags,
            };
            if !set.remove(&key) {
                set.insert(key);
            }
        });
    }

    fn stage(&mut self, cx: &mut Context<Self>) {
        let name = self.selected.clone();
        let revision = self.entries[&name].revision.clone();
        let lib = self.library.clone();
        let token = self.request;
        let job = cx.background_spawn(async move {
            assets::original(&lib, &name, &revision)?;
            lib.path(&name)
        });
        cx.spawn(async move |entity, cx| {
            let result = job.await;
            let _ = entity.update(cx, |this, cx| {
                if this.request != token {
                    return;
                }
                match result {
                    Ok(path) => cx.emit(Share::File(path)),
                    Err(e) => {
                        this.notice = e;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let name = self.selected.clone();
        let Some(entry) = self.entries.get(&name).cloned() else {
            return;
        };
        let lib = self.library.clone();
        self.notice = "Exporting full resolution…".into();
        let job = cx.background_spawn(async move { assets::export(&lib, &name, &entry) });
        cx.spawn(async move |entity, cx| {
            let result = job.await;
            let _ = entity.update(cx, |this, cx| {
                match result {
                    Ok(file) => {
                        this.notice = format!("Exported {file}");
                        if !this.files.contains(&file) {
                            this.files.push(file);
                        }
                    }
                    Err(e) => this.notice = e,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        self.filter = self.query.read(cx).value().trim().to_lowercase();
        self.offset = 0;
        cx.notify();
    }

    // Decode at most one original at a time for the visible page. Replacing
    // the task on navigation cancels the previous queue and releases its tiles.
    fn thumbnails(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        if self.tile_names == names {
            return;
        }
        self.tile_names = names.clone();
        self.tiles.retain(|name, _| names.contains(name));
        let queue: Vec<_> = names
            .into_iter()
            .filter(|n| !self.tiles.contains_key(n))
            .collect();
        let library = self.library.clone();
        self.tile_job = Some(cx.spawn(async move |entity, cx| {
            for name in queue {
                let lib = library.clone();
                let (name, data) = cx
                    .background_spawn(async move {
                        let data = assets::thumbnail(&lib, &name);
                        (name, data)
                    })
                    .await;
                if let Ok(bytes) = data {
                    if entity
                        .update(cx, |this, cx| {
                            this.tiles
                                .insert(name, Arc::new(Image::from_bytes(ImageFormat::Png, bytes)));
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }));
    }

    fn matching(&self, name: &str) -> bool {
        let entry = self.entries.get(name);
        if entry.is_some_and(|e| e.hidden) != self.hidden {
            return false;
        }
        self.filter.is_empty()
            || name.to_lowercase().contains(&self.filter)
            || self
                .metadata
                .get(name)
                .is_some_and(|m| m.to_lowercase().contains(&self.filter))
            || entry.is_some_and(|e| e.labels().to_lowercase().contains(&self.filter))
    }
}

impl Render for Images {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const PAGE: usize = 12;
        let matches: Vec<_> = self
            .files
            .iter()
            .filter(|name| self.matching(name))
            .collect();
        let count = matches.len();
        if self.offset >= count {
            self.offset = 0;
        }
        self.thumbnails(
            matches
                .into_iter()
                .skip(self.offset)
                .take(PAGE)
                .cloned()
                .collect(),
            cx,
        );
        let mut nav = div()
            .id("assets")
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .bg(rgb(PANEL))
            .w(px(250.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .text_size(px(13.))
            .child(format!(
                "{} {}",
                count,
                if count == 1 { "image" } else { "images" }
            ))
            .child(div().h(px(34.)).flex_shrink_0().child(self.query.clone()))
            .child(
                row()
                    .child(button("search", "Search", cx, Self::find))
                    .child(button("clear", "Clear", cx, |s, cx| {
                        s.query.update(cx, |q, cx| q.set("", cx));
                        s.find(cx);
                    })),
            )
            .child(
                row()
                    .child(button("rescan", "Refresh", cx, |s, cx| {
                        if let Err(e) = s.refresh(cx) {
                            s.notice = e;
                        }
                    }))
                    .child(button(
                        "hidden",
                        if self.hidden {
                            "Show library"
                        } else {
                            "Show hidden"
                        },
                        cx,
                        |s, cx| {
                            s.hidden = !s.hidden;
                            s.offset = 0;
                            s.select_visible(cx);
                        },
                    )),
            );
        if count > PAGE {
            let last = (count - 1) / PAGE * PAGE;
            nav = nav.child(
                row()
                    .child(button("prev", "Previous", cx, |s, _| {
                        s.offset = s.offset.saturating_sub(PAGE)
                    }))
                    .child(button("next", "Next", cx, move |s, _| {
                        s.offset = (s.offset + PAGE).min(last)
                    })),
            );
        }
        for (i, file) in self.tile_names.iter().enumerate() {
            let name = file.clone();
            let label = if self.entries.get(file).is_some_and(|e| e.favorite) {
                format!("★  {name}")
            } else {
                name.clone()
            };
            nav = nav.child(
                div()
                    .id(("asset", i))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .py_1()
                    .text_color(rgb(if self.selected == name {
                        MINT
                    } else {
                        0xffffff
                    }))
                    .hover(|d| d.underline())
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(44.))
                            .rounded_md()
                            .bg(rgb(0x303b34))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .when_some(self.tiles.get(file), |d, tile| {
                                d.child(img(tile.clone()).size_full().object_fit(ObjectFit::Cover))
                            }),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .on_click(cx.listener(move |s, _, _, cx| s.show(name.clone(), cx))),
            );
        }
        let mut main = div()
            .id("preview")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_xl().child(self.selected.clone()))
            .child(
                div().text_sm().text_color(rgb(MUTED)).child(
                    self.metadata
                        .get(&self.selected)
                        .cloned()
                        .unwrap_or_default(),
                ),
            );
        if let Some(image) = &self.preview {
            let entry = &self.entries[&self.selected];
            let mut labels = row().child(div().w(px(155.)).child(self.label.clone()));
            for group in ["Album", "Collection", "Tag"] {
                labels = labels.child(button(group, format!("± {group}"), cx, move |s, cx| {
                    s.label(group, cx)
                }));
            }
            main = main
                .child(
                    row()
                        .child(button("pick", "Stage original", cx, Self::stage))
                        .child(button("export", "Export PNG", cx, Self::export))
                        .child(button(
                            "favorite",
                            if entry.favorite {
                                "Unfavorite"
                            } else {
                                "Favorite"
                            },
                            cx,
                            |s, cx| s.change(cx, false, |e| e.favorite = !e.favorite),
                        ))
                        .child(button(
                            "hide",
                            if entry.hidden { "Restore" } else { "Hide" },
                            cx,
                            |s, cx| {
                                s.change(cx, false, |e| e.hidden = !e.hidden);
                                if s.entries[&s.selected].hidden != s.hidden {
                                    s.select_visible(cx);
                                }
                            },
                        )),
                )
                .child(labels)
                .child(div().text_sm().text_color(rgb(MINT)).child(entry.labels()))
                .child(
                    row()
                        .child(button("rotate", "Rotate", cx, |s, cx| {
                            s.change(cx, true, |e| e.edits.rotation = (e.edits.rotation + 1) % 4)
                        }))
                        .child(button("flip", "Mirror", cx, |s, cx| {
                            s.change(cx, true, |e| e.edits.mirror = !e.edits.mirror)
                        }))
                        .child(button("square", "Square", cx, |s, cx| {
                            s.change(cx, true, |e| e.edits.square = !e.edits.square)
                        }))
                        .child(button("gray", "Mono", cx, |s, cx| {
                            s.change(cx, true, |e| e.edits.monochrome = !e.edits.monochrome)
                        }))
                        .child(button("dark", "Darker", cx, |s, cx| {
                            s.change(cx, true, |e| {
                                e.edits.brightness = (e.edits.brightness - 15).max(-90)
                            })
                        }))
                        .child(button("light", "Lighter", cx, |s, cx| {
                            s.change(cx, true, |e| {
                                e.edits.brightness = (e.edits.brightness + 15).min(90)
                            })
                        }))
                        .child(button("reset", "Reset", cx, |s, cx| {
                            s.change(cx, true, |e| e.edits = Default::default())
                        })),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(MINT))
                        .child(self.notice.clone()),
                )
                .child(
                    img(image.clone())
                        .w_full()
                        .h(px(370.))
                        .flex_shrink_0()
                        .object_fit(ObjectFit::Contain),
                );
        } else {
            main = main.child(self.notice.clone());
        }
        div()
            .flex()
            .size_full()
            .gap_2()
            .bg(rgb(0x121513))
            .text_color(rgb(0xffffff))
            .child(nav)
            .child(main)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_retains_edits_and_labels_without_copying_files() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let library = Library::new(state.path().into(), root.path().into()).unwrap();
        let mut entry = Entry::default();
        entry.edits.rotation = 2;
        entry.favorite = true;
        entry.albums.insert("North".into());
        entry.collections.insert("Favourites".into());
        entry.tags.insert("Mountain".into());
        library
            .store("images.json", &BTreeMap::from([("ridge.jpg", entry)]))
            .unwrap();
        let catalog: BTreeMap<String, Entry> = library.load("images.json").unwrap();
        let value = &catalog["ridge.jpg"];
        assert_eq!(value.edits.rotation, 2);
        for term in ["Favorite", "North", "Favourites", "Mountain"] {
            assert!(value.labels().contains(term));
        }
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }
}
