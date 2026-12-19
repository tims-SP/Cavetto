//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX).
//! Native input, clipping, blend and motion on independently mounted providers.
use cavetto_rune_host_renderer::harness::benchmark::{run_window, Draw};
use cavetto_scene_mutation::Scene;
use serde_json::{json, Value};
use std::{fs, path::PathBuf, time::Instant};

fn provider(index: usize, mode: &str) -> Result<Scene, String> {
    let mut scene = Scene::default();
    let effects = mode != "plain";
    scene.apply_batch(&[
        json!(["create",1,"fragment","",""]),
        json!(["create",2,"element","panel",""]),
        json!(["insert",1,2,null]),
        json!(["attr",2,"width",240]),
        json!(["attr",2,"height",200]),
        json!(["attr",2,"background","#808080"]),
        json!(["create",3,"element","panel",""]),
        json!(["insert",2,3,null]),
        json!(["attr",3,"position","absolute"]),
        json!(["attr",3,"left",16]),
        json!(["attr",3,"top",16]),
        json!(["attr",3,"width",156]),
        json!(["attr",3,"height",104]),
        json!(["attr",3,"overflow","hidden"]),
        json!(["create",4,"element","panel",""]),
        json!(["insert",3,4,null]),
        json!(["attr",4,"id","card"]),
        json!(["event",4,"click",true]),
        json!(["attr",4,"width",128]),
        json!(["attr",4,"height",80]),
        json!(["attr",4,"position","absolute"]),
        json!(["attr",4,"top",12]),
        json!(["attr",4,"left",0]),
        json!(["attr",4,"transform2d",{"translateX":76}]),
        json!(["attr",4,"background","#ff0000"]),
        json!(["attr",4,"contentBlur",if effects {6} else {0}]),
        json!(["attr",4,"blendMode",if effects {"multiply"} else {"normal"}]),
        json!(["create",5,"element","panel",""]),
        json!(["insert",4,5,null]),
        json!(["attr",5,"position","absolute"]),
        json!(["attr",5,"left",40]),
        json!(["attr",5,"top",0]),
        json!(["attr",5,"width",88]),
        json!(["attr",5,"height",80]),
        json!(["attr",5,"background","#0000ff"]),
        json!(["create",6,"element","panel",""]),
        json!(["insert",2,6,null]),
        json!(["attr",6,"id","meter"]),
        json!(["attr",6,"position","absolute"]),
        json!(["attr",6,"left",16]),
        json!(["attr",6,"top",140]),
        json!(["attr",6,"height",24]),
        json!(["attr",6,"background","#ffcc33"]),
        json!(["create",7,"element","panel",""]),
        json!(["insert",2,7,null]),
        json!(["attr",7,"position","absolute"]),
        json!(["attr",7,"left",16]),
        json!(["attr",7,"top",36]),
        json!(["attr",7,"width",156]),
        json!(["attr",7,"height",24]),
        json!(["attr",7,"backdropBlur",if mode=="overlay"{6}else{0}]),
        json!(["motion",6,{"op":"submit_track","track":{
                "track_id":"pulse","identity":{"scene_id":"main","element_id":"meter"},
                "channel":"width", "driver":{"kind":"tween","duration_ms":350+index*137,"easing":"linear"},
                "from":{"kind":"scalar","value":24},"to":{"kind":"scalar","value":192},
                "repeat_count":1000,"auto_reverse":true
            }}]),
    ])?;

    Ok(scene)
}

struct Experiment {
    grid: Scene,
    roots: Vec<(String, Scene)>,
    samples: Vec<Value>,
    events: Vec<Value>,
    previous: Option<Instant>,
    records: usize,
    output: PathBuf,
    shifted_at: Option<usize>,
    deadline: Option<Instant>,
}

impl Experiment {
    fn new(count: usize, mode: &str, records: usize, output: PathBuf) -> Result<Self, String> {
        let mut grid = Scene::default();
        let mut batch = vec![
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "row", ""]),
            json!(["insert", 1, 2, null]),
            json!(["attr", 2, "height", 200]),
            json!(["attr", 2, "width", 960]),
        ];
        let mut roots = vec![];
        for i in 0..count {
            let id = i + 3;
            let name = format!("mount-{i}");
            batch.extend([
                json!(["create", id, "element", "panel", ""]),
                json!(["insert", 2, id, null]),
                json!(["attr", id, "id", name]),
                json!(["attr", id, "width", 240]),
                json!(["attr", id, "height", 200]),
            ]);
            roots.push((name, provider(i, mode)?));
        }
        grid.apply_batch(&batch)?;
        Ok(Self {
            grid,
            roots,
            samples: vec![],
            events: vec![],
            previous: None,
            records,
            output,
            shifted_at: None,
            deadline: None,
        })
    }

    fn scene(&self, revision: u64) -> Result<Scene, String> {
        let mounts: Vec<_> = self
            .roots
            .iter()
            .enumerate()
            .map(|(i, (name, scene))| (name.as_str(), scene, (i + 1) as u16))
            .collect();
        self.grid.mount_surfaces(&mounts, revision)
    }

    fn draw(&mut self, draw: Draw<'_>) -> Result<Option<Scene>, String> {
        // Shader compilation is part of cold startup, not this draw interval.
        let deadline = self
            .deadline
            .get_or_insert_with(|| draw.drawn + std::time::Duration::from_secs(55));
        if draw.drawn > *deadline {
            return Err("surface effects benchmark timed out".into());
        }
        for input in draw.inputs {
            let target = input.event.target_node_id;
            let root = (target >> 32)
                .checked_sub(1)
                .ok_or("unexpected shell click")?;
            if input.event.scene_revision != input.origin.revision()
                || root as usize >= self.roots.len()
            {
                return Err("invalid effect target".into());
            }
            self.events.push(json!({
                "shifted":input.origin.revision() == 2,
                "root":root, "node":target & u64::from(u32::MAX), "kind":input.event.event_type,
                "point":input.event.point.ok_or("missing physical pointer position")?,
            }));
        }
        let interval = self
            .previous
            .replace(draw.drawn)
            .map(|t| draw.drawn.duration_since(t).as_micros());
        let widths = (1..=self.roots.len())
            .map(|ns| {
                let id = ((ns as u64) << 32) | 6;
                draw.host
                    .painted_bounds
                    .get(&id)
                    .map(|b| b.width)
                    .ok_or("missing meter")
            })
            .collect::<Result<Vec<_>, _>>()?;
        let [blur, backdrop, opacity] = draw.view.drawn_effects();
        let (_, gaps) = draw.view.motion_progress();
        if gaps != 0 || !draw.view.motion().lock().diagnostics.is_empty() {
            return Err("surface motion stream lost commands".into());
        }
        self.samples.push(json!({
            "frame_seq":draw.host.frame_seq, "paint_interval_us":interval,
            "through_paint_us":draw.drawn.duration_since(draw.tree_started).as_micros(),
            "tree_us":draw.tree_finished.duration_since(draw.tree_started).as_micros(),
            "meter_widths":widths, "content_blur_nodes":blur, "backdrop_blur_nodes":backdrop, "opacity_nodes":opacity,
        }));
        let probe = self.records == 0;
        if probe && self.samples.len() == 5 {
            fs::write(self.output.with_extension("ready"), "ready").map_err(|e| e.to_string())?;
        }
        if self
            .shifted_at
            .is_some_and(|at| self.samples.len() == at + 5)
        {
            fs::write(self.output.with_extension("shifted"), "shifted")
                .map_err(|e| e.to_string())?;
        }
        // Sending XTest events is asynchronous. Wait for the final visible
        // target in each phase before changing the scene or collecting results.
        if probe
            && self.shifted_at.is_none()
            && self.events.len() >= 12
            && self.output.with_extension("shift").exists()
        {
            // Update every other provider, leaving the others' independent hit regions intact.
            for (_, scene) in self.roots.iter_mut().step_by(2) {
                scene.apply_batch(&[
                    json!(["attr", 3, "width", 132]),
                    json!(["attr",4,"transform2d",{"translateX":56}]),
                ])?;
            }
            self.shifted_at = Some(self.samples.len());
            return self.scene(2).map(Some);
        }
        if self.samples.len() == self.records
            || probe && self.events.len() >= 22 && self.output.with_extension("stop").exists()
        {
            let report = json!({"events":self.events, "frames":self.samples, "backend":"rune"});
            fs::write(&self.output, report.to_string()).map_err(|e| e.to_string())?;
            return Ok(None);
        }
        Ok(Some(draw.host.scene.clone()))
    }
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 4 || !matches!(args[1].as_str(), "plain" | "effects" | "overlay") {
        return Err("expected ROOTS MODE FRAME_COUNT OUTPUT".into());
    }
    let count: usize = args[0].parse().map_err(|_| "invalid root count")?;
    let records: usize = args[2].parse().map_err(|_| "invalid frame count")?;
    if !(1..=4).contains(&count) || records > 10000 || (records == 0 && count != 4) {
        return Err("invalid sample size".into());
    }
    let mut run = Experiment::new(count, &args[1], records, PathBuf::from(&args[3]))?;
    run_window(
        "Cavetto Surface Effects",
        (960., 200.),
        run.scene(1)?,
        move |frame| run.draw(frame),
    )
}
