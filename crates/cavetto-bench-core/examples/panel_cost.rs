//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX).
//! Actual Linux window and Core provider workers, driven by tools/bench/run_panel_cost.py.
use cavetto_core::{
    execution::Pending,
    presentation::{MountId, Skin},
    Core, Subject,
};
use cavetto_rune_host_renderer::harness::benchmark::{run_window, Draw, Input};
use cavetto_scene_mutation::Scene;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const BUTTON: u64 = 4;
const WARM: usize = 24;
const SETTLE: usize = 16;
const FRAMES: usize = 108;
const END: usize = WARM + SETTLE + FRAMES;
const DRAIN: usize = 14;

struct Panel {
    id: MountId,
    provider: Subject,
    slot: String,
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
            slot: format!("panel-{index}"),
        })
    }
}

struct Reply {
    index: usize,
    start: Instant,
    work: Pending<(Instant, Value)>,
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

struct Prepared {
    start: Instant,
    updated: Instant,
    visible: usize,
    hidden: usize,
    clicked: Vec<(usize, Instant, Instant, Instant)>,
}

struct Run {
    core: Core,
    home: MountId,
    owners: Vec<Subject>,
    panels: Vec<Panel>,
    visible: usize,
    suspend: bool,
    tick: usize,
    clicks: usize,
    pending: VecDeque<Reply>,
    samples: Vec<Frame>,
    previous: Option<Instant>,
    resources: Vec<Value>,
    out: PathBuf,
}

fn grid(count: usize) -> Result<Scene, String> {
    let mut scene = Scene::default();
    let mut batch = vec![
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "panel", ""]),
        json!(["insert", 1, 2, null]),
        json!(["attr", 2, "width", 1000]),
        json!(["attr", 2, "height", 620]),
        json!(["attr", 2, "background", "#171c19"]),
    ];
    for index in 0..count {
        let id = index + 3;
        batch.extend([
            json!(["create", id, "element", "panel", ""]),
            json!(["insert", 2, id, null]),
            json!(["attr", id, "id", format!("panel-{index}")]),
            json!(["attr", id, "width", 200]),
            json!(["attr", id, "height", 155]),
            json!(["attr", id, "position", "absolute"]),
            json!(["attr", id, "left", (index % 5) * 200]),
            json!(["attr", id, "top", (index / 5) * 155]),
        ]);
    }
    scene.apply_batch(&batch)?;
    Ok(scene)
}

fn slots(panels: &[Panel]) -> Vec<(&str, MountId, u16)> {
    panels
        .iter()
        .enumerate()
        .map(|(index, panel)| (panel.slot.as_str(), panel.id, (index + 1) as u16))
        .collect()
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

        let presentation = core.presentation();
        presentation.switch_skin(&owners[0], Skin::default(), |_| Ok(()))?;
        let home = presentation.mount_home(&owners[0], grid(count)?)?;
        Ok(Self {
            core,
            home,
            owners,
            panels,
            visible,
            suspend,
            tick: 0,
            clicks: 0,
            pending: VecDeque::new(),
            samples: vec![],
            previous: None,
            resources: vec![],
            out,
        })
    }

    fn snapshot(&mut self, phase: &str, scene: &Scene) -> Result<(), String> {
        let core = &mut self.core;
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

        let provider_entries = self
            .panels
            .iter()
            .map(|p| core.presentation().scene(p.id).map(Scene::node_count))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .sum::<usize>();
        let attached = scene.mounted_motion().len();
        let rendered = scene
            .nodes()
            .keys()
            .filter(|&&id| id > u64::from(u32::MAX))
            .count();
        let expected = if phase == "measured" {
            self.visible
        } else {
            roots
        };
        if attached != expected || rendered != expected * 4 || provider_entries != roots * 5 {
            return Err(format!(
                "unexpected attached roots or retained provider nodes after {phase}"
            ));
        }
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
            "mounted":roots, "attached":attached, "rendered_nodes":rendered, "provider_nodes":provider_entries,
            "rss_kib":kib("Rss:"), "pss_kib":kib("Pss:"),
            "private_kib":kib("Private_Clean:")+kib("Private_Dirty:"),
            "threads":threads.len(), "open_fds":fs::read_dir("/proc/self/fd").unwrap().count()-1
        }));
        Ok(())
    }

    fn visibility(&mut self) -> Result<(), String> {
        let presentation = self.core.presentation();
        for p in &self.panels[self.visible..] {
            presentation.commit(&p.provider, p.id, &[json!(["attr", 2, "hidden", true])])?;
            let revision = presentation.scene(p.id)?.revision();
            assert!(presentation.route(p.id, revision, BUTTON, "click").is_err());
        }
        Ok(())
    }

    fn points(&self, frame: &Draw<'_>) -> Result<(), String> {
        let mut points = vec![];
        for n in 0..self.visible {
            let key = ((n as u64 + 1) << 32) | BUTTON;
            let rect = frame
                .host
                .painted_bounds
                .get(&key)
                .ok_or("missing visible panel button")?;
            points.push([
                (rect.x + rect.width * 0.5).round() as i32,
                (rect.y + rect.height * 0.5).round() as i32,
            ]);
        }
        let tmp = self.out.with_extension("writing");
        fs::write(
            &tmp,
            serde_json::to_vec(&points).map_err(|e| e.to_string())?,
        )
        .and_then(|_| fs::rename(tmp, self.out.with_extension("points")))
        .map_err(|e| e.to_string())
    }

    fn route(&mut self, input: Input) -> Result<(), String> {
        if input.event.event_type != "click" || input.event.point.is_none() {
            return Err("expected a physical panel click".into());
        }
        let target = input.event.target_node_id;
        let mounted = slots(&self.panels[..self.visible]);
        let presentation = self.core.presentation();
        let (subject, id, local) = presentation.route_slot(
            self.home,
            &mounted,
            target,
            input.event.scene_revision,
            input.origin.revision(),
            "click",
        )?;
        let index = self
            .panels
            .iter()
            .position(|p| p.id == id)
            .ok_or("foreign click")?;
        let owner = &self.panels[index].provider;
        if subject != owner || local != BUTTON || !input.origin.has_listener(target, "click") {
            return Err("input reached the wrong provider".into());
        }
        presentation.focus(id, BUTTON)?;
        self.clicks += 1;
        let click = self.clicks;
        let work = self.core.dispatch(owner, move |ctx| {
            let received = Instant::now();
            Ok((
                received,
                json!([
                    "attr",
                    BUTTON,
                    "label",
                    format!("{} · {click}", ctx.subject().app())
                ]),
            ))
        })?;
        self.pending.push_back(Reply {
            index,
            start: input.received,
            work,
        });
        Ok(())
    }

    fn prepare(&mut self) -> Result<(Scene, Prepared), String> {
        let start = Instant::now();
        let mut clicked = vec![];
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
        let presentation = self.core.presentation();
        for p in &self.panels[..active] {
            presentation.commit(
                &p.provider,
                p.id,
                &[json!(["attr", 5, "label", format!("Update {}", self.tick)])],
            )?;
        }
        while let Some(reply) = self.pending.front() {
            let Some((worker, cmd)) = reply.work.try_take()? else {
                break;
            };
            let p = &self.panels[reply.index];
            presentation.commit(&p.provider, p.id, &[cmd])?;
            clicked.push((reply.index, reply.start, worker, Instant::now()));
            self.pending.pop_front();
        }
        let scene = presentation.compose_active(
            self.home,
            &slots(&self.panels[..visible]),
            self.tick as u64 + 1,
        )?;
        Ok((
            scene,
            Prepared {
                start,
                updated: Instant::now(),
                visible,
                hidden: active - visible,
                clicked,
            },
        ))
    }

    fn detach(&mut self) -> Result<(), String> {
        if !self.pending.is_empty() || self.samples.len() != FRAMES {
            return Err("unfinished provider replies".into());
        }
        let presentation = self.core.presentation();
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

        Ok(())
    }

    fn drawn(
        &mut self,
        mut draw: Draw<'_>,
        previous: &mut Option<Prepared>,
    ) -> Result<Option<Scene>, String> {
        let scene = &draw.host.scene;
        if self.tick == WARM + SETTLE - 1 {
            self.points(&draw)?;
        }
        for input in draw.inputs.drain(..) {
            self.route(input)?;
        }
        if let Some(prepared) = previous.take().filter(|_| self.tick >= WARM + SETTLE) {
            self.samples.push(Frame {
                paint_interval_us: self
                    .previous
                    .replace(draw.drawn)
                    .map(|t| micros(t, draw.drawn)),
                update_us: micros(prepared.start, prepared.updated),
                tree_us: micros(draw.tree_started, draw.tree_finished),
                through_paint_us: micros(prepared.start, draw.drawn),
                visible_commits: prepared.visible,
                hidden_commits: prepared.hidden,
                clicks: prepared
                    .clicked
                    .into_iter()
                    .map(|(index, start, owner, commit)| Click {
                        index,
                        to_owner_us: micros(start, owner),
                        to_commit_us: micros(start, commit),
                        to_paint_us: micros(start, draw.drawn),
                    })
                    .collect(),
            });
        }
        self.tick += 1;
        if self.tick == WARM {
            self.snapshot("all_warmed", scene)?;
            self.visibility()?;
        }
        if self.tick < END {
            let (scene, info) = self.prepare()?;
            *previous = Some(info);
            return Ok(Some(scene));
        }
        if self.tick == END {
            self.snapshot("measured", scene)?;
            self.detach()?;
            return self
                .core
                .presentation()
                .compose_active(self.home, &[], self.tick as u64 + 1)
                .map(Some);
        }
        if self.tick == END + DRAIN {
            self.snapshot("detached", scene)?;
            for owner in &self.owners {
                if !self.core.close(owner.app()) || owner.is_live() {
                    return Err("provider failed to close".into());
                }
            }
        }
        if self.tick == END + 2 * DRAIN {
            self.snapshot("closed", scene)?;
            let data = json!({
                "backend":"rune", "latency_origin":"native_event_sink",
                "resources":self.resources, "frames":self.samples, "all_visible_warmup":WARM,
                "visibility_warmup":SETTLE, "drain":DRAIN,
                "visible":self.visible, "suspended":self.suspend,
            });
            fs::write(&self.out, data.to_string()).map_err(|e| e.to_string())?;
            return Ok(None);
        }
        Ok(Some(scene.clone()))
    }
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 2 || !Path::new("/proc/self/smaps_rollup").exists() {
        return Err("Use tools/bench/run_panel_cost.py on Linux with procfs".into());
    }
    let mut run = Run::new(&args[0], args[1].clone().into())?;
    let (initial, info) = run.prepare()?;
    let mut previous = Some(info);
    run_window("Cavetto Panel Cost", (1000., 620.), initial, move |frame| {
        run.drawn(frame, &mut previous)
    })
}
