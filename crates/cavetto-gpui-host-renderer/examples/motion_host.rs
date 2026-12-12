//! Native leg of tools/bench/run_motion_host.py. Render the original rAF
//! command batches in a real window. The final canvas is a GPUI paint marker,
//! not a GPU fence, swap-chain timestamp or hardware presentation measurement.
use cavetto_gpui_host_renderer::{render_scene_tree, HostStateTable};
use cavetto_motion::{SessionStatus, TrackState};
use cavetto_scene_mutation::Scene;
use gpui::{canvas, div, prelude::*, px, size, App, Context, Window, WindowBounds, WindowOptions};
use serde::Serialize;
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    fs,
    path::PathBuf,
    rc::Rc,
    time::Instant,
};

#[derive(Serialize)]
struct Sample {
    mutation_us: u64,
    tree_us: u64,
    through_paint_us: u64,
    paint_interval_us: Option<u64>,
    seq: u64,
    channels: usize,
    command_gaps: u64,
    trace_evictions: u64,
    interruptions: u32,
    cancelled: bool,
    shared_proxy: bool,
    clicks: usize,
}

struct Run {
    scene: Scene,
    frames: std::vec::IntoIter<Vec<Value>>,
    host: Rc<RefCell<HostStateTable>>,
    previous: Rc<RefCell<Option<Instant>>>,
    samples: Rc<RefCell<Vec<Sample>>>,
    expected_tracks: usize,
    clicks: Rc<Cell<usize>>,
    output: PathBuf,
}

impl Render for Run {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(batch) = self.frames.next() else {
            cx.quit();
            return div();
        };
        let start = Instant::now();
        self.scene.apply_batch(&batch).expect("invalid Scene batch");
        let applied = Instant::now();
        let count = self.clicks.clone();
        let tree = render_scene_tree(
            &self.scene,
            self.host.clone(),
            "motion-host".into(),
            Rc::new(move |chain| {
                for event in chain {
                    if event.event_type == "click" {
                        // B4 registers one listener on anim-node-0.
                        assert_eq!(event.target_node_id, 3);
                        count.set(count.get() + 1);
                    }
                }
            }),
            window,
            cx,
        );
        let built = Instant::now();
        let samples = self.samples.clone();
        let previous = self.previous.clone();
        let host = self.host.clone();
        let seq = self.scene.motion_seq();
        let expected = self.expected_tracks;
        let done = self.frames.len() == 0;
        let path = self.output.clone();
        let clicks = self.clicks.clone();
        window.request_animation_frame();
        div().size_full().child(tree).child(
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    let painted = Instant::now();
                    let last = previous.replace(Some(painted));
                    let hs = host.borrow();
                    assert_eq!(hs.last_motion_seq, seq);
                    assert_eq!(hs.motion_gap_count, 0);
                    let motion = &hs.motion_domain;
                    let channels = motion.resolved_channels.len();
                    assert!(!hs.bounds_by_node.is_empty(), "missing layout bounds");
                    assert!(motion.diagnostics.is_empty(), "{:?}", motion.diagnostics);
                    let mut out = samples.borrow_mut();
                    if out.is_empty() && expected == 0 {
                        let rect = &hs.bounds_by_node[&hs.node_id_by_element["anim-node-0"]];
                        assert!(rect.width > 0. && rect.height > 0.);
                        fs::write(
                            path.with_extension("point"),
                            format!(
                                "{:.0} {:.0}",
                                rect.x + rect.width * 0.3,
                                rect.y + rect.height * 0.5
                            ),
                        )
                        .unwrap();
                    }
                    let cancelled = motion
                        .tracks
                        .get("cancelled-track")
                        .is_some_and(|track| track.state == TrackState::Cancelled);
                    let interruptions = motion
                        .tracks
                        .get("spring-retarget")
                        .map_or(0, |track| track.interruption_count);
                    if expected > 0 {
                        assert_eq!(channels, expected, "missing T5.6 channels");
                        assert_eq!(seq as usize, expected * (out.len() + 1));
                    } else {
                        assert!(channels > 0, "missing B4 channels");
                        assert!(motion.tracks.contains_key("spring-retarget"));
                    }
                    out.push(Sample {
                        mutation_us: applied.duration_since(start).as_micros() as u64,
                        tree_us: built.duration_since(applied).as_micros() as u64,
                        through_paint_us: painted.duration_since(start).as_micros() as u64,
                        paint_interval_us: last
                            .map(|t| painted.duration_since(t).as_micros() as u64),
                        seq,
                        channels,
                        command_gaps: hs.motion_gap_count,
                        trace_evictions: motion.trace_stats().dropped_events,
                        interruptions,
                        cancelled,
                        clicks: clicks.get(),
                        shared_proxy: motion.sessions.get("b4-hero").is_some_and(|s| {
                            s.status == SessionStatus::Active && s.proxy.is_some()
                        }),
                    });
                    if done {
                        if expected == 0 {
                            assert!(cancelled, "cancelled component still active");
                            assert!(
                                out.iter().any(|sample| sample.shared_proxy),
                                "missing live shared transition"
                            );
                            assert!(
                                out.iter().any(|sample| sample.interruptions > 0),
                                "no live spring interruption"
                            );
                        }
                        fs::write(path, serde_json::to_vec(&*out).unwrap()).unwrap();
                        window.on_next_frame(|_, cx| cx.quit());
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mut frames =
        serde_json::from_slice::<Vec<Vec<Value>>>(&fs::read(args.next().unwrap())?)?.into_iter();
    let mut scene = Scene::default();
    scene
        .apply_batch(&frames.next().unwrap())
        .map_err(anyhow::Error::msg)?;
    let run = Run {
        scene,
        frames,
        host: Rc::new(RefCell::new(HostStateTable::new())),
        previous: Rc::default(),
        samples: Rc::default(),
        clicks: Rc::default(),
        output: PathBuf::from(args.next().unwrap()),
        expected_tracks: args.next().unwrap().to_string_lossy().parse()?,
    };
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = gpui::Bounds::centered(None, size(px(800.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Cavetto Motion Benchmark");
                cx.new(|_| run)
            },
        )
        .expect("open GPUI benchmark");
    });
    Ok(())
}
