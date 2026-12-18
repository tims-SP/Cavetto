//! Spec: docs/product/features/FTR-ECO-003-article-save.md, docs/ARCHITECTURE_MAP.zh-CN.md (CON-FOUNDATION-SLICE, CTR-APP-ECOSYSTEM-ARCH)
mod board;
mod books;
mod files;
mod home;
mod images;
mod input;
mod inspect;
mod library;
mod news;
mod remote;
mod video;
mod widgets;

use board::{Action, Board, Item};
use cavetto_core::{
    exchange::Operation,
    package::{Dependency, Feature, Manifest, Phase, Requirement},
    presentation::Skin,
    tasks::{valid_name, TaskId},
    Core, Subject,
};
use gpui::{
    div, prelude::*, px, rgb, size, AnyView, App, Context, Entity, EventEmitter, Window,
    WindowBounds, WindowOptions,
};
use library::{button, digest, err, Library, MINT, MUTED, PANEL};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone)]
pub enum Share {
    Text(String),
    Article { id: String, text: String },
    File(PathBuf),
    Excerpt(books::Excerpt),
}

const HOME: &str = "home";
const BOARD: &str = "board";
const FILES: &str = "files";
const APPS: [(&str, &str); 6] = [
    ("feeds", "Feed reader"),
    (BOARD, "Staging board"),
    (FILES, "File manager"),
    ("images", "Image library"),
    ("video", "Video player"),
    ("books", "Books"),
];

fn start(core: &mut Core, id: &str) -> Result<Subject, String> {
    if let Ok(subject) = core.subject(id) {
        return Ok(subject);
    }
    let mut manifest = Manifest::new(id, "cavetto", 1, 1);
    let collect = Feature::new(Operation::Collect, 1);
    let save = Feature::new(Operation::Save, 1);
    if id == BOARD {
        manifest.provides.push(collect);
        manifest.capabilities.push("clipboard".into());
        manifest.dependencies.push(Dependency::new(
            FILES,
            save,
            Requirement::Optional,
            Phase::OnDemand,
        ));
    } else if APPS.iter().any(|(app, _)| *app == id) {
        manifest.dependencies.push(Dependency::new(
            BOARD,
            collect,
            Requirement::Optional,
            Phase::OnDemand,
        ));
    }
    if id == FILES {
        manifest.provides.push(save);
        manifest.capabilities.push("file.picker".into());
    }
    let payload = format!("cavetto.desktop/{id}/1");
    let data = manifest.pack(payload.as_bytes())?;
    core.import_package(&data, &digest(&data)).map_err(|error|{
        if core.recovery_issues().contains(&error.as_str()) {
            format!("{id} needs recovery from a trusted backup. Other applications remain available.")
        }else{error}
    })?;
    core.activate(id, |release| {
        if release.artifact == payload.as_bytes() && release.publisher == "cavetto" {
            Ok(())
        } else {
            Err("Unrecognized application release".into())
        }
    })
}

struct Shell {
    inspection: inspect::Cache,
    core: Core,
    root: PathBuf,
    views: BTreeMap<&'static str, AnyView>,
    active: &'static str,
    focus: gpui::FocusHandle,
    history: Vec<&'static str>,
    split: bool,
    home_skin: Option<Skin>,
    notice: String,
    job: Option<TaskId>,
    pending_skin: Option<(Subject, Skin)>,
    settings: Library,
}

impl Shell {
    fn open(
        core: Core,
        root: PathBuf,
        settings: Library,
        initial: &str,
        cx: &mut Context<Self>,
    ) -> Self {
        let previous: String = settings.load("last.json").unwrap_or_default();
        let initial = if initial.is_empty() {
            previous.as_str()
        } else {
            initial
        };
        let issues = core.recovery_issues().len();
        let mut shell = Self {
            inspection: inspect::Cache::default(),
            core,
            root,
            views: BTreeMap::new(),
            active: "feeds",
            focus: cx.focus_handle(),
            history: Vec::new(),
            split: false,
            home_skin: None,
            notice: if issues > 0 {
                format!("{issues} damaged records isolated · check private state")
            } else {
                String::new()
            },
            job: None,
            pending_skin: None,
            settings,
        };
        let skin = shell
            .core
            .presentation()
            .preferred()
            .map(|(_, skin)| skin.clone())
            .unwrap_or_default();
        if let Err(e) = shell.switch(skin, true) {
            let _ = shell.core.presentation().recover();
            shell.notice = format!("Using the recovery layout · {e}");
        }
        let active = if initial == HOME {
            HOME
        } else {
            APPS.iter()
                .find(|(app, _)| *app == initial)
                .map_or("feeds", |v| v.0)
        };
        if let Err(e) = shell.show(active, cx) {
            // A failed provider must not prevent access to the recovery UI.
            for (other, _) in APPS {
                if other != active && shell.show(other, cx).is_ok() {
                    break;
                }
            }
            shell.notice = format!("Unable to restore {active} · {e}");
        }
        shell
    }
    fn switch(&mut self, skin: Skin, restore: bool) -> Result<(), String> {
        let app = match skin.as_str() {
            "columns" => "sidebar",
            "rows" => "tabs",
            other => return Err(format!("Unsupported desktop skin '{other}'")),
        };
        let subject = start(&mut self.core, app)?;
        if restore
            && self.core.presentation().preferred().is_some()
            && self.core.presentation().desired_skin(&subject).as_ref() != Some(&skin)
        {
            return Err("Previous home no longer installed".into());
        }
        // Only publish a restart preference after a window frame containing
        // this shell and an application view actually reached the Host.
        self.pending_skin = Some((subject, skin));
        Ok(())
    }
    fn bind<T: Render + EventEmitter<Share> + 'static>(
        entity: Entity<T>,
        subject: Subject,
        cx: &mut Context<Self>,
    ) -> AnyView {
        cx.subscribe(&entity, move |this, _, event: &Share, cx| {
            this.notice = match this.stage(&subject, event, cx) {
                Ok(()) => "Staging selection…".to_owned(),
                Err(e) => e,
            };
            cx.notify()
        })
        .detach();
        entity.into()
    }
    fn load(&mut self, id: &'static str, cx: &mut Context<Self>) -> Result<AnyView, String> {
        if let Some(view) = self.views.get(id) {
            return Ok(view.clone());
        }
        let new = self.core.subject(id).is_err();
        let result = self.mount(id, cx);
        if result.is_err() && new {
            self.core.close(id);
        }
        result
    }
    fn mount(&mut self, id: &'static str, cx: &mut Context<Self>) -> Result<AnyView, String> {
        let subject = start(&mut self.core, id)?;
        let private = self.core.data_dir(&subject)?;
        let root = self.root.clone();
        let view = match id {
            HOME => {
                let skin = self
                    .pending_skin
                    .as_ref()
                    .map(|(_, s)| s.clone())
                    .unwrap_or_else(|| self.core.presentation().skin());
                let name = if skin == Skin::columns() {
                    "home-sidebar"
                } else {
                    "home-tabs"
                };
                let storage = Library::new(
                    self.settings
                        .state
                        .parent()
                        .ok_or("No settings directory")?
                        .join(name),
                    root,
                )?;
                let entity = home::Home::open(storage, cx)?;
                self.home_skin = Some(skin);
                cx.subscribe(&entity, move |s, _, event: &home::Launch, cx| {
                    if subject.is_live() && s.active == HOME && matches!(event.0, "feeds" | FILES) {
                        s.notice = s.show(event.0, cx).err().unwrap_or_default();
                        cx.notify();
                    }
                })
                .detach();
                entity.into()
            }
            BOARD => {
                let entity = Board::open(Library::new(private, root)?, cx)?;
                cx.subscribe(&entity, move |this, board, action: &Action, cx| {
                    if !subject.is_live() {
                        return;
                    }
                    if let Err(e) = this.command(&subject, action, board.clone(), cx) {
                        board.update(cx, |b, cx| b.set_notice(e, cx));
                    }
                    cx.notify();
                })
                .detach();
                entity.into()
            }
            "feeds" => Self::bind(
                news::News::open(Library::new(private, root)?, cx)?,
                subject,
                cx,
            ),
            FILES => {
                let entity = files::Files::open(private, root, cx)?;
                let owner = subject.clone();
                cx.subscribe(
                    &entity,
                    move |s, files, request: &files::SubtitleRequest, cx| {
                        if let Err(e) = s.send_subtitles(&owner, &files, request, cx) {
                            files.update(cx, |f, cx| f.subtitle_result(Err(e), cx));
                        }
                    },
                )
                .detach();
                Self::bind(entity, subject, cx)
            }
            "images" => Self::bind(images::Images::open(private, root, cx)?, subject, cx),
            "books" => Self::bind(books::Books::open(private, root, cx)?, subject, cx),
            "video" => Self::bind(video::Video::open(private, root, cx)?, subject, cx),
            _ => return Err("Unknown application".into()),
        };
        self.views.insert(id, view.clone());
        Ok(view)
    }
    fn home(&self) -> Option<Entity<home::Home>> {
        self.views.get(HOME)?.clone().downcast::<home::Home>().ok()
    }
    fn hide_home(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.home() {
            view.update(cx, |v, cx| v.hide(cx));
        }
    }
    fn refresh_home(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.home_skin.is_none()
            || (!force && self.home_skin == Some(self.core.presentation().skin()))
        {
            return;
        }
        self.hide_home(cx);
        self.views.remove(HOME);
        self.core.close(HOME);
        self.home_skin = None;
        if self.active == HOME {
            if let Err(e) = self.show(HOME, cx) {
                let _ = self.show("feeds", cx);
                self.notice = e;
            }
        }
    }
    fn launch_home(&mut self, cx: &mut Context<Self>) {
        self.notice = self.show(HOME, cx).err().unwrap_or_default();
    }
    fn show(&mut self, id: &'static str, cx: &mut Context<Self>) -> Result<(), String> {
        self.load(id, cx)?;
        if id == HOME {
            // The providers can fail independently. A missing panel never
            // withholds the layout editor or the trusted recovery controls.
            let feeds = self
                .load("feeds", cx)
                .ok()
                .and_then(|v| v.downcast::<news::News>().ok())
                .map(|v| v.downgrade());
            let files = self
                .load(FILES, cx)
                .ok()
                .and_then(|v| v.downcast::<files::Files>().ok())
                .map(|v| v.downgrade());
            if let Some(home) = self.home() {
                home.update(cx, |v, cx| v.providers(feeds, files, cx));
            }
        } else if self.active == HOME {
            self.hide_home(cx);
        }
        if self.active != id && self.views.contains_key(self.active) {
            self.history.retain(|old| *old != self.active && *old != id);
            self.history.push(self.active);
        }
        self.active = id;
        self.board_visibility(cx);
        self.settings.store("last.json", &id)?;
        Ok(())
    }
    fn board_visibility(&mut self, cx: &mut Context<Self>) {
        if let Some(board) = self
            .views
            .get(BOARD)
            .and_then(|v| v.clone().downcast::<Board>().ok())
        {
            board.update(cx, |b, cx| {
                b.visible(self.active == BOARD || self.split, cx)
            });
        }
    }
    // The user selected a particular Files resource and already opened a
    // player. Transfer only bounded bytes to that exact playback session.
    fn send_subtitles(
        &mut self,
        source: &Subject,
        files: &Entity<files::Files>,
        request: &files::SubtitleRequest,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.active != FILES || !source.is_live() {
            return Err("Select the subtitles in Files".into());
        }
        let app = self
            .views
            .get("video")
            .and_then(|v| v.clone().downcast::<video::Video>().ok())
            .ok_or("Start playback in Video first")?;
        let owner = self.core.subject("video")?;
        let session = app
            .read(cx)
            .session()
            .ok_or("Start playback in Video first")?;
        let request = request.clone();
        let work = self.core.dispatch(source, move |_| request.read())?;
        let target = app.downgrade();
        let provider = files.downgrade();
        Self::then(work, cx, move |_, result, cx| {
            let result = result.and_then(|bytes| {
                if !owner.is_live() {
                    return Err("Playback has ended".into());
                }
                target
                    .update(cx, |v, cx| v.receive_subtitles(session, bytes, cx))
                    .map_err(err)?
            });
            let _ = provider.update(cx, |f, cx| f.subtitle_result(result, cx));
        });
        Ok(())
    }
    fn stage(
        &mut self,
        source: &Subject,
        share: &Share,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let pane = self
            .load(BOARD, cx)?
            .downcast::<Board>()
            .map_err(|_| "Board unavailable")?;
        let board = self
            .core
            .resolve_dependency(source, Operation::Collect, 1)?;
        let lib = Library::new(self.core.data_dir(source)?, self.root.clone())?;
        let selection = share.clone();
        let work = self.core.dispatch(source, move |ctx| {
            Item::capture(&lib, ctx.subject().app(), &selection)
        })?;
        let source = source.clone();
        let pane = pane.downgrade();
        Self::then(work, cx, move |s, item, cx| {
            let result = (|| {
                let bytes = serde_json::to_vec(&item?).map_err(err)?;
                let pane = pane.upgrade().ok_or("Board closed")?;
                let x = s.core.exchange();
                x.grant(&source, &board, Operation::Collect, 1)?;
                let received = (|| {
                    let resource = x.publish(&source, "selection", bytes)?;
                    let result = x
                        .collect(&source, &board, &resource, Duration::from_secs(30))
                        .and_then(|lease| {
                            let decoded = x
                                .read(&board, &lease)
                                .and_then(|data| serde_json::from_slice(data).map_err(err));
                            x.release(&lease);
                            decoded
                        });
                    x.unpublish(&source, &resource)?;
                    result
                })();
                x.revoke(&source, &board, Operation::Collect, 1);
                pane.update(cx, |b, cx| b.accept(received?, cx))
            })();
            s.notice = result
                .err()
                .unwrap_or_else(|| "Added to Staging board".into());
        });
        Ok(())
    }

    fn then<T: Send + 'static>(
        work: cavetto_core::execution::Pending<T>,
        cx: &mut Context<Self>,
        finish: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            let result = loop {
                match work.try_take() {
                    Ok(Some(v)) => break Ok(v),
                    Err(e) => break Err(e),
                    Ok(None) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(12))
                            .await
                    }
                }
            };
            let _ = this.update(cx, |s, cx| {
                finish(s, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn export(
        &mut self,
        subject: &Subject,
        provider: &Subject,
        name: &str,
        content: Vec<u8>,
    ) -> Result<cavetto_core::tasks::Watch, String> {
        self.core
            .exchange()
            .grant(subject, provider, Operation::Save, 1)?;
        let id = self
            .core
            .save_owned(subject, provider, &self.root, name, content);
        self.core
            .exchange()
            .revoke(subject, provider, Operation::Save, 1);
        let id = id?;
        let watch = self.core.tasks().watch(subject, &id)?;
        self.job = Some(id);
        Ok(watch)
    }
    fn command(
        &mut self,
        subject: &Subject,
        action: &Action,
        pane: Entity<Board>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match action {
            Action::Export(content, name) => {
                if !valid_name(name) {
                    return Err("Choose one visible filename".into());
                }
                start(&mut self.core, FILES)?;
                let provider = self.core.resolve_dependency(subject, Operation::Save, 1)?;
                let lib = Library::new(self.core.data_dir(subject)?, self.root.clone())?;
                let content = content.clone();
                let work = self
                    .core
                    .dispatch(subject, move |_| content.resolve(&lib))?;
                let name = name.clone();
                let owner = subject.clone();
                pane.update(cx, |b, cx| b.set_pending(true, cx));
                let pane = pane.downgrade();
                Self::then(work, cx, move |s, bytes, cx| {
                    let Some(pane) = pane.upgrade() else {
                        return;
                    };
                    let result = bytes.and_then(|bytes| s.export(&owner, &provider, &name, bytes));
                    pane.update(cx, |b, cx| {
                        b.set_pending(false, cx);
                        match result {
                            Ok(w) => b.watch(w, cx),
                            Err(e) => b.set_notice(e, cx),
                        }
                    });
                });
            }
            Action::Receipts => {
                let history = self.core.tasks().history(subject)?;
                pane.update(cx, |b, cx| b.show_receipts(history, cx));
            }
            Action::Cancel => {
                if let Some(job) = &self.job {
                    self.core.tasks().cancel(subject, job)?;
                }
            }
            Action::Capture(enable) => {
                let gateway = self.core.gateway(subject)?;
                let generation = subject.generation();
                if *enable {
                    if self.active != BOARD && !self.split {
                        return Err("Open the board before recording".into());
                    }
                    gateway.grant(
                        generation,
                        "clipboard",
                        cavetto_capability_gateway::GrantScope::Session,
                    )?;
                    let owner = std::sync::Arc::new(());
                    let permit = std::sync::Arc::downgrade(&owner);
                    if let Err(e) =
                        gateway.own_handle(generation, "clipboard", "desktop-poll", owner)
                    {
                        gateway.revoke(generation, "clipboard")?;
                        return Err(e);
                    }
                    pane.update(cx, |b, cx| b.set_capture(Some(permit), cx));
                } else {
                    pane.update(cx, |b, cx| b.set_capture(None, cx));
                    gateway.revoke(generation, "clipboard")?;
                }
            }
            Action::Copy(_) | Action::Paste => {
                let gateway = self.core.gateway(subject)?;
                let generation = subject.generation();
                let recording = pane.read(cx).recording();
                if !recording {
                    gateway.grant(
                        generation,
                        "clipboard",
                        cavetto_capability_gateway::GrantScope::Session,
                    )?;
                }
                let permit = gateway.own_handle(generation, "clipboard", "desktop-selection", ());
                if let Ok(id) = &permit {
                    if let Action::Copy(value) = action {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(value.clone()));
                        pane.update(cx, |b, cx| b.set_notice("Copied text".into(), cx));
                    } else {
                        pane.update(cx, |b, cx| b.paste(cx));
                    }
                    gateway.release_handle(generation, id)?;
                }
                if !recording {
                    gateway.revoke(generation, "clipboard")?;
                }
                permit?;
            }
            Action::Open(content) => {
                let lib = Library::new(self.core.data_dir(subject)?, self.root.clone())?;
                let file = content.clone();
                let work = self
                    .core
                    .dispatch(subject, move |_| file.checked_path(&lib))?;
                let pane = pane.downgrade();
                Self::then(work, cx, move |s, path, cx| {
                    if let Err(e) = path.and_then(|p| s.open_file(p, cx)) {
                        let _ = pane.update(cx, |b, cx| b.set_notice(e, cx));
                    }
                });
            }
        }
        Ok(())
    }
    fn open_file(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<(), String> {
        let ext = path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        macro_rules! select {
            ($app:expr,$ty:ty) => {{
                let target = self
                    .load($app, cx)?
                    .downcast::<$ty>()
                    .map_err(|_| "Wrong file provider")?;
                target.update(cx, |app, cx| app.select(path.clone(), cx))?;
                self.show($app, cx)?;
            }};
        }
        match ext.as_str() {
            "epub" | "html" | "htm" | "txt" | "md" | "markdown" => {
                select!("books", books::Books)
            }
            "jpg" | "jpeg" | "png" | "bmp" | "gif" | "webp" => {
                select!("images", images::Images)
            }
            "mp4" | "webm" | "mov" | "mkv" | "avi" | "ogv" | "m4v" | "mpeg" | "mpg" | "srt"
            | "vtt" => {
                select!("video", video::Video)
            }
            _ => return Err("No viewer for this file type".into()),
        }
        Ok(())
    }
    fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(previous) = self.history.pop() {
            let depth = self.history.len();
            self.notice = self.show(previous, cx).err().unwrap_or_default();
            self.history.truncate(depth);
        }
    }
    fn pin_board(&mut self, cx: &mut Context<Self>) {
        if !self.split {
            if let Err(e) = self.load(BOARD, cx) {
                self.notice = e;
                return;
            }
        }
        self.split = !self.split;
        self.board_visibility(cx);
    }
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.pending_skin = None;
        self.split = false;
        self.board_visibility(cx);
        self.notice = self.core.presentation().recover().err().unwrap_or_default();
        self.core.close("sidebar");
        self.core.close("tabs");
        self.refresh_home(true, cx);
    }
    fn keyboard(&mut self, event: &gpui::KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        match key.key.as_str() {
            "tab" if !key.modifiers.control && !key.modifiers.alt => {
                if key.modifiers.shift {
                    w.focus_prev(cx)
                } else {
                    w.focus_next(cx)
                }
            }
            "left" if key.modifiers.alt => self.back(cx),
            "escape" => w.focus(&self.focus, cx),
            _ if !key.modifiers.control => return,
            "0" => self.launch_home(cx),
            "1" | "2" | "3" | "4" | "5" | "6" => {
                let id = APPS[(key.key.as_bytes()[0] - b'1') as usize].0;
                self.notice = self.show(id, cx).err().unwrap_or_default();
                w.focus(&self.focus, cx);
            }
            "w" => self.close_app(cx),
            "b" => self.pin_board(cx),
            "l" => {
                let next = if self.core.presentation().skin() == Skin::columns() {
                    Skin::rows()
                } else {
                    Skin::columns()
                };
                self.notice = self.switch(next, false).err().unwrap_or_default();
            }
            "r" if key.modifiers.shift => self.reset(cx),
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
    fn close_app(&mut self, cx: &mut Context<Self>) {
        let current = self.active;
        if current == HOME {
            self.hide_home(cx);
            self.home_skin = None;
        }
        self.history.retain(|id| *id != current);
        self.views.remove(current);
        self.core.close(current);
        if current == BOARD {
            self.split = false;
            self.job = None;
        }
        let next = self
            .views
            .keys()
            .copied()
            .next()
            .unwrap_or(if current == "feeds" { FILES } else { "feeds" });
        self.notice = self
            .show(next, cx)
            .err()
            .unwrap_or_else(|| format!("Closed {current}"));
    }
    fn panel(&self, id: &'static str) -> impl IntoElement {
        div()
            .id(id)
            .min_w_0()
            .min_h_0()
            .flex_1()
            .w(px(0.))
            .h_full()
            .overflow_hidden()
            .children(self.views.get(id).cloned())
    }
}
impl Render for Shell {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if w.focused(cx).is_none() {
            w.focus(&self.focus, cx);
        }
        inspect::snapshot(self);
        let horizontal = if let Some((shell, skin)) = self.pending_skin.clone() {
            let view = cx.weak_entity();
            let probe_skin = skin.clone();
            w.on_next_frame(move |window, cx| {
                let _ = view.update(cx, |s, cx| {
                    if s.pending_skin.as_ref() != Some(&(shell.clone(), probe_skin.clone())) {
                        return;
                    }
                    s.pending_skin = None;
                    let size = window.viewport_size();
                    let loaded = s.views.contains_key(s.active);
                    if let Err(error) = s.core.presentation().switch_skin(&shell, probe_skin.clone(), |_| {
                        if loaded && size.width > px(0.) && size.height > px(0.) {
                            Ok(())
                        } else {
                            Err("Layout did not render a usable application".into())
                        }
                    }) {
                        s.notice = error;
                    } else {
                        s.core.close(if probe_skin == Skin::columns() {
                            "tabs"
                        } else {
                            "sidebar"
                        });
                    }
                    s.refresh_home(false, cx);
                    cx.notify();
                });
            });
            skin == Skin::rows()
        } else {
            self.core.presentation().skin() == Skin::rows()
        };
        let mut nav = div()
            .flex()
            .gap_1()
            .p_2()
            .bg(rgb(PANEL))
            .rounded_lg()
            .flex_shrink_0();
        if horizontal {
            nav = nav.w_full()
        } else {
            nav = nav.flex_col().w(px(164.)).h_full()
        }
        for (id, title) in APPS {
            let selected = self.active == id;
            nav = nav.child(
                div()
                    .id(gpui::SharedString::from(format!("nav-{id}")))
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(|s| s.bg(rgb(0x516c5b)))
                    .cursor_pointer()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .text_color(rgb(if selected { 0x102015 } else { 0xd7e2dc }))
                    .bg(rgb(if selected { MINT } else { PANEL }))
                    .hover(move |s| s.bg(rgb(if selected { 0xc2ead0 } else { 0x35453a })))
                    .child(title)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.notice = this.show(id, cx).err().unwrap_or_default();
                        cx.notify();
                    })),
            );
        }
        let mut area = div()
            .min_w_0()
            .flex()
            .gap_3()
            .min_h_0()
            .flex_1()
            .child(self.panel(self.active));
        if self.split && self.active != BOARD {
            area = area.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .min_w_0()
                    .w(px(385.))
                    .h_full()
                    .border_l_1()
                    .border_color(rgb(0x36433b))
                    .pl_3()
                    .child(self.panel(BOARD)),
            );
        }
        let mut body = div().flex().min_h_0().flex_1().gap_4();
        if horizontal {
            body = body.flex_col()
        }
        div()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::keyboard))
            .size_full()
            .flex()
            .flex_col()
            .p_4()
            .gap_4()
            .text_size(px(14.))
            .bg(rgb(0x121513))
            .text_color(rgb(0xf1f5ef))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_color(rgb(MINT)).text_xl().child("Cavetto"))
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(MUTED))
                            .text_sm()
                            .truncate()
                            .child(self.notice.clone()),
                    )
                    .child(button("home", "Home", cx, Self::launch_home))
                    .child(button("close-app", "Close app", cx, Self::close_app))
                    .child(button(
                        "pin-board",
                        if self.split {
                            "Unpin board"
                        } else {
                            "Pin board"
                        },
                        cx,
                        Self::pin_board,
                    ))
                    .child(button(
                        "layout",
                        if horizontal { "Sidebar" } else { "Tabs" },
                        cx,
                        move |this: &mut Self, _| {
                            this.notice = this
                                .switch(
                                    if horizontal {
                                        Skin::columns()
                                    } else {
                                        Skin::rows()
                                    },
                                    false,
                                )
                                .err()
                                .unwrap_or_default();
                        },
                    ))
                    .child(button("reset", "Reset", cx, Self::reset)),
            )
            .child(body.child(nav).child(area))
    }
}

/// External viewers and speech helpers need the desktop environment, but
/// never the file provider's credentials or development session settings.
fn child_command(program: &str) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"CAVETTO_") {
            command.env_remove(name);
        }
    }
    command
}

fn prepare(path: &Path) -> Result<PathBuf, String> {
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.recursive(true).create(path).map_err(err)?;
    path.canonicalize().map_err(err)
}

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let state = PathBuf::from(args.next().unwrap_or_else(|| ".cavetto/desktop".into()));
    let library = PathBuf::from(args.next().unwrap_or_else(|| ".cavetto/library".into()));
    let app = args.next().unwrap_or_default();
    let root = prepare(&library)?;
    let state = prepare(&state)?;
    if root.starts_with(&state) || state.starts_with(&root) {
        return Err("Use separate state and library directories".into());
    }
    let mut core = Core::open(&state)?;
    let settings = Library::new(state.join("desktop"), root.clone())?;
    let app = if app == "--recover" {
        core.presentation().recover()?;
        "feeds".into()
    } else {
        app
    };
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = gpui::Bounds::centered(None, size(px(1200.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(920.), px(640.))),
                ..Default::default()
            },
            move |w, cx| {
                w.set_window_title("Cavetto");
                cx.new(|cx| Shell::open(core, root, settings, &app.to_string_lossy(), cx))
            },
        )
        .expect("open Cavetto");
    });
    Ok(())
}
