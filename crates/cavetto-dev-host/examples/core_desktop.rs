//! Spec: docs/product/features/FTR-ECO-001-reading-desk.md (CON-PRESENTATION-MOUNT).
//! Use `--scene-smoke` to exercise committed Scene snapshots and input.
//! The original Reading Desk entry keeps its provider calls on a serial owner.
use cavetto_core::{
    presentation::{MountId, Skin},
    tasks::{SaveError, Status, Watch},
};
use cavetto_foundation_app::{Workspace, BOARD, COLUMNS, FEED, FILES, ROWS};
use cavetto_rune_host_renderer::RuneUiBackend;
use cavetto_scene_mutation::{
    contract::{EventPhase, HostEvent},
    ui_backend::{publish_ui_host_state, UiBackendHost, UiEventSink, UiHostState, UiWindowSpec},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Value};
use std::{
    io::Write,
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

// Three providers intentionally reuse local node IDs. Core namespaces them
// during composition and verifies ownership when routing a physical event.
const PRIMARY: u64 = 4;
const SECONDARY: u64 = 5;
const BODY: u64 = 6;
const NAME: u64 = 8;

struct Panel {
    id: MountId,
}

impl Panel {
    fn new(
        apps: &mut Workspace,
        app: &str,
        title: &str,
        primary: &str,
        secondary: Option<&str>,
    ) -> Result<Self, String> {
        let mut batch = vec![
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "scroll", ""]),
            json!(["insert", 1, 2, null]),
            json!(["attr", 2, "height", "full"]),
            json!(["attr", 2, "width", "full"]),
            json!(["attr", 2, "background", "#222222"]),
            json!(["attr", 2, "radius", 12]),
            json!(["attr", 2, "color", "#F4F4F4"]),
            json!(["attr", 2, "padding", 18]),
            json!(["attr", 2, "gap", 14]),
            json!(["create", 3, "element", "label", ""]),
            json!(["attr", 3, "label", title]),
            json!(["attr", 3, "fontWeight", "semibold"]),
            json!(["attr", 3, "color", "#FFFFFF"]),
            json!(["attr", 3, "fontSize", 20]),
            json!(["insert", 2, 3, null]),
            json!(["create", 7, "element", "row", ""]),
            json!(["attr", 7, "gap", 8]),
            json!(["attr", 7, "flexWrap", true]),
            json!(["insert", 2, 7, null]),
        ];
        for (node, label) in [(PRIMARY, Some(primary)), (SECONDARY, secondary)] {
            if let Some(label) = label {
                batch.extend([
                    json!(["create", node, "element", "button", ""]),
                    json!(["attr", node, "label", label]),
                    json!(["attr", node, "id", format!("{app}-{node}")]),
                    json!(["attr", node, "padding", 10]),
                    json!(["attr", node, "radius", 8]),
                    json!([
                        "attr",
                        node,
                        "background",
                        if node == PRIMARY {
                            "#EFEFEF"
                        } else {
                            "#3A3A3A"
                        }
                    ]),
                    json!([
                        "attr",
                        node,
                        "color",
                        if node == PRIMARY {
                            "#161616"
                        } else {
                            "#E7E7E7"
                        }
                    ]),
                    json!(["event", node, "click", true]),
                    json!(["insert", 7, node, null]),
                ]);
            }
        }
        if app == FILES {
            batch.extend([
                json!(["create", NAME, "element", "input", ""]),
                json!(["attr", NAME, "name", "Export filename"]),
                json!(["attr", NAME, "placeholder", "article.txt"]),
                json!(["attr", NAME, "id", "filename"]),
                json!(["attr", NAME, "inputEpoch", 0]),
                json!(["attr", NAME, "height", 40]),
                json!(["attr", NAME, "background", "#FFFFFF"]),
                json!(["attr", NAME, "color", "#161616"]),
                json!(["attr", NAME, "width", "full"]),
                json!(["event", NAME, "input", true]),
                json!(["insert", 2, NAME, null]),
            ]);
        }
        batch.extend([
            json!(["create", BODY, "element", "label", ""]),
            json!(["attr", BODY, "flexShrink", 0]),
            json!(["insert", 2, BODY, null]),
        ]);
        let mut scene = Scene::default();
        scene.apply_batch(&batch)?;
        let subject = apps.subject(app)?;
        let id = apps.presentation().mount(&subject, scene, true)?;
        Ok(Self { id })
    }

    fn set_body(&self, apps: &mut Workspace, app: &str, body: String) -> Result<(), String> {
        let owner = apps.subject(app)?;
        apps.presentation()
            .commit(&owner, self.id, &[json!(["attr", BODY, "label", body])])
    }
}

const LAYOUT: u64 = 11;
const RESET: u64 = 12;
const MESSAGE: u64 = 13;

fn chrome(skin: &Skin, can_switch: bool, can_reset: bool) -> Result<Scene, String> {
    let stacked = skin == &Skin::rows();
    let mut batch = vec![json!(["create", 1, "fragment", "", ""])];
    let mut element = |id: u64, parent: u64, tag: &str, attrs: Value| {
        batch.push(json!(["create", id, "element", tag, ""]));
        for (key, value) in attrs.as_object().unwrap() {
            batch.push(json!(["attr", id, key, value]));
        }
        batch.push(json!(["insert", parent, id, null]));
    };
    element(
        2,
        1,
        "column",
        json!({"width":"full","height":"full","padding":20,"gap":16,
        "background":"#131313","color":"#F5F5F5"}),
    );
    element(
        3,
        2,
        "row",
        json!({"align":"center","gap":12,"flexShrink":0}),
    );
    element(
        4,
        3,
        "label",
        json!({"label":"Cavetto  /  Reading desk","fontSize":22,
        "fontWeight":"semibold","flex":1}),
    );
    element(
        LAYOUT,
        3,
        "button",
        json!({"id":"layout","label":if stacked {"Show columns"}else{"Stack panels"},
        "background":"#363636","padding":10,"radius":8,"disabled":!can_switch}),
    );
    element(
        RESET,
        3,
        "button",
        json!({"id":"reset","label":"Reset layout","background":"#363636",
        "padding":10,"radius":8,"disabled":!can_reset}),
    );
    element(
        5,
        2,
        if stacked { "column" } else { "row" },
        json!({"flex":1, "minHeight":0,"gap":12}),
    );
    for (node, slot) in [(6, "reader-slot"), (7, "board-slot"), (8, "files-slot")] {
        element(
            node,
            5,
            "column",
            json!({"id":slot,"minWidth":0,"minHeight":0,"flex":1,"overflow":"hidden"}),
        );
    }
    element(
        MESSAGE,
        2,
        "label",
        json!({"role":"status","color":"#D4D4D4","flexShrink":0}),
    );
    batch.push(json!(["event", LAYOUT, "click", true]));
    batch.push(json!(["event", RESET, "click", true]));
    let mut scene = Scene::default();
    scene.apply_batch(&batch)?;
    Ok(scene)
}

struct Desktop {
    apps: Workspace,
    feed: Panel,
    board: Panel,
    files: Panel,
    home: Option<MountId>,
    generation: u64,
    scene: Scene,
    index: usize,
    destination: PathBuf,
    filename: String,
    choosing: bool,
    task: Option<Watch>,
    message: String,
}

impl Desktop {
    fn start(mut apps: Workspace, destination: PathBuf) -> Result<Self, String> {
        let feed = Panel::new(
            &mut apps,
            FEED,
            "Feed reader",
            "Collect",
            Some("Next article"),
        )?;
        let board = Panel::new(
            &mut apps,
            BOARD,
            "Staging board",
            "Choose destination",
            None,
        )?;
        let files = Panel::new(&mut apps, FILES, "File manager", "Save", Some("Cancel"))?;
        let mut view = Self {
            apps,
            feed,
            board,
            files,
            home: None,
            generation: 0,
            scene: Scene::default(),
            index: 0,
            destination,
            filename: String::new(),
            choosing: false,
            task: None,
            message: "Collect an article to start.".into(),
        };
        view.show_article()?;
        view.show_board()?;
        view.show_picker()?;
        if view.apps.collected().is_some() {
            view.message = "Restored your staged article.".into();
        }
        if view
            .apps
            .history()?
            .first()
            .is_some_and(|save| save.status == Status::Failed(SaveError::UnknownOutcome))
        {
            view.message =
                "Previous save outcome unknown. Check the destination before retrying.".into();
        }
        let saved = view
            .apps
            .presentation()
            .preferred()
            .map(|(id, _)| id.to_owned());
        let preferred = saved
            .as_deref()
            .and_then(|id| view.apps.subject(id).ok())
            .and_then(|subject| {
                view.apps
                    .presentation()
                    .desired_skin(&subject)
                    .map(|skin| (subject, skin))
            });
        match preferred {
            Some((subject, skin))
                if matches!(
                    (subject.app(), skin.as_str()),
                    (COLUMNS, "columns") | (ROWS, "rows")
                ) =>
            {
                if let Err(error) = view.activate(Some(skin)) {
                    view.message = format!("Default layout restored · {error}");
                    view.activate(None)?;
                }
            }
            _ if view.apps.subject(COLUMNS).is_ok() => view.activate(None)?,
            // The inactive layout may have failed independent package verification.
            _ => view.activate(Some(Skin::rows()))?,
        }
        view.compose()?;
        Ok(view)
    }

    fn bindings(&self) -> [(&'static str, MountId, u16); 3] {
        [
            ("reader-slot", self.feed.id, 1),
            ("board-slot", self.board.id, 2),
            ("files-slot", self.files.id, 3),
        ]
    }

    fn activate(&mut self, preference: Option<Skin>) -> Result<(), String> {
        let skin = preference.clone().unwrap_or_default();
        let stacked = skin == Skin::rows();
        let shell = self.apps.subject(if stacked { ROWS } else { COLUMNS })?;
        let next = self
            .apps
            .subject(if stacked { COLUMNS } else { ROWS })
            .is_ok();
        let reset = self.apps.subject(COLUMNS).is_ok();
        let chrome = chrome(&skin, next, reset)?;
        let bindings = self.bindings();
        let presentation = self.apps.presentation();
        // Check all slots before replacing a working shell or changing the
        // preference. Provider mounts survive retirement of the previous home.
        let revision = presentation.scene(self.feed.id)?.revision();
        presentation.route(self.feed.id, revision, PRIMARY, "click")?;
        let providers = bindings
            .iter()
            .map(|&(slot, id, ns)| Ok((slot, presentation.scene(id)?, ns)))
            .collect::<Result<Vec<_>, String>>()?;
        chrome.mount_surfaces(&providers, 1)?;
        let generation = self
            .generation
            .checked_add(1)
            .ok_or("shell generation exhausted")?;
        let home = if preference.is_some() {
            presentation.switch_skin(&shell, skin, |_| Ok(()))?;
            presentation.mount_home(&shell, chrome)?
        } else {
            let cleanup = presentation.recover();
            let id = presentation.mount_recovery_home(&shell, chrome)?;
            if let Err(error) = cleanup {
                self.message = format!("Default layout restored for this session only · {error}");
            }
            id
        };
        self.generation = generation;
        self.home = Some(home);
        Ok(())
    }

    fn compose(&mut self) -> Result<(), String> {
        let home = self.home.ok_or("no active shell")?;
        let bindings = self.bindings();
        let p = self.apps.presentation();
        let shell = p.shell().ok_or("retired shell")?.clone();
        p.commit(
            &shell,
            home,
            &[json!(["attr", MESSAGE, "label", self.message])],
        )?;
        let next = self
            .scene
            .revision()
            .checked_add(1)
            .ok_or("scene revision exhausted")?;
        self.scene = p.compose_active(home, &bindings, next)?;
        Ok(())
    }

    fn show_article(&mut self) -> Result<(), String> {
        let articles = self.apps.articles();
        let item = articles.get(self.index).ok_or("Feed has no articles")?;
        let text = format!(
            "{} / {}    ·    {}\n{}",
            self.index + 1,
            articles.len(),
            item.title,
            item.text
        );
        self.feed.set_body(&mut self.apps, FEED, text)
    }

    fn show_board(&mut self) -> Result<(), String> {
        let body = self
            .apps
            .collected()
            .map(|item| item.title.clone())
            .unwrap_or_else(|| "No article collected yet.".into());
        let owner = self.apps.subject(BOARD)?;
        let disabled = self.apps.collected().is_none();
        self.apps.presentation().commit(
            &owner,
            self.board.id,
            &[
                json!(["attr", BODY, "label", body]),
                json!(["attr", PRIMARY, "disabled", disabled]),
            ],
        )
    }

    fn show_picker(&mut self) -> Result<(), String> {
        let body = if self.choosing {
            format!("Folder · {}", self.destination.display())
        } else {
            "Choose a destination from the staging board.".to_owned()
        };
        let owner = self.apps.subject(FILES)?;
        self.apps.presentation().commit(
            &owner,
            self.files.id,
            &[
                json!(["attr", NAME, "hidden", !self.choosing]),
                json!(["attr", NAME, "value", self.filename]),
                json!(["event", NAME, "input", self.choosing]),
                json!(["attr", PRIMARY, "disabled", !self.choosing]),
                json!([
                    "attr",
                    SECONDARY,
                    "disabled",
                    !self.choosing && self.task.is_none()
                ]),
                json!(["attr", BODY, "label", body]),
            ],
        )
    }

    fn dispatch(&mut self, batch: &mut Batch) -> Result<(), String> {
        if self.generation != batch.generation || batch.events.len() != 1 {
            return Err("stale or unexpected input".into());
        }
        if let Some(origin) = &batch.origin {
            if !self.scene.accept_native_input(origin, &mut batch.events) {
                return Err("target changed before dispatch".into());
            }
        }
        let event = &batch.events[0];
        if event.phase != EventPhase::Target {
            return Err("unhandled input phase".into());
        }
        let home = self.home.ok_or("no active shell")?;
        let bindings = self.bindings();
        let p = self.apps.presentation();
        let (owner, mount, node) = p.route_slot(
            home,
            &bindings,
            event.target_node_id,
            event.scene_revision,
            self.scene.revision(),
            &event.event_type,
        )?;
        let owner = owner.clone();
        p.focus(mount, node)?;
        if mount == home {
            return match node {
                LAYOUT => {
                    let next = if p.skin() == Skin::rows() {
                        Skin::columns()
                    } else {
                        Skin::rows()
                    };
                    self.activate(Some(next))
                }
                RESET => self.activate(None),
                _ => Err("unknown shell action".into()),
            };
        }
        match (owner.app(), node) {
            (FEED, SECONDARY) => {
                self.index = (self.index + 1) % self.apps.articles().len();
                self.show_article()
            }
            _ if self.task.is_some() => {
                if owner.app() == FILES && node == SECONDARY {
                    self.apps.cancel()?;
                }
                Ok(())
            }
            (FEED, PRIMARY) => {
                self.apps.collect(self.index)?;
                self.choosing = false;
                self.show_board()?;
                self.show_picker()?;
                self.message = "Added to staging board.".into();
                Ok(())
            }
            (BOARD, PRIMARY) => {
                if !self.choosing {
                    self.apps.begin_save()?;
                    self.choosing = true;
                    self.show_picker()?;
                }
                self.message = "Confirm a filename in File manager.".into();
                Ok(())
            }
            (FILES, NAME) if self.choosing => {
                let name = event.text.as_ref().ok_or("missing filename")?;
                let epoch = event.input_epoch.ok_or("missing input revision")?;
                let last = self
                    .scene
                    .node(event.target_node_id)
                    .and_then(|n| n.attrs.get("inputEpoch"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if epoch <= last {
                    return Err("stale filename edit".into());
                }
                p.commit(
                    &owner,
                    mount,
                    &[
                        json!(["attr", NAME, "value", name]),
                        json!(["attr", NAME, "inputEpoch", epoch]),
                    ],
                )?;
                self.filename.clone_from(name);
                Ok(())
            }

            (FILES, PRIMARY) if self.choosing => {
                self.choosing = false;
                let name = if self.filename.is_empty() {
                    "article.txt"
                } else {
                    &self.filename
                };
                let result = self.apps.save(name);
                self.task = match result {
                    Ok(watch) => Some(watch),
                    Err(error) => {
                        self.show_picker()?;
                        return Err(error);
                    }
                };
                self.show_picker()?;
                self.message = "Saving…".into();
                Ok(())
            }
            (FILES, PRIMARY) => Err("Choose a destination first.".into()),
            (FILES, SECONDARY) => {
                if self.choosing {
                    self.apps.cancel()?;
                }
                self.choosing = false;
                self.show_picker()?;
                self.message = "Save dismissed.".into();
                Ok(())
            }
            _ => Err("Unknown provider action".into()),
        }
    }

    fn poll_task(&mut self) {
        let Some(watch) = &self.task else { return };
        match watch.latest() {
            Ok(snapshot) if !snapshot.is_terminal() => {
                self.message = format!("Saving {} of {} bytes", snapshot.completed, snapshot.total);
                return;
            }
            Ok(snapshot) => {
                self.message = match snapshot.status {
                    Status::Succeeded(receipt) => {
                        format!("Saved {} · {} bytes", receipt.name, receipt.bytes)
                    }
                    Status::Failed(SaveError::Conflict) => {
                        "File already exists. Choose a different destination.".into()
                    }
                    Status::Failed(SaveError::UnknownOutcome) => {
                        "Save outcome unknown. Check the destination before retrying.".into()
                    }
                    Status::Cancelled => "Save cancelled.".into(),
                    _ => "Could not save this article.".into(),
                };
            }
            Err(error) => self.message = error,
        }
        self.task = None;
        if let Err(error) = self.show_picker().and_then(|_| {
            self.files
                .set_body(&mut self.apps, FILES, self.message.clone())
        }) {
            self.message = error;
        }
    }
}

enum WindowUpdate {
    Idle,
    Reject(String),
    Publish(Result<(), String>),
}

trait WindowContent {
    fn snapshot(&self) -> (&Scene, u64);
    fn needs_poll(&self) -> bool;
    fn advance(&mut self, batch: Option<&mut Batch>) -> Result<WindowUpdate, String>;
}

impl WindowContent for Desktop {
    fn snapshot(&self) -> (&Scene, u64) {
        (&self.scene, self.generation)
    }

    fn needs_poll(&self) -> bool {
        self.task.is_some()
    }

    fn advance(&mut self, batch: Option<&mut Batch>) -> Result<WindowUpdate, String> {
        let status = if let Some(batch) = batch {
            let status = self.dispatch(batch);
            // Rapid input must not starve save completion or cancellation.
            self.poll_task();
            if let Err(error) = &status {
                self.message = error.clone();
            }
            status
        } else {
            let before = self.message.clone();
            let was_saving = self.task.is_some();
            self.poll_task();
            if was_saving == self.task.is_some() && self.message == before {
                return Ok(WindowUpdate::Idle);
            }
            Ok(())
        };
        self.compose()?;
        Ok(WindowUpdate::Publish(status))
    }
}

mod scene_smoke {
    use super::{Batch, WindowContent, WindowUpdate};
    use cavetto_scene_mutation::{contract::EventPhase, Scene};
    use serde_json::json;

    const GENERATION: u64 = 1;
    const BUTTON: u64 = 3;
    const STATUS: u64 = 4;

    pub(super) struct SceneExample {
        scene: Scene,
        presses: u64,
    }

    impl SceneExample {
        pub(super) fn new() -> Result<Self, String> {
            let mut scene = Scene::default();
            scene.apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["attr", 2, "background", "#222222"]),
                json!(["attr", 2, "padding", 18]),
                json!(["attr", 2, "gap", 12]),
                json!(["insert", 1, 2, null]),
                json!(["create", BUTTON, "element", "button", ""]),
                json!(["attr", BUTTON, "id", "sample-button"]),
                json!(["attr", BUTTON, "label", "Send input"]),
                json!(["attr", BUTTON, "height", 40]),
                json!(["event", BUTTON, "click", true]),
                json!(["insert", 2, BUTTON, null]),
                json!(["create", STATUS, "element", "label", ""]),
                json!(["attr", STATUS, "id", "sample-status"]),
                json!(["attr", STATUS, "label", "Inputs received: 0"]),
                json!(["attr", STATUS, "color", "#FFFFFF"]),
                json!(["insert", 2, STATUS, null]),
            ])?;
            Ok(Self { scene, presses: 0 })
        }

        fn dispatch(&mut self, batch: &Batch) -> Result<(), String> {
            let [event] = batch.events.as_slice() else {
                return Err("expected one input event".into());
            };
            if batch.generation != GENERATION
                || batch
                    .origin
                    .as_ref()
                    .is_some_and(|origin| !self.scene.same_snapshot(origin))
                || event.event_type != "click"
                || event.phase != EventPhase::Target
                || event.target_node_id != BUTTON
                || !self.scene.accepts_host_event(event)
            {
                return Err("stale or unexpected input".into());
            }
            let presses = self.presses.checked_add(1).ok_or("input count exhausted")?;
            self.scene.apply_batch(&[json!([
                "attr",
                STATUS,
                "label",
                format!("Inputs received: {presses}")
            ])])?;
            self.presses = presses;
            Ok(())
        }
    }

    impl WindowContent for SceneExample {
        fn snapshot(&self) -> (&Scene, u64) {
            (&self.scene, GENERATION)
        }

        fn needs_poll(&self) -> bool {
            false
        }

        fn advance(&mut self, batch: Option<&mut Batch>) -> Result<WindowUpdate, String> {
            let Some(batch) = batch else {
                return Ok(WindowUpdate::Idle);
            };
            Ok(match self.dispatch(batch) {
                Ok(()) => WindowUpdate::Publish(Ok(())),
                Err(error) => WindowUpdate::Reject(error),
            })
        }
    }
}

use scene_smoke::SceneExample;

type Shared = Arc<(Mutex<UiHostState>, Condvar)>;
type Reply = mpsc::Sender<Result<(), String>>;

struct Batch {
    origin: Option<Scene>,
    generation: u64,
    events: Vec<HostEvent>,
    reply: Option<Reply>,
}

struct Sink(mpsc::SyncSender<Batch>);

impl Sink {
    fn queue(&self, batch: Batch) -> Result<(), String> {
        self.0
            .try_send(batch)
            .map_err(|_| "reading desk busy or closed".into())
    }
}

impl UiEventSink for Sink {
    fn dispatch_native_events(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        self.queue(Batch {
            origin: Some(origin.clone()),
            generation,
            events,
            reply: None,
        })
    }
    fn dispatch_events(
        &self,
        generation: u64,
        events: Vec<HostEvent>,
        reply: Option<Reply>,
    ) -> Result<(), String> {
        self.queue(Batch {
            origin: None,
            generation,
            events,
            reply,
        })
    }
}

const READING_DESK_CONTROLS: &[&str] = &[
    "layout",
    "reset",
    "filename",
    "cavetto.feed-4",
    "cavetto.feed-5",
    "cavetto.board-4",
    "cavetto.files-4",
    "cavetto.files-5",
];
const SAMPLE_CONTROLS: &[&str] = &["sample-button", "sample-status"];

// A read-only sample of the frame that was actually drawn. The caller
// chooses the control IDs; the sample excludes control values and labels.
fn drawn_sample(shared: &Shared, observed: &[&str]) -> Option<Value> {
    let host = shared.0.lock();
    if host.painted_generation != host.generation
        || !host
            .painted_scene
            .as_ref()
            .is_some_and(|s| s.same_snapshot(&host.scene))
    {
        return None;
    }
    let controls = host
        .painted_bounds
        .iter()
        .filter_map(|(id, b)| {
            let node = host.scene.node(*id)?;
            let name = node.attrs.get("id")?.as_str()?;
            if !observed.contains(&name) {
                return None;
            }
            Some((
                name.to_owned(),
                json!({
                    "bounds":[b.x,b.y,b.width,b.height],
                    "disabled":node.attrs.get("disabled")==Some(&Value::Bool(true)),
                    "focused":host.painted_focused==Some(*id),
                    "inputEpoch":node.attrs.get("inputEpoch").and_then(Value::as_u64),
                }),
            ))
        })
        .collect::<serde_json::Map<_, _>>();
    Some(json!({"frame":host.frame_seq,"revision":host.painted_scene_rev,
        "generation":host.painted_generation,"controls":controls}))
}

fn serve(
    mut content: impl WindowContent,
    shared: Shared,
    rx: mpsc::Receiver<Batch>,
    wake: async_channel::Sender<()>,
    trace: Option<&[&str]>,
) -> Result<(), String> {
    let mut awaiting_draw = trace;
    loop {
        if let Some(observed) = awaiting_draw {
            if let Some(sample) = drawn_sample(&shared, observed) {
                let _ = writeln!(std::io::stdout().lock(), "{sample}");
                awaiting_draw = None;
            }
        }
        let mut event = if content.needs_poll() || awaiting_draw.is_some() {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(batch) => Some(batch),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            let Ok(batch) = rx.recv() else { break };
            Some(batch)
        };
        let status = match content.advance(event.as_mut())? {
            WindowUpdate::Idle => continue,
            WindowUpdate::Reject(error) => {
                if let Some(reply) = event.and_then(|batch| batch.reply) {
                    let _ = reply.send(Err(error));
                }
                continue;
            }
            WindowUpdate::Publish(status) => status,
        };
        let (scene, generation) = content.snapshot();
        publish_ui_host_state(&shared, scene, generation, |_| {});
        if wake.is_closed() {
            break;
        }
        let _ = wake.try_send(());
        awaiting_draw = trace;
        if let Some(reply) = event.and_then(|batch| batch.reply) {
            let _ = reply.send(status);
        }
    }
    Ok(())
}

fn run_window(
    content: impl WindowContent + Send + 'static,
    spec: UiWindowSpec,
    owner_name: &str,
    trace: Option<&'static [&'static str]>,
) -> Result<(), String> {
    let shared = Arc::new((Mutex::new(UiHostState::default()), Condvar::new()));
    let (scene, generation) = content.snapshot();
    publish_ui_host_state(&shared, scene, generation, |state| {
        state.started_at = Some(Instant::now());
    });
    let (wake, rx) = async_channel::bounded(1);
    let (tx, input) = mpsc::sync_channel(64);
    let owner = std::thread::Builder::new()
        .name(owner_name.to_owned())
        .spawn({
            let shared = shared.clone();
            move || serve(content, shared, input, wake, trace)
        })
        .map_err(|e| e.to_string())?;
    let result = RuneUiBackend::new().run_window(spec, shared, Arc::new(Sink(tx)), rx);
    owner
        .join()
        .map_err(|_| format!("{owner_name} execution owner stopped"))??;
    result
}

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1).peekable();
    let trace_layout = args.next_if(|arg| arg == "--trace-layout").is_some();
    if args.next_if(|arg| arg == "--scene-smoke").is_some() {
        if args.next().is_some() {
            return Err("usage: core_desktop [--trace-layout] --scene-smoke".into());
        }
        return run_window(
            SceneExample::new()?,
            UiWindowSpec {
                title: "Cavetto · Scene input".into(),
                width_px: 480.0,
                height_px: 320.0,
                ..Default::default()
            },
            "scene-input",
            trace_layout.then_some(SAMPLE_CONTROLS),
        );
    }
    let mut args = args.map(PathBuf::from);
    let feed = args
        .next()
        .unwrap_or_else(|| "apps/foundation/feed.xml".into());
    let state = args
        .next()
        .unwrap_or_else(|| ".cavetto/reading-desk".into());
    let destination = match args.next() {
        Some(path) => path,
        None => {
            let path = PathBuf::from(".cavetto/clippings");
            std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
            path
        }
    };
    if args.next().is_some() {
        return Err(
            "usage: core_desktop [--trace-layout] [feed.xml [state-dir [export-dir]]]".into(),
        );
    }
    let apps = Workspace::open(&state, &feed, &destination)?;
    let desktop = Desktop::start(apps, destination)?;
    run_window(
        desktop,
        UiWindowSpec {
            title: "Cavetto · Reading desk".into(),
            width_px: 1100.0,
            height_px: 760.0,
            ..Default::default()
        },
        "reading-desk",
        trace_layout.then_some(READING_DESK_CONTROLS),
    )
}

#[cfg(test)]
#[path = "core_desktop/tests.rs"]
mod tests;
