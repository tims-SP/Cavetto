//! User-selected local library and optional WebDAV collection.
mod dav;
mod local;
#[cfg(test)]
mod tests;

use crate::{
    input::{Input, Submit},
    library::{button, err, row, MINT, MUTED, PANEL},
    Share,
};
use dav::{Dav, Methods};
use gpui::{div, prelude::*, px, rgb, uniform_list, Context, Entity, EventEmitter, Window};
use local::{Entry, Listing, Local, Progress};
use std::io::{Error, Result as IoResult};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

pub struct Files {
    local: Local,
    server: Result<Arc<Dav>, String>,
    local_dir: PathBuf,
    remote_dir: PathBuf,
    methods: Methods,
    remote: bool,
    listing: Listing,
    recent: Recent,
    selected: Option<Entry>,
    pending: Option<Confirm>,
    staged: Option<(Entry, bool)>,
    search: Entity<Input>,
    filename: Entity<Input>,
    status: String,
    error: bool,
    preview: String,
    busy: Option<Arc<Progress>>,
    sending_subtitles: bool,
}

// The last complete local browse owns this view. Remote results, names of
// hidden entries, file contents and absolute paths never enter the panel.
#[derive(Default)]
struct Recent {
    names: Vec<String>,
    count: usize,
}

impl Recent {
    fn from_listing(list: &Listing) -> Self {
        let mut files = list
            .entries
            .iter()
            .filter_map(|entry| {
                let local::Revision::Local(_, _, changed, nanos) = entry.revision else {
                    return None;
                };
                let hidden = entry
                    .path
                    .iter()
                    .any(|part| part.as_encoded_bytes().starts_with(b"."));
                (!entry.folder && !hidden).then_some(((changed, nanos), entry.name()))
            })
            .collect::<Vec<_>>();
        let count = files.len();
        files.sort_by_key(|(stamp, _)| std::cmp::Reverse(*stamp));
        Self {
            count,
            names: files
                .into_iter()
                .take(8)
                .map(|(_, name)| name.to_owned())
                .collect(),
        }
    }
}

impl Files {
    pub(crate) fn widget_panel(&self) -> impl IntoElement + 'static {
        let mut panel = div();
        if self.recent.names.is_empty() {
            panel = panel.child("No recent local files");
        }
        for name in &self.recent.names {
            panel = panel.child(div().truncate().child(name.clone()));
        }
        panel
    }

    pub(crate) fn widget_count(&self, _grant: &crate::widgets::CountGrant) -> usize {
        self.recent.count
    }
}

impl EventEmitter<Share> for Files {}
impl EventEmitter<SubtitleRequest> for Files {}

/// One explicit selection authorizes a single read of that WebDAV revision.
/// The shell can bind this request to an existing playback session before I/O.
#[derive(Clone)]
pub struct SubtitleRequest {
    server: Arc<Dav>,
    item: Entry,
    consumed: Arc<AtomicBool>,
}

impl SubtitleRequest {
    fn new(server: Arc<Dav>, item: Entry) -> Self {
        Self {
            server,
            item,
            consumed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn read(&self) -> Result<Vec<u8>, String> {
        if self.consumed.swap(true, Ordering::AcqRel) {
            return Err("Subtitle request already used".into());
        }
        self.server.subtitles(&self.item).map_err(err)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        if let Some(job) = &self.busy {
            job.stop.store(true, Ordering::Relaxed);
        }
    }
}

enum Confirm {
    Delete(Entry),
    Upload(Entry),
}

enum Outcome {
    Browse {
        remote: bool,
        folder: PathBuf,
        recent: Option<Recent>,
        listing: Listing,
        methods: Methods,
        note: String,
    },
    Modified(&'static str),
    Pasted(bool),
    Preview(String),
    Done(String),
    Shared(PathBuf),
}

fn size_label(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KiB", n as f64 / 1024.)
    } else {
        format!("{:.1} MiB", n as f64 / 1048576.)
    }
}

impl Files {
    pub fn open(
        state: PathBuf,
        library: PathBuf,
        cx: &mut gpui::App,
    ) -> Result<Entity<Self>, String> {
        let local = Local::open(&library, &state).map_err(err)?;
        let server = Dav::configured().map(Arc::new).map_err(err);
        Ok(cx.new(|cx: &mut Context<Self>| {
            let search = cx.new(|cx| Input::new("Search by name", cx));
            cx.subscribe(&search, |this, _, _: &Submit, cx| this.find(cx))
                .detach();
            let mut this = Self {
                local,
                server,
                local_dir: PathBuf::new(),
                remote_dir: PathBuf::new(),
                methods: Methods::default(),
                remote: false,
                listing: Listing::default(),
                recent: Recent::default(),
                selected: None,
                pending: None,
                staged: None,
                search,
                filename: cx.new(|cx| Input::new("File or folder name", cx)),
                status: String::new(),
                error: false,
                preview: String::new(),
                busy: None,
                sending_subtitles: false,
            };
            this.reload("", cx);
            this
        }))
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.error = true;
    }

    pub fn subtitle_result(&mut self, result: Result<(), String>, cx: &mut Context<Self>) {
        self.sending_subtitles = false;
        match result {
            Ok(()) => {
                self.status = "Subtitles sent to Video".into();
                self.error = false;
            }
            Err(message) => self.fail(message),
        }
        cx.notify();
    }

    fn job(
        &mut self,
        label: &'static str,
        cx: &mut Context<Self>,
        work: impl FnOnce(Arc<Progress>) -> IoResult<Outcome> + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.pending = None;
        self.status = label.into();
        self.error = false;
        let progress = Arc::new(Progress::default());
        self.busy = Some(progress.clone());
        let tick = progress.clone();
        let task = cx.background_spawn(async move {
            progress.check()?;
            work(progress)
        });
        cx.spawn(async move |entity, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let active = entity.update(cx, |this, cx| {
                if this.busy.as_ref().is_some_and(|p| Arc::ptr_eq(&tick, p)) {
                    cx.notify();
                    true
                } else {
                    false
                }
            });
            if !matches!(active, Ok(true)) {
                break;
            }
        })
        .detach();
        cx.spawn(async move |entity, cx| {
            let result = task.await;
            let _ = entity.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(Outcome::Browse {
                        recent,
                        remote,
                        folder,
                        listing,
                        methods,
                        note,
                    }) => {
                        if let Some(recent) = recent {
                            this.recent = recent;
                        }
                        this.remote = remote;
                        if remote {
                            this.methods = methods;
                            this.remote_dir = folder;
                        } else {
                            this.local_dir = folder;
                        }
                        this.selected = None;
                        this.preview.clear();
                        this.filename.update(cx, |field, cx| field.set("", cx));
                        let count = listing.entries.len();
                        let mut info = if count == 1 {
                            "1 item".to_owned()
                        } else {
                            format!("{count} items")
                        };
                        if listing.skipped > 0 {
                            info.push_str(&format!("  ·  {} unavailable", listing.skipped));
                        }
                        if listing.partial {
                            info.push_str("  ·  Partial results, narrow the folder");
                        }
                        this.status = if note.is_empty() {
                            info
                        } else {
                            format!("{note}  ·  {info}")
                        };
                        this.listing = listing;
                    }
                    Ok(Outcome::Modified(note)) => this.reload(note, cx),
                    Ok(Outcome::Pasted(moving)) => {
                        this.staged = None;
                        this.reload(if moving { "Moved" } else { "Copied" }, cx);
                    }
                    Ok(Outcome::Shared(path)) => {
                        this.status = path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        cx.emit(Share::File(path));
                    }
                    Ok(Outcome::Preview(text)) => {
                        this.preview = text;
                        this.status = "Preview ready".into();
                    }
                    Ok(Outcome::Done(text)) => this.status = text,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        this.fail("That name is in use. Choose a different name.")
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
                        this.fail("Move the contents out before deleting this folder.")
                    }
                    Err(e) => this.fail(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn folder(&self) -> PathBuf {
        if self.remote {
            self.remote_dir.clone()
        } else {
            self.local_dir.clone()
        }
    }

    fn browse(
        &mut self,
        remote: bool,
        folder: PathBuf,
        query: String,
        note: &str,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        if remote {
            if let Err(message) = &self.server {
                self.pending = None;
                self.fail(message.clone());
                cx.notify();
                return;
            }
        }
        let note = note.to_owned();
        if query.is_empty() {
            self.search.update(cx, |field, cx| field.set("", cx));
        }
        let local = self.local.clone();
        let dav = self.server.clone();
        self.job("Reading folder", cx, move |p| {
            let (listing, methods) = if remote {
                let dav = dav.map_err(Error::other)?;
                let listing = dav.list(&folder, &query, &p)?;
                (listing, dav.methods(&folder).unwrap_or_default())
            } else {
                (local.list(&folder, &query, &p)?, Methods::default())
            };
            p.check()?;
            let recent = (!remote && query.is_empty()).then(|| Recent::from_listing(&listing));
            Ok(Outcome::Browse {
                recent,
                remote,
                folder,
                listing,
                methods,
                note,
            })
        });
    }

    fn reload(&mut self, note: &str, cx: &mut Context<Self>) {
        self.browse(self.remote, self.folder(), String::new(), note, cx);
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        self.browse(
            self.remote,
            self.folder(),
            self.search.read(cx).value(),
            "",
            cx,
        );
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let Some(item) = self.listing.entries.get(index).cloned() else {
            return;
        };
        self.pending = None;
        self.preview.clear();
        self.filename
            .update(cx, |field, cx| field.set(item.name(), cx));
        self.error = false;
        self.status = item.path.display().to_string();
        self.selected = Some(item);
    }

    fn process(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let item = self.selected.clone();
        let filename = self.filename.read(cx).value();
        let local = self.local.clone();
        let target = self.local_dir.clone();
        let folder = self.folder();
        let remote = self.remote;
        let server = self.server.clone();
        self.pending = None;
        match action {
            Action::Mkdir => self.job("Creating folder", cx, move |_| {
                if remote {
                    server.map_err(Error::other)?.mkdir(&folder, &filename)?;
                } else {
                    local.mkdir(&target, &filename)?;
                }
                Ok(Outcome::Modified("Folder created"))
            }),
            Action::Save => {
                let Some(text) = cx.read_from_clipboard().and_then(|clip| clip.text()) else {
                    self.fail("Copy text to the clipboard first.");
                    return;
                };
                if text.len() > 8 * 1024 * 1024 {
                    self.fail("Clipboard text exceeds 8 MiB");
                    return;
                }
                self.job("Saving clipboard text", cx, move |p| {
                    local.save(
                        &target,
                        &filename,
                        text.as_bytes(),
                        Some(text.len() as u64),
                        &p,
                    )?;
                    Ok(Outcome::Modified("Text saved"))
                })
            }
            Action::Paste => {
                let Some((source, moving)) = self.staged.clone() else {
                    return;
                };
                if remote != matches!(source.revision, local::Revision::Dav(_)) {
                    self.fail("Use Upload or Download between locations.");
                    return;
                }
                let (target, filename) = match item {
                    Some(folder) if folder.folder => (folder.path, String::new()),
                    _ => (folder, filename),
                };
                self.job(if moving { "Moving" } else { "Copying" }, cx, move |p| {
                    let leaf = if filename.is_empty() {
                        source.name()
                    } else {
                        &filename
                    };
                    if remote {
                        server
                            .map_err(Error::other)?
                            .copy_or_move(&source, &target, leaf, moving)?;
                    } else if moving {
                        local.relocate(&source, &target, leaf)?;
                    } else {
                        local.copy(&source, &target, leaf, &p)?;
                    }
                    Ok(Outcome::Pasted(moving))
                });
            }
            _ => {
                let Some(item) = item else {
                    return;
                };
                match action {
                    Action::Open => self.browse(self.remote, item.path, String::new(), "", cx),
                    Action::Preview => {
                        self.preview.clear();
                        self.job("Reading preview", cx, move |_| {
                            Ok(Outcome::Preview(if remote {
                                server.map_err(Error::other)?.preview(&item)?
                            } else {
                                local::preview(local.read(&item)?)?
                            }))
                        });
                    }
                    Action::Share => self.job("Checking file", cx, move |_| {
                        Ok(Outcome::Shared(local.share(&item)?))
                    }),
                    Action::Subtitles => {
                        if let Ok(server) = server {
                            if remote && dav::can_send_subtitles(&item) && !self.sending_subtitles {
                                self.sending_subtitles = true;
                                self.status = "Sending subtitles…".into();
                                self.error = false;
                                cx.emit(SubtitleRequest::new(server, item));
                            }
                        }
                    }
                    Action::Stage(moving) => {
                        self.staged = Some((item, moving));
                        self.selected = None;
                        self.filename.update(cx, |field, cx| field.set("", cx));
                        self.status =
                            "Choose a destination folder, optionally enter a new name, then paste."
                                .into();
                        self.error = false;
                    }
                    Action::Rename => self.job("Renaming", cx, move |_| {
                        let parent = item
                            .path
                            .parent()
                            .ok_or_else(|| Error::other("Select a file"))?;
                        if remote {
                            server
                                .map_err(Error::other)?
                                .copy_or_move(&item, parent, &filename, true)?;
                        } else {
                            local.relocate(&item, parent, &filename)?;
                        }
                        Ok(Outcome::Modified("Renamed"))
                    }),
                    Action::Delete => self.pending = Some(Confirm::Delete(item)),
                    Action::Upload => self.pending = Some(Confirm::Upload(item)),
                    Action::Download => self.job("Downloading", cx, move |p| {
                        server
                            .map_err(Error::other)?
                            .download(&item, &local, &target, &p)?;
                        Ok(Outcome::Done(format!(
                            "Downloaded to Local /{}",
                            target.join(item.name()).display()
                        )))
                    }),
                    _ => unreachable!("all Action variants are handled above"),
                }
            }
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        match self.pending.take() {
            Some(Confirm::Delete(item)) => {
                let local = self.local.clone();
                let server = self.server.clone();
                self.job("Deleting", cx, move |_| {
                    if matches!(item.revision, local::Revision::Dav(_)) {
                        server.map_err(Error::other)?.delete(&item)?;
                    } else {
                        local.delete(&item)?;
                    }
                    Ok(Outcome::Modified("Deleted"))
                });
            }
            Some(Confirm::Upload(item)) => {
                let server = self.server.clone();
                let local = self.local.clone();
                let folder = self.remote_dir.clone();
                self.job("Uploading", cx, move |p| {
                    server
                        .map_err(Error::other)?
                        .upload(&local, &item, &folder, p)?;
                    Ok(Outcome::Done(format!(
                        "Uploaded to WebDAV /{}",
                        folder.join(item.name()).display()
                    )))
                });
            }
            None => {}
        }
    }
}

#[derive(Clone, Copy)]
enum Action {
    Open,
    Preview,
    Share,
    Subtitles,
    Stage(bool),
    Paste,
    Rename,
    Mkdir,
    Save,
    Delete,
    Upload,
    Download,
}

fn control(
    id: &'static str,
    label: &'static str,
    action: Action,
    cx: &Context<Files>,
) -> impl IntoElement {
    button(id, label, cx, move |this, cx| this.process(action, cx))
}

impl Files {
    fn details(&self, cx: &Context<Self>) -> impl IntoElement {
        let remote = self.remote;
        let location = if remote { "WebDAV" } else { "Local" };
        let mut details = div()
            .id("file-details")
            .flex()
            .flex_col()
            .gap_3()
            .h_full()
            .w(px(332.))
            .bg(rgb(PANEL))
            .rounded_lg()
            .p_4()
            .overflow_y_scroll();
        if let Some(item) = &self.selected {
            details = details
                .child(
                    div()
                        .text_color(rgb(MINT))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(item.name().to_owned()),
                )
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .text_sm()
                        .child(if item.folder {
                            "Folder".into()
                        } else {
                            item.size
                                .map(size_label)
                                .unwrap_or_else(|| "Size unknown".into())
                        }),
                );
        }
        if self.busy.is_none() {
            if let Some(confirmation) = &self.pending {
                let (title, action) = match confirmation {
                    Confirm::Delete(item) => (
                        format!(
                            "Permanently delete from {location} /{}? {}",
                            item.path.display(),
                            if item.folder {
                                "Only empty folders can be deleted."
                            } else {
                                "This cannot be undone."
                            }
                        ),
                        "Delete permanently",
                    ),
                    Confirm::Upload(item) => (
                        format!(
                            "Upload {} to {} /{}?",
                            item.name(),
                            self.server.as_ref().map(|d| d.label()).unwrap_or_default(),
                            self.remote_dir.display()
                        ),
                        "Confirm upload",
                    ),
                };
                details =
                    details
                        .child(div().text_color(rgb(0xffbf9d)).child(title))
                        .child(row().child(button("yes", action, cx, Self::confirm)).child(
                            button("no", "Cancel", cx, |this: &mut Self, _| this.pending = None),
                        ));
            } else {
                let staged = self.staged.as_ref().filter(|(source, _)| {
                    matches!(source.revision, local::Revision::Dav(_)) == remote
                });
                if !remote || self.methods.mkdir || self.methods.relocate || staged.is_some() {
                    details = details.child(row().child(self.filename.clone()));
                    if let Some((source, moving)) = staged {
                        details = details
                            .child(div().text_sm().child(format!(
                                "{} {}",
                                if *moving { "Move" } else { "Copy" },
                                source.name()
                            )))
                            .child(
                                row()
                                    .child(control(
                                        "paste",
                                        if self.selected.as_ref().is_some_and(|e| e.folder) {
                                            "Paste into folder"
                                        } else {
                                            "Paste here"
                                        },
                                        Action::Paste,
                                        cx,
                                    ))
                                    .child(button("clear", "Cancel", cx, |this: &mut Self, _| {
                                        this.staged = None
                                    })),
                            );
                    }
                    let mut new = row();
                    if !remote || self.methods.mkdir {
                        new = new.child(control("mkdir", "New folder", Action::Mkdir, cx));
                    }
                    if !remote {
                        new = new.child(control("save", "Save clipboard text", Action::Save, cx));
                    }
                    details = details.child(new);
                }
                if let Some(item) = &self.selected {
                    let mut actions = row();
                    if item.folder {
                        actions = actions.child(control("open", "Open folder", Action::Open, cx));
                    } else {
                        actions = actions.child(control("preview", "Preview", Action::Preview, cx));
                        if remote {
                            actions = actions.child(control(
                                "download",
                                "Download",
                                Action::Download,
                                cx,
                            ));
                            if !self.sending_subtitles && dav::can_send_subtitles(item) {
                                actions = actions.child(control(
                                    "send-subtitles",
                                    "Send subtitles to Video",
                                    Action::Subtitles,
                                    cx,
                                ));
                            }
                        } else {
                            actions =
                                actions.child(control("share", "Send to Board", Action::Share, cx));
                            if self.server.is_ok() {
                                actions =
                                    actions.child(control("upload", "Upload", Action::Upload, cx));
                            }
                        }
                    }
                    let tagged =
                        !item.folder && matches!(item.revision, local::Revision::Dav(Some(_)));
                    if !remote || (tagged && self.methods.copy) {
                        actions = actions.child(control("copy", "Copy", Action::Stage(false), cx));
                    }
                    if !remote || (tagged && self.methods.relocate) {
                        actions = actions
                            .child(control("move", "Move", Action::Stage(true), cx))
                            .child(control("rename", "Rename", Action::Rename, cx));
                    }
                    if !remote || (tagged && self.methods.delete) {
                        actions = actions.child(control("delete", "Delete", Action::Delete, cx));
                    }
                    details = details.child(actions);
                }
                if !self.preview.is_empty() {
                    details = details.child(div().text_sm().child(self.preview.clone()));
                }
                let description = if remote {
                    let report = self.methods.report();
                    format!("WebDAV\nSearch this folder, preview and download. Select a local file to upload. {report}\n\nDownload to Local /{}", self.local_dir.display())
                } else {
                    let server = match &self.server {
                        Ok(dav) => {
                            format!("Upload to {} /{}", dav.label(), self.remote_dir.display())
                        }
                        Err(_) => {
                            "WebDAV is not connected. Choose WebDAV for setup details.".into()
                        }
                    };
                    let hint = if self.selected.is_none() {
                        "Double-click a folder to open it or a file to preview it. Search includes subfolders."
                    } else {
                        "Edit the name above and choose Rename. Existing files are never replaced."
                    };
                    format!("Local library\n{hint}\n\n{server}")
                };
                details = details.child(div().text_sm().text_color(rgb(MUTED)).child(description));
            }
        }
        details
    }

    fn file_list(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut list = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(rgb(PANEL))
            .rounded_lg();
        if self.listing.entries.is_empty() {
            list = list.child(div().p_5().text_color(rgb(MUTED)).child("No files to show"));
        } else {
            list =
                list.child(
                    uniform_list(
                        "files-list",
                        self.listing.entries.len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range
                                .filter_map(|index| {
                                    let item = this.listing.entries.get(index)?;
                                    let selected = this.selected.as_ref() == Some(item);
                                    let kind = if item.folder {
                                        "DIR".into()
                                    } else {
                                        item.path
                                            .extension()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("file")
                                            .chars()
                                            .take(5)
                                            .collect::<String>()
                                            .to_uppercase()
                                    };
                                    let label = item
                                        .path
                                        .strip_prefix(this.folder())
                                        .unwrap_or(&item.path)
                                        .display()
                                        .to_string();
                                    Some(
                                        div()
                                            .id(("file", index))
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .px_3()
                                            .gap_2()
                                            .h(px(43.))
                                            .cursor_pointer()
                                            .bg(rgb(if selected { 0x354c40 } else { PANEL }))
                                            .hover(|s| s.bg(rgb(0x2d3d34)))
                                            .child(
                                                div()
                                                    .w(px(54.))
                                                    .text_xs()
                                                    .text_color(rgb(MINT))
                                                    .truncate()
                                                    .child(kind),
                                            )
                                            .child(div().flex_1().min_w_0().truncate().child(label))
                                            .child(div().text_sm().text_color(rgb(MUTED)).child(
                                                item.size.map(size_label).unwrap_or_default(),
                                            ))
                                            .on_click(cx.listener(
                                                move |this, event: &gpui::ClickEvent, _, cx| {
                                                    this.select(index, cx);
                                                    if event.click_count() == 2 {
                                                        if let Some(selected) = &this.selected {
                                                            this.process(
                                                                if selected.folder {
                                                                    Action::Open
                                                                } else {
                                                                    Action::Preview
                                                                },
                                                                cx,
                                                            );
                                                        }
                                                    }
                                                    cx.notify();
                                                },
                                            )),
                                    )
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .h_full()
                    .w_full(),
                );
        }
        list
    }
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.remote;
        let location = if remote { "WebDAV" } else { "Local" };
        let folder = self.folder();
        let mut tools = row()
            .child(button("local", "Local", cx, |this: &mut Self, cx| {
                this.browse(false, this.local_dir.clone(), String::new(), "", cx)
            }))
            .child(button("dav", "WebDAV", cx, |this: &mut Self, cx| {
                this.browse(true, this.remote_dir.clone(), String::new(), "", cx)
            }))
            .child(button("up", "Up", cx, |this: &mut Self, cx| {
                let mut path = this.folder();
                path.pop();
                this.browse(this.remote, path, String::new(), "", cx)
            }))
            .child(button("reload", "Refresh", cx, |this: &mut Self, cx| {
                this.reload("", cx)
            }))
            .child(self.search.clone())
            .child(button("find", "Search", cx, Self::find));

        let mut status = row()
            .text_sm()
            .text_color(rgb(if self.error { 0xffae95 } else { MUTED }));
        if let Some(job) = &self.busy {
            let bytes = job.bytes.load(Ordering::Relaxed);
            tools = row().child(
                div()
                    .text_color(rgb(MUTED))
                    .child(format!("{}…", self.status)),
            );
            status = status
                .child(if job.stop.load(Ordering::Relaxed) {
                    "Cancellation requested".to_string()
                } else {
                    size_label(bytes)
                })
                .child(button("cancel", "Cancel", cx, |this: &mut Self, _| {
                    if let Some(job) = &this.busy {
                        job.stop.store(true, Ordering::Relaxed);
                    }
                }));
        } else {
            status = status.child(div().flex_1().truncate().child(self.status.clone()));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(0x121513))
            .text_color(rgb(0xf4f7f5))
            .child(
                div()
                    .text_xl()
                    .truncate()
                    .child(format!("Files    /    {location}    /{}", folder.display())),
            )
            .child(tools)
            .child(status)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(self.file_list(cx))
                    .child(self.details(cx)),
            )
    }
}

#[cfg(test)]
mod recent_tests {
    use super::*;
    #[test]
    fn only_visible_local_files_are_ranked_by_change_time() {
        let mut list = Listing::default();
        for (name, stamp) in [
            ("older", 1),
            ("newer", 4),
            (".secret", 8),
            (".hidden/inside", 9),
            ("remote", 7),
            ("folder", 5),
        ] {
            list.entries.push(Entry {
                path: name.into(),
                size: None,
                folder: name == "folder",
                revision: if name == "remote" {
                    local::Revision::Dav(None)
                } else {
                    local::Revision::Local(0, 0, stamp, 0)
                },
            });
        }
        let recent = Recent::from_listing(&list);
        assert_eq!(recent.names, ["newer", "older"]);
        assert_eq!(recent.count, 2);
    }
}
