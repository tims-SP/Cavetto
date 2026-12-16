//! Explicit staging, bounded clipboard history and portable, user-initiated sync.
use crate::{
    input::Input,
    library::{button, digest, err, row, Library, MINT, MUTED, PANEL},
    Share,
};
use cavetto_core::tasks::{valid_name, Snapshot, Status, Watch};
use gpui::{div, prelude::*, rgb, App, Context, Entity, EventEmitter, Subscription, Window};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

const STORE: &str = "board.json";
const MAX_ITEMS: usize = 128;
const BUDGET: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Content {
    Text(String),
    Article { id: String, text: String },
    Excerpt(crate::books::Excerpt),
    File { relative: String, checksum: String },
}

impl Content {
    fn checksum(lib: &Library, file: &str) -> Result<String, String> {
        use sha2::{Digest, Sha256};
        // References to large videos do not consume a second video-sized buffer.
        let mut reader = lib.open_file(file)?;
        let bytes = reader.metadata().map_err(err)?.len();
        let mut sha = Sha256::new();
        let size = std::io::copy(&mut reader.by_ref().take(bytes.saturating_add(1)), &mut sha)
            .map_err(err)?;
        if size != bytes {
            return Err("File changed during staging".into());
        }
        Ok(format!("{:x}", sha.finalize()))
    }
    pub fn checked_path(&self, lib: &Library) -> Result<PathBuf, String> {
        let Self::File { relative, checksum } = self else {
            return Err("Select a file".into());
        };
        if Self::checksum(lib, relative)? != *checksum {
            return Err("Source changed. Stage the file again.".into());
        }
        lib.path(relative)
    }
    fn label(&self) -> &str {
        match self {
            Self::Article { text, .. } | Self::Text(text) => text,
            Self::Excerpt(item) => &item.text,
            Self::File { relative, .. } => relative,
        }
    }
    pub fn resolve(&self, lib: &Library) -> Result<Vec<u8>, String> {
        match self {
            Self::Article { text, .. } | Self::Text(text) => Ok(text.as_bytes().to_vec()),
            Self::Excerpt(item) => Ok(item.to_string().into_bytes()),
            Self::File { relative, checksum } => {
                let bytes = lib.read(relative, BUDGET as u64)?;
                if digest(&bytes) != *checksum {
                    return Err("Source changed. Stage the file again.".into());
                }
                Ok(bytes)
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Item {
    origin: String,
    content: Content,
    pinned: bool,
}

impl Item {
    pub fn capture(lib: &Library, source: &str, share: &Share) -> Result<Self, String> {
        let content = match share {
            Share::Article { id, text } => {
                if id.is_empty() || text.len() > 1024 * 1024 || text.trim().is_empty() {
                    return Err("Article too large or empty".into());
                }
                Content::Article {
                    id: id.clone(),
                    text: text.clone(),
                }
            }
            Share::Text(s) => {
                if s.len() > 1024 * 1024 || s.trim().is_empty() {
                    return Err("Stage 1 byte to 1 MiB of text".into());
                }
                Content::Text(s.clone())
            }
            Share::Excerpt(item) => {
                if item.text.trim().is_empty() || item.to_string().len() > 1024 * 1024 {
                    return Err("Select up to 1 MiB of text".into());
                }
                Content::Excerpt(item.clone())
            }
            Share::File(path) => {
                let file = path
                    .strip_prefix(&lib.root)
                    .map_err(err)?
                    .to_str()
                    .ok_or("Invalid filename")?;
                let checksum = Content::checksum(lib, file)?;
                Content::File {
                    relative: file.into(),
                    checksum,
                }
            }
        };
        Ok(Self {
            origin: source.into(),
            content,
            pinned: false,
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct History {
    items: Vec<Item>,
}

impl History {
    fn insert(&mut self, mut item: Item) -> Result<(), String> {
        let mut items = self.items.clone();
        if let Some(i) = items.iter().position(|old| old.content == item.content) {
            item.pinned |= items.remove(i).pinned;
        }
        while items.len() >= MAX_ITEMS
            || items.iter().map(|i| i.content.label().len()).sum::<usize>()
                + item.content.label().len()
                > BUDGET
        {
            let Some(i) = items.iter().rposition(|i| !i.pinned) else {
                return Err("Unpin an item to free space".into());
            };
            items.remove(i);
        }
        items.insert(0, item);
        self.items = items;
        Ok(())
    }
    // Only explicit pinned text is published. An imported file reference must
    // never implicitly authorize a local path on a different machine.
    fn merge(&mut self, bytes: &[u8]) -> Result<(), String> {
        let incoming: Vec<String> = serde_json::from_slice(bytes).map_err(err)?;
        if incoming.len() > MAX_ITEMS {
            return Err("Too many entries".into());
        }
        let mut next = self.clone();
        for text in incoming.into_iter().rev() {
            if text.trim().is_empty() || text.len() > 1024 * 1024 {
                return Err("Invalid shared item".into());
            }
            if next
                .items
                .iter()
                .any(|i| i.pinned && i.content.label() == text)
            {
                continue;
            }
            next.insert(Item {
                origin: "Sync".into(),
                content: Content::Text(text),
                pinned: true,
            })?;
        }
        *self = next;
        Ok(())
    }
}

pub enum Action {
    Export(Content, String),
    Open(Content),
    Receipts,
    Cancel,
    Capture(bool),
    Paste,
    Copy(String),
}
pub struct Board {
    lib: Library,
    history: History,
    status: String,
    pinned: bool,
    selected: usize,
    watch: Option<Watch>,
    filename: Entity<Input>,
    entry: Entity<Input>,
    capture: bool,
    last: String,
    activation: Option<Subscription>,
    session: u64,
    receipts: Option<Vec<Snapshot>>,
    pending: bool,
}
impl EventEmitter<Action> for Board {}
impl Board {
    pub fn open(lib: Library, cx: &mut App) -> Result<Entity<Self>, String> {
        let history: History = lib.load(STORE)?;
        Ok(cx.new(|cx| {
            let filename = cx.new(|cx| Input::new("New filename", cx));
            let entry = cx.new(|cx| Input::new("Text, link or JSON", cx));
            let mut board = Self {
                lib,
                history,
                status: "Private history · capture off".into(),
                selected: 0,
                pinned: false,
                watch: None,
                filename,
                entry,
                capture: false,
                last: String::new(),
                activation: None,
                session: 0,
                receipts: None,
                pending: false,
            };
            board.select(0, cx);
            board
        }))
    }
    pub fn show_receipts(&mut self, history: Vec<Snapshot>, cx: &mut Context<Self>) {
        self.receipts = Some(history);
        cx.notify();
    }
    pub fn set_pending(&mut self, pending: bool, cx: &mut Context<Self>) {
        self.pending = pending;
        cx.notify();
    }
    pub fn set_notice(&mut self, value: String, cx: &mut Context<Self>) {
        self.status = value;
        cx.notify()
    }
    pub fn watch(&mut self, watch: Watch, cx: &mut Context<Self>) {
        self.watch = Some(watch);
        self.set_notice("Saving…".into(), cx)
    }
    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        let name = match self.history.items.get(index).map(|i| &i.content) {
            Some(Content::File { relative, .. }) => format!(
                "copy-{}",
                Path::new(relative)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
            _ => "clipping.txt".into(),
        };
        self.filename.update(cx, |f, cx| f.set(name, cx));
    }
    fn apply(&mut self, h: History, cx: &mut Context<Self>) -> Result<(), String> {
        self.lib.store(STORE, &h)?;
        self.history = h;
        self.receipts = None;
        cx.notify();
        Ok(())
    }
    pub fn accept(&mut self, item: Item, cx: &mut Context<Self>) -> Result<(), String> {
        let mut next = self.history.clone();
        next.insert(item)?;
        self.apply(next, cx)?;
        self.pinned = false;
        self.select(0, cx);
        self.status = "Added to board".into();
        Ok(())
    }
    fn add_text(&mut self, origin: &str, s: String, cx: &mut Context<Self>) {
        match Item::capture(&self.lib, origin, &Share::Text(s))
            .and_then(|item| self.accept(item, cx))
        {
            Ok(()) if origin == "Note" => self.entry.update(cx, |f, cx| f.set("", cx)),
            Ok(()) => {}
            Err(e) => self.status = e,
        }
    }
    // Clipboard updates may arrive while a user edits a filename or a note.
    // Keep the selected item stable when deduplication reorders the history.
    fn record(&mut self, text: String, cx: &mut Context<Self>) -> Result<(), String> {
        let item = Item::capture(&self.lib, "Clipboard", &Share::Text(text))?;
        let mut next = self.history.clone();
        next.insert(item)?;
        let selected = self.history.items.get(self.selected).and_then(|old| {
            next.items
                .iter()
                .position(|entry| entry.content == old.content)
        });
        self.lib.store(STORE, &next)?;
        self.history = next;
        self.selected = selected.unwrap_or(if self.pinned { usize::MAX } else { 0 });
        self.status = "Clipboard text recorded".into();
        cx.notify();
        Ok(())
    }
    pub fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = cx.read_from_clipboard().and_then(|c| c.text()) {
            self.last = digest(s.as_bytes());
            self.add_text("Clipboard", s, cx);
        } else {
            self.status = "No clipboard text".into()
        }
    }
    pub fn visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if !visible && self.capture {
            self.set_capture(None, cx);
            cx.emit(Action::Capture(false));
        }
    }
    pub fn recording(&self) -> bool {
        self.capture
    }
    pub fn set_capture(&mut self, permit: Option<std::sync::Weak<()>>, cx: &mut Context<Self>) {
        let enabled = permit.is_some();
        self.capture = enabled;
        self.session = self.session.wrapping_add(1);
        let session = self.session;
        self.status = if enabled {
            "Recording clipboard text while this panel is visible and focused"
        } else {
            "Capture off"
        }
        .into();
        cx.notify();
        let Some(permit) = permit else {
            return;
        };
        self.last = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .map(|s| digest(s.as_bytes()))
            .unwrap_or_default();
        cx.spawn(async move |view, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(750))
                .await;
            let keep = view
                .update(cx, |s, cx| {
                    if !s.capture || s.session != session {
                        return false;
                    }
                    // The gateway drops the only strong reference on revoke or
                    // retirement, even if a polling timer is already in flight.
                    if permit.upgrade().is_none() {
                        s.set_capture(None, cx);
                        return false;
                    }
                    {
                        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                            let hash = digest(text.as_bytes());
                            if s.last != hash {
                                s.last = hash;
                                if let Err(e) = s.record(text, cx) {
                                    s.status = e;
                                }
                                cx.notify();
                            }
                        }
                    }
                    true
                })
                .unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
    }
    fn sync(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let name = self.filename.read(cx).value();
        if !valid_name(&name) || !name.ends_with(".board.json") {
            return Err(
                "Enter a new *.board.json name to publish, or an existing one to merge".into(),
            );
        }
        let path = self.lib.root.join(&name);
        if path.try_exists().map_err(err)? {
            let data = self.lib.read(&name, BUDGET as u64)?;
            let mut next = self.history.clone();
            next.merge(&data)?;
            self.apply(next, cx)?;
            self.pinned = false;
            self.select(0, cx);
            self.status = "Merged shared text. Existing file unchanged.".into();
        } else {
            let pinned: Vec<_> = self
                .history
                .items
                .iter()
                .filter_map(|i| match &i.content {
                    Content::Article { text: t, .. } | Content::Text(t) if i.pinned => {
                        Some(t.clone())
                    }
                    Content::Excerpt(item) if i.pinned => Some(item.to_string()),
                    _ => None,
                })
                .collect();
            if pinned.is_empty() {
                return Err("Pin text before sharing".into());
            }
            let data = serde_json::to_vec(&pinned).map_err(err)?;
            if data.len() > BUDGET {
                return Err("Sync file exceeds 8 MiB".into());
            }
            if self.watch.is_some() || self.pending {
                return Err("Wait for the current save".into());
            }
            cx.emit(Action::Export(
                Content::Text(String::from_utf8(data).map_err(err)?),
                name,
            ));
        }
        Ok(())
    }
    fn poll(&mut self, w: &mut Window) {
        let Some(task) = &self.watch else { return };
        self.status = match task.latest() {
            Ok(s) if !s.is_terminal() => {
                w.request_animation_frame();
                format!("Saving {} of {} bytes", s.completed, s.total)
            }
            result => {
                self.watch = None;
                match result.map(|s| s.status) {
                    Ok(Status::Succeeded(r)) => format!("Saved {} · {} bytes", r.name, r.bytes),
                    Ok(Status::Failed(e)) => format!("Save failed · {e:?}"),
                    Ok(_) => "Cancelled".into(),
                    Err(e) => e,
                }
            }
        }
    }
}
impl Render for Board {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.activation.is_none() {
            self.activation = Some(cx.observe_window_activation(w, |s, w, cx| {
                if !w.is_window_active() {
                    s.visible(false, cx);
                }
            }));
        }
        self.poll(w);
        let mut list = div().id("history").flex_1().min_h_0().overflow_y_scroll();
        if self.history.items.is_empty()
            || self.pinned && !self.history.items.iter().any(|i| i.pinned)
        {
            list = list.child(
                div()
                    .p_4()
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .child(if self.pinned {
                        "No pinned items"
                    } else {
                        "Your staging board is empty"
                    })
                    .child(div().mt_2().text_color(rgb(MUTED)).child(if self.pinned {
                        "Select a clipping and press Pin."
                    } else {
                        "Stage a note here, or send an article, file or excerpt from another app."
                    })),
            );
        }
        for (i, item) in self
            .history
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| !self.pinned || i.pinned)
        {
            let text = item.content.label().chars().take(90).collect::<String>();
            list = list.child(
                div()
                    .id(("clip", i))
                    .mb_2()
                    .rounded_md()
                    .p_3()
                    .bg(rgb(if i == self.selected { 0x35483d } else { PANEL }))
                    .cursor_pointer()
                    .child(div().text_sm().text_color(rgb(MINT)).child(format!(
                        "{}{}",
                        if item.pinned { "Pinned · " } else { "" },
                        item.origin
                    )))
                    .child(text)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.select(i, cx);
                        cx.notify();
                    })),
            );
        }
        if let Some(history) = &self.receipts {
            list = div().id("receipts").flex_1().min_h_0().overflow_y_scroll();
            if history.is_empty() {
                list = list.child("No file transfers yet.");
            }
            for task in history {
                let status = match &task.status {
                    Status::Succeeded(r) => format!(
                        "Saved {} · {} bytes · SHA-256 {}",
                        r.name, r.bytes, r.sha256
                    ),
                    other => format!("{other:?} · {} / {} bytes", task.completed, task.total),
                };
                list = list.child(div().mb_2().p_3().rounded_md().bg(rgb(PANEL)).child(status));
            }
        }
        let mut actions = row();
        if let Some(item) = self
            .history
            .items
            .get(self.selected)
            .filter(|_| self.receipts.is_none())
        {
            let content = item.content.clone();
            actions = actions.child(button(
                "export",
                "Save new copy",
                cx,
                move |s: &mut Self, cx| {
                    if s.watch.is_none() && !s.pending {
                        cx.emit(Action::Export(content.clone(), s.filename.read(cx).value()))
                    }
                },
            ));
            match &item.content {
                Content::File { .. } => {
                    let file = item.content.clone();
                    actions = actions.child(button("open", "Open", cx, move |_, cx| {
                        cx.emit(Action::Open(file.clone()))
                    }));
                }
                content => {
                    let value = match content {
                        Content::Excerpt(item) => item.to_string(),
                        _ => content.label().to_owned(),
                    };
                    actions = actions.child(button("copy", "Copy", cx, move |_, cx| {
                        cx.emit(Action::Copy(value.clone()))
                    }));
                }
            }
            actions = actions
                .child(button(
                    "pin",
                    if item.pinned { "Unpin" } else { "Pin" },
                    cx,
                    |s: &mut Self, cx| {
                        let mut next = s.history.clone();
                        let item = &mut next.items[s.selected];
                        item.pinned = !item.pinned;
                        if let Err(e) = s.apply(next, cx) {
                            s.status = e
                        } else {
                            s.pinned = false;
                        }
                    },
                ))
                .child(button("forget", "Forget", cx, |s: &mut Self, cx| {
                    let mut next = s.history.clone();
                    next.items.remove(s.selected);
                    if let Err(e) = s.apply(next, cx) {
                        s.status = e
                    } else {
                        s.pinned = false;
                        s.select(0, cx)
                    }
                }));
        }
        // Keep the filename and action targets in place while a task runs.
        // A wrapped Cancel button could appear under a second click on Save.
        let mut status = row()
            .text_sm()
            .text_color(rgb(MUTED))
            .child(self.status.clone());
        if self.watch.is_some() {
            status = status.child(button("cancel", "Cancel", cx, |_, cx| {
                cx.emit(Action::Cancel)
            }))
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                row()
                    .child(self.entry.clone())
                    .child(button("add", "Stage", cx, |s: &mut Self, cx| {
                        s.add_text("Note", s.entry.read(cx).value(), cx)
                    }))
                    .child(button("paste", "Paste", cx, |_, cx| cx.emit(Action::Paste))),
            )
            .child(
                row()
                    .child(button(
                        "capture",
                        if self.capture {
                            "Stop capture"
                        } else {
                            "Record clipboard text"
                        },
                        cx,
                        |s: &mut Self, cx| cx.emit(Action::Capture(!s.capture)),
                    ))
                    .child(button(
                        "history-toggle",
                        if self.receipts.is_some() {
                            "Clips"
                        } else {
                            "Saves"
                        },
                        cx,
                        |s: &mut Self, cx| {
                            if s.receipts.is_some() {
                                s.receipts = None;
                            } else {
                                cx.emit(Action::Receipts);
                            }
                        },
                    ))
                    .child(button(
                        "mode",
                        if self.pinned {
                            "Show all"
                        } else {
                            "Pinned only"
                        },
                        cx,
                        |s: &mut Self, cx| {
                            s.receipts = None;
                            s.pinned = !s.pinned;
                            let selected = s
                                .history
                                .items
                                .iter()
                                .position(|i| !s.pinned || i.pinned)
                                .unwrap_or(usize::MAX);
                            s.select(selected, cx);
                        },
                    )),
            )
            .child(status)
            .child(list)
            .child(row().child(self.filename.clone()).child(button(
                "sync",
                "Sync pinned text",
                cx,
                |s: &mut Self, cx| {
                    if let Err(e) = s.sync(cx) {
                        s.status = e
                    }
                },
            )))
            .child(actions)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sync_is_idempotent_and_never_imports_a_file_reference() {
        let mut h = History::default();
        for _ in 0..2 {
            h.merge(br#"["a","b"]"#).unwrap();
        }
        assert_eq!(h.items.len(), 2);
        assert!(h.merge(br#"[{"File":{"relative":"data"}}]"#).is_err());
        assert_eq!(h.items.len(), 2);
        assert!(h.items.iter().all(|i| i.pinned));
    }
    #[test]
    fn delivery_rejects_changed_sources() {
        let root = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let lib = Library::new(state.path().into(), root.path().into()).unwrap();
        let file = root.path().join("photo.png");
        std::fs::write(&file, "first").unwrap();
        let item = Item::capture(&lib, "images", &Share::File(file.clone())).unwrap();
        std::fs::write(file, "second").unwrap();
        assert!(item.content.resolve(&lib).is_err());
    }
}
