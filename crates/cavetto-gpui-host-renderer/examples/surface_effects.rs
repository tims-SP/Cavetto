//! Native leg of tools/bench/run_surface_effects.py. Each root has independent
//! Scene, input and Motion state. Node and public IDs intentionally collide.
#![recursion_limit = "256"]
use cavetto_gpui_host_renderer::{render_scene_tree, HostStateTable};
use cavetto_scene_mutation::Scene;
use gpui::{canvas, div, prelude::*, px, size, App, Context, Window, WindowBounds, WindowOptions};
use serde_json::{json, Value};
use std::{cell::RefCell, fs, path::PathBuf, rc::Rc, time::Instant};

#[derive(Clone)]
struct Root {
    scene: Scene,
    host: Rc<RefCell<HostStateTable>>,
}

impl Root {
    fn new(index: usize, mode: &str) -> anyhow::Result<Self> {
        let mut scene = Scene::default();
        let effects = mode != "plain";
        scene.apply_batch(json!([
            ["create",1,"fragment","",""],
            ["create",2,"element","panel",""],
            ["insert",1,2,null],
            ["attr",2,"width",240],["attr",2,"height",200],["attr",2,"background","#808080"],
            ["create",3,"element","panel",""],
            ["insert",2,3,null],
            ["attr",3,"position","absolute"],["attr",3,"left",16],["attr",3,"top",16],
            ["attr",3,"width",156],["attr",3,"height",104],["attr",3,"overflow","hidden"],
            ["create",4,"element","panel",""],
            ["insert",3,4,null],
            ["attr",4,"id","card"],["event",4,"click",true],
            ["attr",4,"width",128],["attr",4,"height",80],
            ["attr",4,"position","absolute"],["attr",4,"top",12],["attr",4,"left",0],
            ["attr",4,"transform2d",{"translateX":76}],
            ["attr",4,"background","#ff0000"],
            ["attr",4,"contentBlur",if effects {6} else {0}],
            ["attr",4,"blendMode",if effects {"multiply"} else {"normal"}],
            ["create",5,"element","panel",""],
            ["insert",4,5,null],
            ["attr",5,"position","absolute"],["attr",5,"left",40],["attr",5,"top",0],
            ["attr",5,"width",88],["attr",5,"height",80],["attr",5,"background","#0000ff"],
            ["create",6,"element","panel",""],
            ["insert",2,6,null],["attr",6,"id","meter"],
            ["attr",6,"position","absolute"],["attr",6,"left",16],["attr",6,"top",140],
            ["attr",6,"height",24],["attr",6,"background","#ffcc33"],
            ["create",7,"element","panel",""],["insert",2,7,null],
            ["attr",7,"position","absolute"],["attr",7,"left",16],["attr",7,"top",36],
            ["attr",7,"width",156],["attr",7,"height",24],
            ["attr",7,"backdropBlur",if mode=="overlay"{6}else{0}],
            ["motion",6,{"op":"submit_track","track":{
                "track_id":"pulse","identity":{"scene_id":"main","element_id":"meter"},
                "channel":"width", "driver":{"kind":"tween","duration_ms":350+index*137,"easing":"linear"},
                "from":{"kind":"scalar","value":24},"to":{"kind":"scalar","value":192},
                "repeat_count":1000,"auto_reverse":true
            }}]
        ]).as_array().unwrap()).map_err(anyhow::Error::msg)?;
        Ok(Self {
            scene,
            host: Rc::new(RefCell::new(HostStateTable::new())),
        })
    }
}

struct Experiment {
    roots: Vec<Root>,
    samples: Rc<RefCell<Vec<Value>>>,
    events: Rc<RefCell<Vec<Value>>>,
    last: Rc<RefCell<Option<Instant>>>,
    records: usize,
    output: PathBuf,
    shifted_at: Option<usize>,
}

impl Render for Experiment {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = Instant::now();
        if self.records == 0
            && self.shifted_at.is_none()
            && self.output.with_extension("shift").exists()
        {
            // Change the transform and the clip in alternate roots in one
            // layout pass. Untouched roots retain their original hitboxes.
            for root in self.roots.iter_mut().step_by(2) {
                root.scene
                    .apply_batch(&[
                        json!(["attr", 3, "width", 132]),
                        json!(["attr",4,"transform2d",{"translateX":56}]),
                    ])
                    .unwrap();
            }
            self.shifted_at = Some(self.samples.borrow().len());
        }
        let shifted_at = self.shifted_at;
        let mut strip = div().flex().size_full();
        for (index, root) in self.roots.iter().enumerate() {
            let events = self.events.clone();
            let tree = render_scene_tree(
                &root.scene,
                root.host.clone(),
                "surface-effects".into(),
                Rc::new(move |chain| {
                    for event in chain {
                        events.borrow_mut().push(json!({"shifted":shifted_at.is_some(),"root":index,"node":event.target_node_id,"kind":event.event_type,"point":event.point}));
                    }
                }),
                window,
                cx,
            );
            strip = strip.child(
                div()
                    .id(index)
                    .relative()
                    .w(px(240.))
                    .h(px(200.))
                    .child(tree),
            );
        }
        let roots = self.roots.clone();
        let samples = self.samples.clone();
        let events = self.events.clone();
        let previous = self.last.clone();
        let target = self.records;
        let output = self.output.clone();
        let marker = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let now = Instant::now();
                let interval = previous
                    .replace(Some(now))
                    .map(|prev| now.duration_since(prev).as_micros());
                let widths: Vec<_> = roots
                    .iter()
                    .map(|root| {
                        let host = root.host.borrow();
                        assert_eq!(host.last_motion_seq, 1);
                        assert_eq!(host.motion_gap_count, 0);
                        assert!(host.motion_domain.needs_frame());
                        host.bounds_by_node[&6].width
                    })
                    .collect();
                // The snapshot describes the most recent WGPU encode/submit.
                let t = gpui::latest_compositor_telemetry();
                let mut rows = samples.borrow_mut();
                rows.push(json!({
                    "paint_interval_us":interval,
                    "through_paint_us":now.duration_since(start).as_micros(),
                    "meter_widths":widths, "telemetry_frame":t.frame_index,
                    "layers":t.compositor_layers_drawn,"pool_bytes":t.active_pool_bytes,
                    "blur_passes":t.blur_passes_executed,"backdrops":t.backdrop_captures_executed,
                    "frame_encode_ms":t.frame_encode_ms,
                }));
                // Only marker mode waits on external X11 pixel and input checks.
                let probe = target == 0;
                if probe && rows.len() == 5 {
                    fs::write(output.with_extension("ready"), "ready").unwrap();
                }
                if shifted_at.is_some_and(|start| rows.len() == start + 5) {
                    fs::write(output.with_extension("shifted"), "shifted").unwrap();
                }
                if rows.len() == target
                    || (probe && (output.with_extension("stop").exists() || rows.len() >= 1000))
                {
                    let result =
                        json!({"events":*events.borrow(),"frames":*rows, "backend":t.backend});
                    fs::write(output, serde_json::to_vec(&result).unwrap()).unwrap();
                    window.on_next_frame(|_, cx| cx.quit());
                }
            },
        );
        strip.child(marker.absolute().inset_0().size_full())
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len() == 4, "expected ROOTS MODE FRAME_COUNT OUTPUT");
    let count: usize = args[0].parse()?;
    let records: usize = args[2].parse()?;
    anyhow::ensure!(
        (1..=4).contains(&count) && records <= 10000,
        "invalid sample size"
    );
    anyhow::ensure!(
        matches!(&*args[1], "plain" | "effects" | "overlay"),
        "invalid mode"
    );
    let roots = (0..count)
        .map(|i| Root::new(i, &args[1]))
        .collect::<anyhow::Result<_>>()?;
    let run = Experiment {
        roots,
        samples: Rc::default(),
        events: Rc::default(),
        last: Rc::default(),
        records,
        output: PathBuf::from(&args[3]),
        shifted_at: None,
    };
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = gpui::Bounds::centered(None, size(px(960.), px(200.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Cavetto Surface Effects");
                cx.new(|_| run)
            },
        )
        .unwrap();
    });
    Ok(())
}
