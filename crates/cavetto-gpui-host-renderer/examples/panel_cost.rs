//! Linux native fixture for tools/bench/run_panel_cost.py.
//! Host paint markers are not GPU completion or physical presentation times.
use cavetto_core::{execution::Pending, presentation::MountId, Core, Subject};
use cavetto_gpui_host_renderer::{render_scene_tree, HostStateTable};
use cavetto_scene_mutation::Scene;
use gpui::{
    canvas, div, prelude::*, px, rgb, size, App, Context, DispatchPhase, MouseUpEvent, Window,
    WindowBounds, WindowOptions,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

const BUTTON: u64 = 4;
const WARM: usize = 24;
const SETTLE: usize = 16;
const FRAMES: usize = 108;
const END: usize = WARM + SETTLE + FRAMES;
const DRAIN: usize = 14;

type Host = RefCell<HostStateTable>;

struct Panel {
    id: MountId,
    provider: Subject,
    host: Rc<Host>,
}

impl Panel {
    fn new(core: &mut Core, owner: &Subject, index: usize) -> Result<Self, String> {
        // Every placement deliberately reuses exactly the same local IDs.
        let mut scene = Scene::default();
        scene.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["insert", 1, 2, null]),
            json!(["attr", 2, "padding", 10]),
            json!(["attr", 2, "gap", 8]),
            json!(["create", 3, "element", "label", ""]),
            json!([
                "attr",
                3,
                "label",
                format!("{} · panel {}", owner.app(), index + 1)
            ]),
            json!(["insert", 2, 3, null]),
            json!(["create", BUTTON, "element", "button", ""]),
            json!(["attr", BUTTON, "label", "Select"]),
            json!(["event", BUTTON, "click", true]),
            json!(["insert", 2, BUTTON, null]),
            json!(["create", 5, "element", "label", ""]),
            json!(["insert", 2, 5, null]),
        ])?;
        Ok(Self {
            id: core.presentation().mount(owner, scene, true)?,
            provider: owner.clone(),
            host: Rc::new(RefCell::new(HostStateTable::new())),
        })
    }
}

struct Reply {
    index: usize,
    start: Instant,
    work: Pending<(Instant, Value)>,
}

#[derive(Default)]
struct Input {
    up: Cell<Option<Instant>>,
    pending: RefCell<VecDeque<Reply>>,
    clicks: Cell<usize>,
}

#[derive(Serialize)]
struct Click {
    index: usize,
    to_owner_us: u64,
    to_commit_us: u64,
    to_paint_us: u64,
}

#[derive(Serialize)]
struct Frame {
    paint_interval_us: Option<u64>,
    update_us: u64,
    tree_us: u64,
    through_paint_us: u64,
    visible_commits: usize,
    hidden_commits: usize,
    clicks: Vec<Click>,
}

fn micros(start: Instant, end: Instant) -> u64 {
    end.duration_since(start).as_micros() as u64
}

struct Run {
    core: Rc<RefCell<Core>>,
    owners: Vec<Subject>,
    panels: Vec<Panel>,
    hosts: Vec<Weak<Host>>,
    visible: usize,
    suspend: bool,
    tick: usize,
    input: Rc<Input>,
    samples: Rc<RefCell<Vec<Frame>>>,
    previous: Rc<Cell<Option<Instant>>>,
    resources: Vec<Value>,
    out: PathBuf,
}

impl Run {
    fn new(case: &str, out: PathBuf) -> Result<Self, String> {
        let (count, visible, suspend) = match case {
            "single" => (1, 1, false),
            "all" => (20, 20, false),
            "hidden" => (20, 12, false),
            "suspended" => (20, 12, true),
            _ => return Err("unknown panel workload".into()),
        };
        let mut core = Core::open(&out.with_extension("state"))?;
        let mut owners = vec![];
        // The same pinned trusted implementation is bound to distinct app
        // installations. Each has one live generation and one serial worker.
        for n in 0..count.min(8) {
            let name = format!("fixture{n}");
            core.install(
                &name,
                "cavetto",
                1,
                1,
                b"panel-provider",
                "c9cb5025e5783a96a125fb7393e895437cc608d513daa97c40f0a0fbb033ce97",
            )?;
            let owner = core.activate(&name, |r| {
                if r.app == name && r.artifact == b"panel-provider" {
                    Ok(())
                } else {
                    Err("fixture binding failed".into())
                }
            })?;
            let worker = core.dispatch(&owner, |ctx| Ok(ctx.subject().clone()))?;
            assert_eq!(worker.wait(Duration::from_secs(2))?, owner);
            owners.push(owner);
        }
        let panels = (0..count)
            .map(|i| Panel::new(&mut core, &owners[i % owners.len()], i))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            core: Rc::new(RefCell::new(core)),
            owners,
            hosts: panels.iter().map(|p| Rc::downgrade(&p.host)).collect(),
            panels,
            visible,
            suspend,
            tick: 0,
            input: Rc::default(),
            samples: Rc::default(),
            previous: Rc::default(),
            resources: vec![],
            out,
        })
    }

    fn snapshot(&mut self, phase: &str) {
        let mut core = self.core.borrow_mut();
        let live = self
            .owners
            .iter()
            .filter(|s| s.is_live())
            .map(|s| core.subject(s.app()).unwrap())
            .collect::<BTreeSet<_>>();
        let instances = live.iter().map(Subject::instance).collect::<BTreeSet<_>>();
        assert_eq!(live.len(), instances.len());
        let roots = self
            .panels
            .iter()
            .filter(|p| core.presentation().scene(p.id).is_ok())
            .count();
        let hosts: Vec<_> = self.hosts.iter().filter_map(Weak::upgrade).collect();
        assert_eq!(hosts.len(), roots, "Host state leaked past detach");
        let entries = hosts
            .iter()
            .map(|h| h.borrow().entries.len())
            .sum::<usize>();
        let rollup = fs::read_to_string("/proc/self/smaps_rollup").unwrap();
        let kib = |key: &str| -> u64 {
            rollup
                .lines()
                .find(|line| line.starts_with(key))
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse()
                .unwrap()
        };
        let threads: Vec<_> = fs::read_dir("/proc/self/task")
            .unwrap()
            .flatten()
            .filter_map(|t| fs::read_to_string(t.path().join("comm")).ok())
            .collect();
        let workers = threads
            .iter()
            .filter(|s| s.starts_with("cavetto-fixture"))
            .count();
        assert_eq!(workers, live.len());
        self.resources.push(json!({
            "phase":phase, "instances":instances.len(), "workers":workers,
            "mounted":roots, "host_tables":hosts.len(), "host_entries":entries,
            "rss_kib":kib("Rss:"), "pss_kib":kib("Pss:"),
            "private_kib":kib("Private_Clean:")+kib("Private_Dirty:"),
            "threads":threads.len(), "open_fds":fs::read_dir("/proc/self/fd").unwrap().count()-1
        }));
    }

    fn visibility(&mut self) {
        self.snapshot("all_warmed");
        let mut core = self.core.borrow_mut();
        let presentation = core.presentation();
        for p in &self.panels[self.visible..] {
            presentation
                .commit(&p.provider, p.id, &[json!(["attr", 2, "hidden", true])])
                .unwrap();
            let revision = presentation.scene(p.id).unwrap().revision();
            assert!(presentation.route(p.id, revision, BUTTON, "click").is_err());
        }
    }

    fn points(&self) {
        let points = self.panels[..self.visible]
            .iter()
            .map(|p| {
                let rect = &p.host.borrow().bounds_by_node[&BUTTON];
                assert!(rect.width > 0. && rect.height > 0.);
                [
                    (rect.x + rect.width * 0.5).round() as i32,
                    (rect.y + rect.height * 0.5).round() as i32,
                ]
            })
            .collect::<Vec<_>>();
        let tmp = self.out.with_extension("writing");
        fs::write(&tmp, serde_json::to_vec(&points).unwrap()).unwrap();
        fs::rename(tmp, self.out.with_extension("points")).unwrap();
    }

    fn detach(&mut self) {
        assert!(self.input.pending.borrow().is_empty());
        assert_eq!(self.samples.borrow().len(), FRAMES);
        self.snapshot("measured");
        let mut core = self.core.borrow_mut();
        let presentation = core.presentation();
        assert!(presentation.focused().is_some(), "no input focus");
        for panel in self.panels.drain(..) {
            let id = panel.id;
            let rev = presentation.scene(id).unwrap().revision();
            assert!(presentation.unmount(id));
            assert!(presentation.scene(id).is_err());
            assert!(presentation.route(id, rev, BUTTON, "click").is_err());
            assert!(presentation
                .commit(&panel.provider, id, &[json!(["attr", 5, "label", "late"])])
                .is_err());
        }
        assert!(presentation.focused().is_none());
    }

    fn cleanup(&mut self, cx: &mut Context<Self>) {
        if self.tick == END {
            self.detach();
        } else if self.tick == END + DRAIN {
            self.snapshot("detached");
            for s in &self.owners {
                assert!(self.core.borrow_mut().close(s.app()));
                assert!(!s.is_live());
            }
        } else if self.tick == END + 2 * DRAIN {
            self.snapshot("closed");
            fs::write(
                &self.out,
                serde_json::to_vec(&json!({
                    "resources": self.resources, "frames":*self.samples.borrow(),
                    "all_visible_warmup":WARM, "visibility_warmup":SETTLE, "drain":DRAIN,
                    "visible":self.visible, "suspended":self.suspend,
                }))
                .unwrap(),
            )
            .unwrap();
            cx.quit();
        }
    }
}

impl Render for Run {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut grid = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x171c19));
        window.request_animation_frame();
        if self.tick >= END {
            self.cleanup(cx);
            self.tick += 1;
            return grid;
        }
        if self.tick == WARM {
            self.visibility();
        }
        let measured = self.tick >= WARM + SETTLE;
        if self.tick == WARM + SETTLE - 1 {
            self.points();
        }
        let visible = if self.tick < WARM {
            self.panels.len()
        } else {
            self.visible
        };
        let active = if self.suspend {
            visible
        } else {
            self.panels.len()
        };
        let start = Instant::now();
        let mut clicked = vec![];
        let mut core = self.core.borrow_mut();
        let presentation = core.presentation();
        // Scripted display changes run in the Host to control update volume.
        // Clicks take the asynchronous Core owner path, never a UI thread wait.
        for p in &self.panels[..active] {
            presentation
                .commit(
                    &p.provider,
                    p.id,
                    &[json!(["attr", 5, "label", format!("Update {}", self.tick)])],
                )
                .unwrap();
        }
        {
            let mut queue = self.input.pending.borrow_mut();
            while let Some(reply) = queue.front() {
                let Some((worker, cmd)) = reply.work.try_take().unwrap() else {
                    break;
                };
                let p = &self.panels[reply.index];
                presentation.commit(&p.provider, p.id, &[cmd]).unwrap();
                clicked.push((reply.index, reply.start, worker, Instant::now()));
                queue.pop_front();
            }
        }
        let updated = Instant::now();
        let input = self.input.clone();
        grid = grid.child(
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture {
                            input.up.set(Some(Instant::now()));
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        );
        for (row_index, group) in self.panels[..visible].chunks(5).enumerate() {
            let mut row = div().flex().h(px(155.));
            for (col, panel) in group.iter().enumerate() {
                let index = row_index * 5 + col;
                let id = panel.id;
                let owner = panel.provider.clone();
                let input = self.input.clone();
                let registry = self.core.clone();
                let tree = render_scene_tree(
                    presentation.scene(id).unwrap(),
                    panel.host.clone(),
                    "panel-cost".into(),
                    Rc::new(move |chain| {
                        let start = input.up.take().expect("missing mouse-up capture");
                        assert_eq!(chain.len(), 1);
                        let event = &chain[0];
                        assert_eq!(event.target_node_id, BUTTON);
                        assert_eq!(event.event_type, "click");
                        let mut core = registry.borrow_mut();
                        let presentation = core.presentation();
                        let actual = presentation
                            .route(id, event.scene_revision, BUTTON, "click")
                            .unwrap();
                        assert_eq!(actual, &owner);
                        presentation.focus(id, BUTTON).unwrap();
                        let click = input.clicks.get() + 1;
                        input.clicks.set(click);
                        let work = core
                            .dispatch(&owner, move |ctx| {
                                let worker = Instant::now();
                                Ok((
                                    worker,
                                    json!([
                                        "attr",
                                        BUTTON,
                                        "label",
                                        format!("{} · {click}", ctx.subject().app())
                                    ]),
                                ))
                            })
                            .unwrap();
                        input
                            .pending
                            .borrow_mut()
                            .push_back(Reply { index, start, work });
                    }),
                    window,
                    cx,
                );
                row = row.child(
                    div()
                        .id(("mount", index))
                        .w(px(200.))
                        .h_full()
                        .p_1()
                        .child(tree),
                );
            }
            grid = grid.child(row);
        }
        let built = Instant::now();
        self.tick += 1;
        if measured {
            let samples = self.samples.clone();
            let previous = self.previous.clone();
            grid = grid.child(
                canvas(
                    |_, _, _| (),
                    move |_, (), _, _| {
                        let paint = Instant::now();
                        samples.borrow_mut().push(Frame {
                            paint_interval_us: previous
                                .replace(Some(paint))
                                .map(|last| micros(last, paint)),
                            update_us: micros(start, updated),
                            tree_us: micros(updated, built),
                            through_paint_us: micros(start, paint),
                            visible_commits: visible,
                            hidden_commits: active - visible,
                            clicks: clicked
                                .into_iter()
                                .map(|(index, start, owner, commit)| Click {
                                    index,
                                    to_owner_us: micros(start, owner),
                                    to_commit_us: micros(start, commit),
                                    to_paint_us: micros(start, paint),
                                })
                                .collect(),
                        });
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        grid
    }
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 2 || !Path::new("/proc/self/smaps_rollup").exists() {
        return Err("Use tools/bench/run_panel_cost.py on Linux with procfs".into());
    }
    let run = Run::new(&args[0], args[1].clone().into())?;
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = gpui::Bounds::centered(None, size(px(1000.), px(620.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Cavetto Panel Cost");
                cx.new(|_| run)
            },
        )
        .expect("open GPUI benchmark");
    });
    Ok(())
}
