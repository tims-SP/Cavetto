//! Run from the repository root with optional arguments feed.xml, state directory,
//! and destination directory. No Hermes, HTTP controller or debugger is started.
use cavetto_core::{
    presentation::{MountId, Skin},
    tasks::{SaveError, Status, Watch},
};
use cavetto_foundation_app::{Workspace, BOARD, COLUMNS, FEED, FILES, ROWS};
use cavetto_gpui_host_renderer::{render_scene_tree, HostStateTable};
use cavetto_scene_mutation::{contract::HostEvent, Scene};
use gpui::{div, prelude::*, px, rgb, size, App, Context, Window, WindowBounds, WindowOptions};
use serde_json::json;
use std::{cell::RefCell, path::PathBuf, rc::Rc};

// IDs intentionally overlap across every provider. GPUI state and input are
// scoped by MountId, never by a label or a globally unique Scene node number.
const PRIMARY: u64 = 4;
const SECONDARY: u64 = 5;
const BODY: u64 = 6;
const NAME: u64 = 8;

struct Panel {
    id: MountId,
    host: Rc<RefCell<HostStateTable>>,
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
            json!(["attr", 2, "height", "100%"]),
            json!(["attr", 2, "padding", 18]),
            json!(["attr", 2, "gap", 14]),
            json!(["create", 3, "element", "label", ""]),
            json!(["attr", 3, "label", title]),
            json!(["attr", 3, "fontWeight", "semibold"]),
            json!(["attr", 3, "color", "#D7EBD9"]),
            json!(["attr", 3, "fontSize", 20]),
            json!(["insert", 2, 3, null]),
            json!(["create", 7, "element", "row", ""]),
            json!(["insert", 2, 7, null]),
        ];
        for (node, label) in [(PRIMARY, Some(primary)), (SECONDARY, secondary)] {
            if let Some(label) = label {
                batch.extend([
                    json!(["create", node, "element", "button", ""]),
                    json!(["attr", node, "label", label]),
                    json!([
                        "attr",
                        node,
                        "background",
                        if node == PRIMARY {
                            "#A4CBAF"
                        } else {
                            "#353733"
                        }
                    ]),
                    json!([
                        "attr",
                        node,
                        "color",
                        if node == PRIMARY {
                            "#152218"
                        } else {
                            "#F4F1EA"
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
                json!(["attr", NAME, "placeholder", "article.txt"]),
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
        Ok(Self {
            id,
            host: Rc::new(RefCell::new(HostStateTable::new())),
        })
    }

    fn set_body(&self, apps: &mut Workspace, app: &str, body: String) -> Result<(), String> {
        let owner = apps.subject(app)?;
        apps.presentation()
            .commit(&owner, self.id, &[json!(["attr", BODY, "label", body])])
    }
}

struct Desktop {
    apps: Workspace,
    feed: Panel,
    board: Panel,
    files: Panel,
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
        let rows = view.apps.subject(ROWS);
        let skin = rows
            .ok()
            .and_then(|rows| view.apps.presentation().desired_skin(&rows))
            .unwrap_or_default();
        if let Err(error) = view.switch(skin) {
            view.apps.presentation().recover()?;
            view.message = format!("Default layout restored · {error}");
        }
        Ok(view)
    }

    fn switch(&mut self, skin: Skin) -> Result<(), String> {
        let shell = self.apps.subject(match skin.as_str() {
            "columns" => COLUMNS,
            "rows" => ROWS,
            other => return Err(format!("unknown skin '{other}'")),
        })?;
        // This is a preflight of the bundled layout and input routes.
        // GPUI owns the subsequent frame and actual user input.
        let roots = [&self.feed, &self.board, &self.files].map(|p| p.id);
        let presentation = self.apps.presentation();
        let probe = roots.into_iter().try_for_each(|id| {
            let scene = presentation.scene(id)?;
            if id == self.feed.id {
                presentation.route(id, scene.revision(), PRIMARY, "click")?;
            }
            scene
                .root_id()
                .map(|_| ())
                .ok_or_else(|| "Missing surface".into())
        });
        presentation.switch_skin(&shell, skin, |_| probe)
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

    fn dispatch(&mut self, mount: MountId, event: HostEvent) -> Result<(), String> {
        let node = event.target_node_id;
        let p = self.apps.presentation();
        let owner = p
            .route(mount, event.scene_revision, node, &event.event_type)?
            .clone();
        p.focus(mount, node)?;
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
                self.filename = event.text.ok_or("Missing filename")?;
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

    fn poll_task(&mut self, window: &Window) {
        let Some(watch) = &self.task else { return };
        match watch.latest() {
            Ok(snapshot) if !snapshot.is_terminal() => {
                self.message = format!("Saving {} of {} bytes", snapshot.completed, snapshot.total);
                window.request_animation_frame();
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

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.poll_task(window);
        let skin = self.apps.presentation().skin();
        let mut panels = div().flex().flex_1().gap_3().min_h_0();
        if skin == Skin::rows() {
            panels = panels.flex_col();
        }
        for panel in [&self.feed, &self.board, &self.files] {
            let id = panel.id;
            let Ok(scene) = self.apps.presentation().scene(id) else {
                continue;
            };
            let view = cx.weak_entity();
            let app = cx.to_async();
            let tree = render_scene_tree(
                scene,
                panel.host.clone(),
                "desktop".into(),
                Rc::new(move |chain| {
                    let view = view.clone();
                    app.spawn(async move |cx| {
                        let _ = view.update(cx, |this, cx| {
                            for event in chain {
                                if let Err(error) = this.dispatch(id, event) {
                                    this.message = error;
                                    break;
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }),
                window,
                cx,
            );
            panels = panels.child(
                div()
                    .id(gpui::SharedString::from(format!("mount-{id:?}")))
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .rounded_lg()
                    .overflow_hidden()
                    .child(tree),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .p_5()
            .gap_4()
            .bg(rgb(0x121311))
            .text_color(rgb(0xf4f1ea))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_color(rgb(0xa4cbaf)).text_xl().child("Cavetto"))
                    .child(div().flex_1().text_xl().child("Reading desk"))
                    .child(
                        div()
                            .id("layout")
                            .cursor_pointer()
                            .rounded_md()
                            .bg(rgb(0x353733))
                            .px_3()
                            .py_2()
                            .child(if skin == Skin::columns() {
                                "Stack panels"
                            } else {
                                "Show columns"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let next = if skin == Skin::columns() {
                                    Skin::rows()
                                } else {
                                    Skin::columns()
                                };
                                if let Err(e) = this.switch(next) {
                                    this.message = e;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("recover")
                            .cursor_pointer()
                            .px_3()
                            .py_2()
                            .child("Reset layout")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Err(e) = this.apps.presentation().recover() {
                                    this.message = e;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(panels)
            .child(div().text_color(rgb(0xb9bbb3)).child(self.message.clone()))
    }
}

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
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
    let apps = Workspace::open(&state, &feed, &destination)?;
    let desktop = Desktop::start(apps, destination)?;
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = gpui::Bounds::centered(None, size(px(1100.), px(760.)), cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Cavetto · Reading desk");
                cx.new(|_| desktop)
            },
        )
        .expect("open window");
    });
    Ok(())
}
