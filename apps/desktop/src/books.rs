//! Local reader. Import indexes the selected file. Positions are bound to its content.
mod parse;
use crate::{input::Input, library::*, Share};
use gpui::{div, prelude::*, px, rgb, Context, Entity, EventEmitter, Window};
use parse::{Book, EXTENSIONS, LIMIT};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Stdio};

/// A portable quotation. The one-based passage and digest locate the source
/// without granting access to the reader's files or annotations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excerpt {
    pub title: String,
    pub chapter: String,
    pub passage: usize,
    pub text: String,
    pub revision: String,
}

impl std::fmt::Display for Excerpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}\n\n— {} · {} · passage {}",
            self.text, self.title, self.chapter, self.passage
        )
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Reading {
    at: usize,
    bookmarks: BTreeSet<usize>,
    highlights: BTreeSet<usize>,
    notes: BTreeMap<usize, String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Shelf {
    last: Option<String>,
    titles: BTreeMap<String, String>,
    readings: BTreeMap<String, Reading>,
    font: u8,
    paper: bool,
    serif: bool,
}

pub struct Books {
    library: Library,
    files: Vec<String>,
    shelf: Shelf,
    current: Option<Book>,
    revision: String,
    notice: String,
    search: Entity<Input>,
    note: Entity<Input>,
    speech: Option<Child>,
    opening: u64,
    shelf_start: usize,
    page_scroll: gpui::ScrollHandle,
}

impl EventEmitter<Share> for Books {}

impl Drop for Books {
    fn drop(&mut self) {
        self.silence();
    }
}

impl Books {
    pub fn open(
        state: PathBuf,
        library: PathBuf,
        cx: &mut gpui::App,
    ) -> Result<Entity<Self>, String> {
        let library = Library::new(state, library)?;
        let shelf: Shelf = library.load("shelf.json")?;
        let files = library.scan(EXTENSIONS)?;
        Ok(cx.new(|cx: &mut Context<Self>| {
            let mut this = Self {
                files,
                library,
                shelf,
                current: None,
                revision: String::new(),
                notice: "Open a publication to add it to your shelf.".into(),
                search: cx.new(|cx| Input::new("Search in book", cx)),
                note: cx.new(|cx| Input::new("Note for selected passage", cx)),
                speech: None,
                opening: 0,
                shelf_start: 0,
                page_scroll: Default::default(),
            };
            cx.subscribe(&this.search, |this, _, _: &crate::input::Submit, cx| {
                this.find(cx)
            })
            .detach();
            if let Some(name) = this
                .shelf
                .last
                .clone()
                .filter(|name| this.files.contains(name))
                .or_else(|| this.files.first().cloned())
            {
                this.import(name, cx);
            }
            this
        }))
    }

    pub fn select(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<(), String> {
        let name = self.library.relative(&path, EXTENSIONS)?;
        if !self.files.contains(&name) {
            self.files.push(name.clone());
        }
        self.import(name, cx);
        Ok(())
    }

    fn import(&mut self, name: String, cx: &mut Context<Self>) {
        self.opening += 1;
        let token = self.opening;
        self.notice = format!("Opening {name}…");
        let library = self.library.clone();
        let task = cx.background_spawn(async move {
            let data = library.read(&name, LIMIT)?;
            Ok::<_, String>((Book::parse(&name, &data)?, digest(&data), name))
        });
        cx.spawn(async move |entity, cx| {
            let result = task.await;
            let _ = entity.update(cx, |this, cx| {
                if this.opening != token {
                    return;
                }
                match result {
                    Ok((book, id, name)) => {
                        this.shelf.last = Some(name.clone());
                        this.shelf.titles.insert(name, book.title.clone());
                        let at = this
                            .shelf
                            .readings
                            .entry(id.clone())
                            .or_default()
                            .at
                            .min(book.passages.len() - 1);
                        this.current = Some(book);
                        this.revision = id;
                        this.go(at, cx);
                    }
                    Err(e) => this.notice = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn persist(&mut self) {
        if let Err(e) = self.library.store("shelf.json", &self.shelf) {
            self.notice = format!("Not saved: {e}");
        }
    }

    fn reading(&self) -> &Reading {
        &self.shelf.readings[&self.revision]
    }
    fn edit(&mut self) -> &mut Reading {
        self.shelf.readings.get_mut(&self.revision).unwrap()
    }

    fn go(&mut self, at: usize, cx: &mut Context<Self>) {
        self.silence();
        let Some(book) = self.current.as_ref() else {
            return;
        };
        let at = at.min(book.passages.len() - 1);
        self.notice = format!(
            "{}  ·  {}%  ·  passage {} of {}",
            book.chapters[book.chapter(at)].1,
            (at + 1) * 100 / book.passages.len(),
            at + 1,
            book.passages.len()
        );
        self.edit().at = at;
        self.page_scroll.scroll_to_top_of_item(at % 4);
        let note = self.reading().notes.get(&at).cloned().unwrap_or_default();
        self.note.update(cx, |field, cx| field.set(&note, cx));
        self.persist();
        cx.notify();
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let Some(book) = self.current.as_ref() else {
            return;
        };
        let query = self.search.read(cx).value().trim().to_lowercase();
        if query.is_empty() {
            return;
        }
        let start = self.reading().at + 1;
        if let Some(at) = (start..book.passages.len()).chain(0..start).find(|&at| {
            book.passages[at].to_lowercase().contains(&query)
                || self
                    .reading()
                    .notes
                    .get(&at)
                    .is_some_and(|s| s.to_lowercase().contains(&query))
        }) {
            self.go(at, cx);
        } else {
            self.notice = "No matching passage or note".into();
            cx.notify();
        }
    }

    fn silence(&mut self) {
        if let Some(mut child) = self.speech.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn speak(&mut self) {
        self.silence();
        let Some(book) = &self.current else { return };
        let text = &book.passages[self.reading().at];
        for program in ["espeak-ng", "espeak", "say"] {
            if let Ok(mut child) = crate::child_command(program).stdin(Stdio::piped()).spawn() {
                let result = child.stdin.take().unwrap().write_all(text.as_bytes());
                self.speech = Some(child);
                self.notice = result
                    .map(|_| "Sent to speech engine".to_string())
                    .unwrap_or_else(err);
                return;
            }
        }
        self.notice = "Read aloud needs espeak-ng, espeak or macOS say".into();
    }
}

fn toggle(marks: &mut BTreeSet<usize>, at: usize) {
    if !marks.remove(&at) {
        marks.insert(at);
    }
}

impl Render for Books {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut nav = div()
            .id("shelf")
            .w(px(235.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(PANEL))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(13.))
            .child(
                row()
                    .child("Bookshelf")
                    .child(button("rescan", "Refresh", cx, |s, _| {
                        match s.library.scan(EXTENSIONS) {
                            Ok(files) => s.files = files,
                            Err(e) => s.notice = e,
                        }
                    })),
            );
        const PAGE: usize = 24;
        if self.shelf_start >= self.files.len() {
            self.shelf_start = 0;
        }
        if self.files.len() > PAGE {
            let last = (self.files.len() - 1) / PAGE * PAGE;
            nav = nav.child(
                row()
                    .child(button("shelf-prev", "Previous", cx, |s, _| {
                        s.shelf_start = s.shelf_start.saturating_sub(PAGE)
                    }))
                    .child(button("shelf-next", "Next", cx, move |s, _| {
                        s.shelf_start = (s.shelf_start + PAGE).min(last)
                    })),
            );
        }
        for (i, name) in self
            .files
            .iter()
            .skip(self.shelf_start)
            .take(PAGE)
            .enumerate()
        {
            let label = self.shelf.titles.get(name).unwrap_or(name).clone();
            let name = name.clone();
            nav = nav.child(
                div()
                    .id(("publication", i))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .text_color(rgb(if self.shelf.last.as_ref() == Some(&name) {
                        MINT
                    } else {
                        0xffffff
                    }))
                    .hover(|d| d.underline())
                    .child(label)
                    .on_click(cx.listener(move |s, _, _, cx| s.import(name.clone(), cx))),
            );
        }
        let mut main = div()
            .id("pages")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3();
        if let Some(book) = &self.current {
            let at = self.reading().at;
            let page_start = at / 4 * 4;
            nav = nav.child(div().mt_4().text_color(rgb(MUTED)).child("CONTENTS"));
            for (i, (start, name)) in book.chapters.iter().enumerate() {
                let position = *start;
                nav = nav.child(
                    div()
                        .id(("chapter", i))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .text_color(rgb(if i == book.chapter(at) {
                            MINT
                        } else {
                            0xffffff
                        }))
                        .hover(|d| d.underline())
                        .child(name.clone())
                        .on_click(cx.listener(move |s, _, _, cx| s.go(position, cx))),
                );
            }
            nav = nav.child(div().mt_4().text_color(rgb(MUTED)).child("MARKS & NOTES"));
            let reading = self.reading();
            for n in reading
                .bookmarks
                .iter()
                .chain(&reading.highlights)
                .chain(reading.notes.keys())
                .copied()
                .collect::<BTreeSet<_>>()
            {
                if let Some(text) = book.passages.get(n) {
                    let snippet = reading
                        .notes
                        .get(&n)
                        .unwrap_or(text)
                        .chars()
                        .take(44)
                        .collect::<String>();
                    nav = nav.child(button(
                        ("mark", n),
                        format!("{}  {snippet}", n + 1),
                        cx,
                        move |s, cx| s.go(n, cx),
                    ));
                }
            }
            let size = if self.shelf.font == 0 {
                19
            } else {
                self.shelf.font.clamp(14, 32)
            };
            let paper = self.shelf.paper;
            let controls = row()
                .child(button("prev", "Previous", cx, move |s, cx| {
                    s.go(page_start.saturating_sub(4), cx)
                }))
                .child(button("next", "Next", cx, move |s, cx| {
                    s.go(page_start + 4, cx)
                }))
                .child(button("minus", "A−", cx, move |s, _| {
                    s.shelf.font = (size - 1).max(14);
                    s.persist();
                }))
                .child(button("plus", "A+", cx, move |s, _| {
                    s.shelf.font = (size + 1).min(32);
                    s.persist();
                }))
                .child(button(
                    "font",
                    if self.shelf.serif { "Sans" } else { "Serif" },
                    cx,
                    |s, _| {
                        s.shelf.serif = !s.shelf.serif;
                        s.persist();
                    },
                ))
                .child(button(
                    "theme",
                    if paper { "Night" } else { "Paper" },
                    cx,
                    |s, _| {
                        s.shelf.paper = !s.shelf.paper;
                        s.persist();
                    },
                ))
                .child(div().w(px(160.)).child(self.search.clone()))
                .child(button("find", "Find next", cx, Self::find));
            let tools = row()
                .child(button(
                    "bookmark",
                    if reading.bookmarks.contains(&at) {
                        "Unmark"
                    } else {
                        "Bookmark"
                    },
                    cx,
                    move |s, _| {
                        toggle(&mut s.edit().bookmarks, at);
                        s.persist();
                    },
                ))
                .child(button(
                    "highlight",
                    if reading.highlights.contains(&at) {
                        "Clear highlight"
                    } else {
                        "Highlight"
                    },
                    cx,
                    move |s, _| {
                        toggle(&mut s.edit().highlights, at);
                        s.persist();
                    },
                ))
                .child(button("excerpt", "Stage excerpt", cx, |s, cx| {
                    if let Some(book) = &s.current {
                        cx.emit(Share::Excerpt(book.excerpt(s.reading().at, &s.revision)));
                    }
                }))
                .child(button("listen", "Read aloud", cx, |s, _| s.speak()))
                .child(button("silence", "Stop", cx, |s, _| s.silence()));
            let notes = row()
                .child(div().w(px(270.)).child(self.note.clone()))
                .child(button("save-note", "Save note", cx, move |s, cx| {
                    let note = s.note.read(cx).value();
                    if note.trim().is_empty() {
                        s.edit().notes.remove(&at);
                    } else {
                        s.edit().notes.insert(at, note);
                    }
                    s.notice = "Note updated".into();
                    s.persist();
                }));
            let mut page = div()
                .id("reading-text")
                .track_scroll(&self.page_scroll)
                .overflow_y_scroll()
                .min_h(px(170.))
                .flex_1()
                .bg(rgb(if paper { 0xf6efdc } else { PANEL }))
                .text_color(rgb(if paper { 0x272221 } else { 0xe8edeb }))
                .p_4()
                .rounded_lg()
                .flex()
                .flex_col()
                .gap_3()
                .text_size(px(size as f32))
                .line_height(px(size as f32 * 1.65))
                .when(self.shelf.serif, |d| d.font_family("DejaVu Serif"));
            for (n, text) in book.passages.iter().enumerate().skip(page_start).take(4) {
                page = page.child(
                    div()
                        .id(("passage", n))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .py_2()
                        .pl_3()
                        .border_l_2()
                        .border_color(rgb(if n == at {
                            0x78ae86
                        } else if paper {
                            0xf6efdc
                        } else {
                            PANEL
                        }))
                        .when(reading.highlights.contains(&n), |d| {
                            d.bg(rgb(if paper { 0xedd596 } else { 0x594d23 }))
                        })
                        .child(text.clone())
                        .on_click(cx.listener(move |s, _, _, cx| s.go(n, cx))),
                );
            }
            main = main
                .child(div().text_xl().child(book.title.clone()))
                .when(!book.author.is_empty(), |d| d.child(book.author.clone()))
                .child(controls.flex_shrink_0())
                .child(tools.flex_shrink_0())
                .child(notes.flex_shrink_0())
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(MINT))
                        .child(self.notice.clone()),
                )
                .child(page);
        } else {
            main = main
                .child("Open a book")
                .child("Add EPUB, TXT, HTML or Markdown to your library, then refresh.")
                .child(self.notice.clone());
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
    fn annotations_persist_against_content_and_are_isolated_by_library() {
        let temp = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let open = |path: &std::path::Path| Library::new(state.path().into(), path.into()).unwrap();
        let lib = open(temp.path());
        let revision = digest(b"First edition");
        let mut shelf = Shelf {
            last: Some("book.txt".into()),
            paper: true,
            font: 21,
            ..Default::default()
        };
        let r = shelf.readings.entry(revision.clone()).or_default();
        r.at = 17;
        toggle(&mut r.bookmarks, 17);
        toggle(&mut r.highlights, 17);
        r.notes.insert(17, "Discuss at club".into());
        lib.store("shelf.json", &shelf).unwrap();
        let mut loaded: Shelf = open(temp.path()).load("shelf.json").unwrap();
        assert_eq!(loaded.font, 21);
        assert!(loaded.paper);
        assert!(!loaded.readings.contains_key(&digest(b"Updated edition")));
        let r = loaded.readings.get_mut(&revision).unwrap();
        assert_eq!(r.at, 17);
        assert!(r.bookmarks.contains(&17));
        assert!(r.highlights.contains(&17));
        assert_eq!(r.notes[&17], "Discuss at club");
        toggle(&mut r.bookmarks, 17);
        assert!(r.bookmarks.is_empty());
        assert!(open(other.path())
            .load::<Shelf>("shelf.json")
            .unwrap()
            .readings
            .is_empty());
    }
}
