//! Home owns placement and layout only. Each provider creates its own GPUI
//! subtree. A separate, revocable event exposes at most a count for the header.
use crate::{
    files::Files,
    input::Input,
    library::{button, err, row, Library, MINT, MUTED, PANEL},
    news::News,
    widgets::{Provider, Summary, Widget},
};
use gpui::{
    div, prelude::*, px, rgb, App, Context, Entity, EntityId, EventEmitter, Subscription,
    WeakEntity, Window,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::Read;
use tempfile::NamedTempFile;

const CURRENT: &str = "home.json";
const PREVIOUS: &str = "home.previous.json";
const LIMIT: usize = 20;
const MAX_LAYOUT: u64 = 32 * 1024;
const VERSION: u16 = 1;

pub struct Launch(pub &'static str);
impl EventEmitter<Launch> for Home {}

fn app(provider: Provider) -> &'static str {
    match provider {
        Provider::News => "feeds",
        Provider::Files => "files",
    }
}
fn title(provider: Provider) -> &'static str {
    match provider {
        Provider::News => "RSS headlines",
        Provider::Files => "Recent files",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
enum Size {
    Compact,
    Standard,
    Wide,
}

impl Size {
    fn next(self) -> Self {
        match self {
            Self::Compact => Self::Standard,
            Self::Standard => Self::Wide,
            Self::Wide => Self::Compact,
        }
    }

    fn bounds(self) -> (f32, f32) {
        match self {
            Self::Compact => (276., 152.),
            Self::Standard => (376., 195.),
            Self::Wide => (600., 256.),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Placement {
    id: u32,
    provider: Provider,
    contract: u16,
    size: Size,
    hidden: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Layout {
    version: u16,
    next_id: u32,
    placements: Vec<Placement>,
}

impl Default for Layout {
    fn default() -> Self {
        let mut layout = Self {
            version: VERSION,
            next_id: 1,
            placements: vec![],
        };
        for provider in [Provider::Files, Provider::News] {
            layout.add(provider, Size::Standard).unwrap();
        }
        layout
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Add(Provider),
    Duplicate(u32),
    Resize(u32),
    Hide(u32),
    Remove(u32),
    Earlier(u32),
    Later(u32),
}

impl Layout {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_LAYOUT {
            return Err("Layout exceeds 32 KiB".into());
        }
        let layout: Self =
            serde_json::from_slice(bytes).map_err(|_| "Invalid layout or unsupported fields")?;
        if layout.version != VERSION {
            return Err("Incompatible Home layout version".into());
        }
        if layout.placements.len() > LIMIT || layout.next_id == 0 || layout.next_id == u32::MAX {
            return Err("Invalid placement count or sequence".into());
        }
        let mut seen = BTreeSet::new();
        if layout
            .placements
            .iter()
            .any(|p| p.id == 0 || p.id >= layout.next_id || !seen.insert(p.id))
        {
            return Err("Invalid or duplicate placement identity".into());
        }
        Ok(layout)
    }

    fn compatible(&self) -> Result<(), String> {
        if self.placements.iter().any(|p| p.contract != VERSION) {
            return Err("Unsupported widget version. Remove or replace that widget.".into());
        }
        Ok(())
    }

    fn add(&mut self, provider: Provider, size: Size) -> Result<(), String> {
        if self.placements.len() >= LIMIT || self.next_id >= u32::MAX - 1 {
            return Err("Cannot add another widget. Home supports up to 20 placements.".into());
        }
        self.placements.push(Placement {
            id: self.next_id,
            provider,
            contract: VERSION,
            size,
            hidden: false,
        });
        self.next_id += 1;
        Ok(())
    }

    fn edit(&mut self, action: Edit) -> Result<(), String> {
        let id = match action {
            Edit::Add(provider) => return self.add(provider, Size::Standard),
            Edit::Duplicate(id)
            | Edit::Hide(id)
            | Edit::Resize(id)
            | Edit::Remove(id)
            | Edit::Earlier(id)
            | Edit::Later(id) => id,
        };
        let idx = self
            .placements
            .iter()
            .position(|p| p.id == id)
            .ok_or("Placement was removed")?;
        let p = &mut self.placements[idx];
        match action {
            Edit::Duplicate(_) => {
                let (provider, size) = (p.provider, p.size);
                self.add(provider, size)?;
            }
            Edit::Resize(_) => p.size = p.size.next(),
            Edit::Hide(_) => p.hidden = !p.hidden,
            Edit::Remove(_) => {
                self.placements.remove(idx);
            }
            Edit::Earlier(_) if idx > 0 => self.placements.swap(idx, idx - 1),
            Edit::Later(_) if idx + 1 < self.placements.len() => self.placements.swap(idx, idx + 1),
            _ => {}
        }
        Ok(())
    }
}

fn read_saved(settings: &Library, file: &str) -> Result<Option<Layout>, String> {
    let mut bytes = Vec::new();
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    match options.open(settings.state.join(file)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err(e)),
        Ok(input) => {
            if !input.metadata().map_err(err)?.is_file() {
                return Err("Expected a regular layout file".into());
            }
            input
                .take(MAX_LAYOUT + 1)
                .read_to_end(&mut bytes)
                .map_err(err)?;
            Layout::decode(&bytes).map(Some)
        }
    }
}

fn restore(settings: &Library) -> (Layout, String) {
    match read_saved(settings, CURRENT) {
        Ok(Some(saved)) => (saved, String::new()),
        Ok(None) => (Layout::default(), String::new()),
        Err(_) => match read_saved(settings, PREVIOUS) {
            Ok(Some(previous)) => (
                previous,
                "Could not load this layout. Showing the previous one.".into(),
            ),
            _ => (
                Layout::default(),
                "Could not load this layout. Showing the built-in layout.".into(),
            ),
        },
    }
}

fn save_layout(settings: &Library, saved: &Layout, draft: &Layout) -> Result<(), String> {
    draft.compatible()?;
    if saved.compatible().is_ok() {
        settings.store(PREVIOUS, saved)?;
    }
    settings.store(CURRENT, draft)
}

fn portable_name(name: &str) -> Result<&str, String> {
    if name.starts_with('.')
        || !name.ends_with(".home.json")
        || name.len() > 200
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
    {
        return Err("Choose a visible *.home.json file in the library root.".into());
    }
    Ok(name)
}

fn export(settings: &Library, layout: &Layout, name: &str) -> Result<(), String> {
    let file = portable_name(name)?;
    layout.compatible()?;
    let temp = NamedTempFile::new_in(&settings.root).map_err(err)?;
    serde_json::to_writer_pretty(temp.as_file(), layout).map_err(err)?;
    temp.as_file().sync_all().map_err(err)?;
    temp.persist_noclobber(settings.root.join(file))
        .map_err(|e| err(e.error))?;
    Ok(())
}

fn import(settings: &Library, name: &str) -> Result<Layout, String> {
    let layout = Layout::decode(&settings.read(portable_name(name)?, MAX_LAYOUT)?)?;
    layout.compatible()?;
    Ok(layout)
}

struct Mount {
    widget: Entity<Widget>,
    owner: EntityId,
    provider: Provider,
    count: Option<usize>,
    _subscriptions: [Subscription; 3],
}

impl Mount {
    fn unmount(self, cx: &mut App) {
        self.widget.update(cx, |v, cx| v.unmount(cx));
    }

    fn visible(&mut self, shown: bool, cx: &mut App) {
        if !shown {
            self.count = None;
        }
        self.widget.update(cx, |v, cx| v.visible(shown, cx));
    }
}

type Mounts = BTreeMap<u32, Mount>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Live,
    Edit,
    Preview,
}

pub struct Home {
    settings: Library,
    saved: Layout,
    draft: Layout,
    replace: bool,
    mode: Mode,
    visible: bool,
    feeds: Option<WeakEntity<News>>,
    files: Option<WeakEntity<Files>>,
    live: Mounts,
    trial: Mounts,
    filename: Entity<Input>,
    notice: String,
}

impl Home {
    pub fn open(settings: Library, cx: &mut App) -> Result<Entity<Self>, String> {
        let (saved, notice) = restore(&settings);
        Ok(cx.new(|cx: &mut Context<Self>| {
            cx.on_release(|home, cx| {
                Self::clear(&mut home.live, cx);
                Self::clear(&mut home.trial, cx);
            })
            .detach();
            let filename = cx.new(|cx| Input::new("Library layout filename", cx));
            filename.update(cx, |input, cx| input.set("dashboard.home.json", cx));
            Self {
                settings,
                draft: saved.clone(),
                saved,
                replace: false,
                mode: Mode::Live,
                visible: false,
                feeds: None,
                files: None,
                live: Mounts::new(),
                trial: Mounts::new(),
                filename,
                notice,
            }
        }))
    }

    pub fn providers(
        &mut self,
        feeds: Option<WeakEntity<News>>,
        files: Option<WeakEntity<Files>>,
        cx: &mut Context<Self>,
    ) {
        self.feeds = feeds;
        self.files = files;
        self.visible = true;
        self.reconcile(cx);
        cx.notify();
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.visible = false;
        self.pause(cx);
        cx.notify();
    }

    fn clear(mounts: &mut Mounts, cx: &mut App) {
        for mount in std::mem::take(mounts).into_values() {
            mount.unmount(cx);
        }
    }

    fn pause(&mut self, cx: &mut App) {
        for mount in self.live.values_mut().chain(self.trial.values_mut()) {
            mount.visible(false, cx);
        }
    }

    fn mounts(&self) -> &Mounts {
        if self.mode == Mode::Live {
            &self.live
        } else {
            &self.trial
        }
    }

    fn current(
        &mut self,
        id: u32,
        source: &Entity<Widget>,
        provider: Provider,
        cx: &App,
    ) -> Option<&mut Mount> {
        if !self.visible || self.mode == Mode::Edit || !source.read(cx).live() {
            return None;
        }
        let mounts = if self.mode == Mode::Live {
            &mut self.live
        } else {
            &mut self.trial
        };
        mounts
            .get_mut(&id)
            .filter(|m| m.provider == provider && m.widget.entity_id() == source.entity_id())
    }

    fn subscribe(
        id: u32,
        provider: Provider,
        owner: EntityId,
        widget: Entity<Widget>,
        cx: &mut Context<Self>,
    ) -> Mount {
        let launch = cx.subscribe(&widget, move |home, source, request: &Provider, cx| {
            if home.current(id, &source, *request, cx).is_some() {
                cx.emit(Launch(app(*request)));
            }
        });
        let summary = cx.subscribe(&widget, move |home, source, event: &Summary, cx| {
            if let Some(mount) = home.current(id, &source, event.provider, cx) {
                mount.count = event.count;
                cx.notify();
            }
        });
        let lifecycle = cx.observe(&widget, move |home, source, cx| {
            if !source.read(cx).live() {
                for mounts in [&mut home.live, &mut home.trial] {
                    if let Some(mount) = mounts
                        .get_mut(&id)
                        .filter(|m| m.widget.entity_id() == source.entity_id())
                    {
                        mount.count = None;
                    }
                }
                cx.notify();
            }
        });
        Mount {
            widget,
            owner,
            provider,
            count: None,
            _subscriptions: [launch, summary, lifecycle],
        }
    }

    fn reconcile(&mut self, cx: &mut Context<Self>) {
        if !self.visible || self.mode == Mode::Edit {
            return;
        }
        let preview = self.mode == Mode::Preview;
        let (layout, mounts) = if preview {
            (&self.draft, &mut self.trial)
        } else {
            (&self.saved, &mut self.live)
        };
        let mut old = std::mem::take(mounts);
        let feeds = self.feeds.as_ref().and_then(WeakEntity::upgrade);
        let files = self.files.as_ref().and_then(WeakEntity::upgrade);
        for p in layout
            .placements
            .iter()
            .filter(|p| !p.hidden && p.contract == VERSION)
        {
            let owner = match p.provider {
                Provider::News => feeds.as_ref().map(Entity::entity_id),
                Provider::Files => files.as_ref().map(Entity::entity_id),
            };
            let Some(owner) = owner else { continue };
            let retained = old.remove(&p.id).and_then(|mount| {
                if mount.owner == owner
                    && mount.provider == p.provider
                    && mount.widget.read(cx).live()
                {
                    Some(mount)
                } else {
                    mount.unmount(cx);
                    None
                }
            });
            let mut mounted = retained.unwrap_or_else(|| {
                let widget = match p.provider {
                    Provider::News => Widget::news(feeds.as_ref().unwrap(), cx),
                    Provider::Files => Widget::files(files.as_ref().unwrap(), cx),
                };
                Self::subscribe(p.id, p.provider, owner, widget, cx)
            });
            mounted.visible(true, cx);
            mounts.insert(p.id, mounted);
        }
        for mount in old.into_values() {
            mount.unmount(cx);
        }
    }

    fn begin(&mut self, layout: Layout, imported: bool, cx: &mut Context<Self>) {
        self.pause(cx);
        Self::clear(&mut self.trial, cx);
        self.draft = layout;
        self.replace = imported;
        self.mode = if imported { Mode::Preview } else { Mode::Edit };
        self.notice = String::new();
        self.reconcile(cx);
    }

    fn finish(&mut self, save: bool, cx: &mut Context<Self>) {
        if save {
            if let Err(e) = save_layout(&self.settings, &self.saved, &self.draft) {
                self.notice = e;
                return;
            }
            if self.replace {
                Self::clear(&mut self.live, cx);
            }
            self.saved = self.draft.clone();
        }
        Self::clear(&mut self.trial, cx);
        self.mode = Mode::Live;
        self.notice = if save {
            "Layout saved".into()
        } else {
            "Draft discarded".into()
        };
        self.reconcile(cx);
    }
}

fn edit_button(
    id: (&'static str, u32),
    label: &'static str,
    action: Edit,
    cx: &Context<Home>,
) -> impl IntoElement {
    button(id, label, cx, move |home: &mut Home, _| {
        home.notice = home.draft.edit(action).err().unwrap_or_default();
    })
}

impl Home {
    fn toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let bar = row()
            .flex_shrink_0()
            .child(div().text_xl().mr_2().child(match self.mode {
                Mode::Live => "Home",
                Mode::Edit => "Edit Home",
                Mode::Preview => "Preview",
            }));
        let cancel = button("discard", "Discard", cx, |this: &mut Self, cx| {
            this.finish(false, cx)
        });
        match self.mode {
            Mode::Live => bar
                .child(button("edit", "Edit layout", cx, |this: &mut Self, cx| {
                    this.begin(this.saved.clone(), false, cx)
                }))
                .child(button(
                    "previous",
                    "Restore previous",
                    cx,
                    |this: &mut Self, cx| match read_saved(&this.settings, PREVIOUS) {
                        Ok(Some(layout)) => this.begin(layout, true, cx),
                        Ok(None) => this.notice = "No previous layout yet.".into(),
                        Err(e) => this.notice = e,
                    },
                ))
                .child(div().flex().w(px(196.)).child(self.filename.clone()))
                .child(button(
                    "import",
                    "Import",
                    cx,
                    |this: &mut Self, cx| match import(
                        &this.settings,
                        &this.filename.read(cx).value(),
                    ) {
                        Ok(layout) => this.begin(layout, true, cx),
                        Err(e) => this.notice = format!("Import rejected. {e}"),
                    },
                ))
                .child(button("export", "Export", cx, |this: &mut Self, cx| {
                    this.notice =
                        match export(&this.settings, &this.saved, &this.filename.read(cx).value()) {
                            Ok(()) => "Layout exported to the library without permissions.".into(),
                            Err(e) => format!("Export failed. {e}"),
                        }
                })),
            Mode::Edit => bar
                .child(edit_button(
                    ("add", 0),
                    "+ Recent files",
                    Edit::Add(Provider::Files),
                    cx,
                ))
                .child(edit_button(
                    ("add", 1),
                    "+ RSS",
                    Edit::Add(Provider::News),
                    cx,
                ))
                .child(button("default", "Defaults", cx, |this: &mut Self, cx| {
                    this.begin(Layout::default(), false, cx);
                    this.replace = true;
                }))
                .child(button("preview", "Preview", cx, |this: &mut Self, cx| {
                    this.mode = Mode::Preview;
                    this.notice.clear();
                    this.reconcile(cx);
                }))
                .child(cancel),
            Mode::Preview => bar
                .child(button("save", "Save layout", cx, |this: &mut Self, cx| {
                    this.finish(true, cx)
                }))
                .child(button("back", "Back to edit", cx, |this: &mut Self, cx| {
                    Self::clear(&mut this.trial, cx);
                    this.mode = Mode::Edit;
                    this.notice.clear();
                }))
                .child(cancel),
        }
    }

    fn card(&self, p: &Placement, cx: &Context<Self>) -> impl IntoElement {
        let id = p.id;
        let (width, height) = p.size.bounds();
        let mounted = self.mounts().get(&id).filter(|m| m.widget.read(cx).live());
        let mut heading = row().child(
            div()
                .text_color(rgb(MINT))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title(p.provider)),
        );
        if self.mode == Mode::Edit {
            heading = heading.child(div().text_sm().text_color(rgb(MUTED)).child(format!(
                "{:?}{}",
                p.size,
                if p.hidden { " · Hidden" } else { "" }
            )));
        } else if let Some(count) = mounted.and_then(|m| m.count) {
            heading = heading.child(
                div()
                    .rounded_md()
                    .px_2()
                    .bg(rgb(0x314939))
                    .text_color(rgb(0xc9efd0))
                    .text_sm()
                    .child(format!("{count}")),
            );
        }
        let mut card = div()
            .id(("placement", id))
            .flex()
            .flex_col()
            .gap_3()
            .w(px(width))
            .max_w_full()
            .flex_grow(1.)
            .min_w_0()
            .p_4()
            .rounded_lg()
            .bg(rgb(PANEL))
            .child(heading);
        if self.mode == Mode::Edit {
            card = card.child(
                row()
                    .child(edit_button(
                        ("earlier", id),
                        "Earlier",
                        Edit::Earlier(id),
                        cx,
                    ))
                    .child(edit_button(("later", id), "Later", Edit::Later(id), cx))
                    .child(edit_button(("size", id), "Resize", Edit::Resize(id), cx))
                    .child(edit_button(
                        ("hide", id),
                        if p.hidden { "Show" } else { "Hide" },
                        Edit::Hide(id),
                        cx,
                    ))
                    .child(edit_button(
                        ("duplicate", id),
                        "Duplicate",
                        Edit::Duplicate(id),
                        cx,
                    ))
                    .child(edit_button(("remove", id), "Remove", Edit::Remove(id), cx)),
            );
        } else {
            let mut slot = div().h(px(height)).w_full().overflow_hidden();
            if p.contract != VERSION {
                slot = slot
                    .child("This entry needs another provider version. Remove it in Edit layout.");
            } else if let Some(mount) = mounted {
                slot = slot.child(mount.widget.clone());
            } else {
                let provider = p.provider;
                slot = slot
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child("Provider unavailable.")
                    .child(row().child(button(
                        ("launch", id),
                        "Open app",
                        cx,
                        move |this: &mut Self, cx| {
                            if this.visible && this.mode != Mode::Edit {
                                cx.emit(Launch(app(provider)));
                            }
                        },
                    )));
            }
            card = card.child(slot);
        }
        card
    }
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = if self.mode == Mode::Live {
            &self.saved
        } else {
            &self.draft
        };
        let shown = layout
            .placements
            .iter()
            .filter(|p| self.mode == Mode::Edit || !p.hidden);
        let hint = if !self.notice.is_empty() {
            self.notice.as_str()
        } else {
            match self.mode {
                Mode::Live => "Counts are off by default. Share a count on an individual widget to show it in the header.",
                Mode::Edit => "Resize cycles through compact, standard and wide. Hidden widgets stay in your layout.",
                Mode::Preview => "This preview has its own widgets. Count permissions do not transfer when you save.",
            }
        };
        let mut grid = div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap_3()
            .w_full()
            .min_w_0();
        if shown.clone().next().is_none() {
            grid = grid.child(
                div()
                    .p_4()
                    .text_color(rgb(MUTED))
                    .child("No widgets to show. Add a widget or show a hidden one in the editor."),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .min_w_0()
            .bg(rgb(0x121513))
            .text_color(rgb(0xf4f7f5))
            .child(self.toolbar(cx))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(hint.to_owned()),
            )
            .child(
                div()
                    .id("home-grid")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(grid.children(shown.map(|p| self.card(p, cx)))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn library() -> (tempfile::TempDir, Library) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("library");
        fs::create_dir(&root).unwrap();
        let settings = Library::new(temp.path().join("state"), root).unwrap();
        (temp, settings)
    }

    #[test]
    fn editor_preserves_identity_and_uses_independent_duplicates() {
        let mut layout = Layout::default();
        for change in [
            Edit::Hide(1),
            Edit::Resize(1),
            Edit::Duplicate(1),
            Edit::Earlier(3),
            Edit::Later(1),
        ] {
            layout.edit(change).unwrap();
        }
        let copy = &layout.placements[0];
        assert_eq!(
            (copy.id, copy.provider, copy.size, copy.hidden),
            (3, Provider::Files, Size::Wide, false)
        );
        assert!(layout.placements[1].hidden);
        layout.edit(Edit::Remove(3)).unwrap();
        assert!(layout.edit(Edit::Resize(3)).is_err());
        layout.edit(Edit::Add(Provider::News)).unwrap();
        assert_eq!(layout.placements.last().unwrap().id, 4);
        for _ in layout.placements.len()..LIMIT {
            layout.edit(Edit::Duplicate(1)).unwrap();
        }
        assert!(layout.edit(Edit::Duplicate(1)).is_err());
        assert_eq!(layout.placements.len(), LIMIT);
    }

    #[test]
    fn untrusted_layout_cannot_supply_grants_or_conflicting_identities() {
        let valid = serde_json::to_value(Layout::default()).unwrap();
        for (ptr, value) in [
            ("/version", 2),
            ("/next_id", 2),
            ("/placements/0/id", 0),
            ("/placements/0/id", 2),
        ] {
            let mut bad = valid.clone();
            *bad.pointer_mut(ptr).unwrap() = value.into();
            assert!(Layout::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
        }
        let mut bad = valid;
        bad["placements"][1]["count_grant"] = true.into();
        assert!(Layout::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
        let mut too_many = Layout {
            next_id: 100,
            ..Layout::default()
        };
        for id in 3..=LIMIT as u32 + 1 {
            too_many.placements.push(Placement {
                id,
                ..too_many.placements[0].clone()
            });
        }
        assert!(Layout::decode(&serde_json::to_vec(&too_many).unwrap()).is_err());
    }

    #[test]
    fn exchange_is_bounded_and_never_overwrites_or_follows_links() {
        let (_temp, settings) = library();
        let layout = Layout::default();
        let name = "first.home.json";
        export(&settings, &layout, name).unwrap();
        assert_eq!(import(&settings, name).unwrap(), layout);
        assert!(export(&settings, &layout, name).is_err());
        for bad in [
            "../bad.home.json",
            ".private.home.json",
            "/bad.home.json",
            "bad.json",
            "bad\\bad.home.json",
        ] {
            assert!(export(&settings, &layout, bad).is_err());
            assert!(import(&settings, bad).is_err());
        }
        #[cfg(unix)]
        {
            let link = "alias.home.json";
            std::os::unix::fs::symlink(settings.root.join(name), settings.root.join(link)).unwrap();
            assert!(import(&settings, link).is_err());
            assert!(export(&settings, &layout, link).is_err());
        }
        let mut large = serde_json::to_vec(&layout).unwrap();
        large.resize(MAX_LAYOUT as usize + 1, b' ');
        fs::write(settings.root.join(name), large).unwrap();
        assert!(import(&settings, name).is_err());
    }

    #[test]
    fn unknown_widget_version_is_repairable_locally_and_rejected_on_import() {
        let (_temp, settings) = library();
        let mut future = Layout::default();
        future.placements[0].contract = VERSION + 1;
        settings.store(CURRENT, &future).unwrap();
        let (mut editable, _) = restore(&settings);
        assert_eq!(editable, future);
        assert!(editable.compatible().is_err());
        fs::copy(
            settings.state.join(CURRENT),
            settings.root.join("future.home.json"),
        )
        .unwrap();
        assert!(import(&settings, "future.home.json").is_err());
        assert!(export(&settings, &future, "future2.home.json").is_err());
        editable.edit(Edit::Remove(1)).unwrap();
        save_layout(&settings, &future, &editable).unwrap();
        assert_eq!(restore(&settings).0, editable);
        assert!(!settings.state.join(PREVIOUS).exists());
    }

    #[test]
    fn fallback_preserves_previous_and_never_saves_invalid_drafts() {
        let (_temp, settings) = library();
        let mut first = Layout::default();
        first.edit(Edit::Hide(1)).unwrap();
        let mut next = first.clone();
        next.edit(Edit::Resize(2)).unwrap();
        save_layout(&settings, &first, &next).unwrap();
        let mut incompatible = next.clone();
        incompatible.placements[0].contract = 0;
        assert!(save_layout(&settings, &next, &incompatible).is_err());
        assert_eq!(restore(&settings).0, next);
        fs::write(settings.state.join(CURRENT), "{").unwrap();
        assert_eq!(restore(&settings).0, first);
        fs::write(settings.state.join(PREVIOUS), "{}").unwrap();
        let (fallback, notice) = restore(&settings);
        assert_eq!(fallback, Layout::default());
        assert!(!notice.is_empty());
    }
}
