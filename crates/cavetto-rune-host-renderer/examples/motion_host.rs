//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX).
//! Replay browser rAF batches through a native Rune window and Cavetto Motion.
use cavetto_motion::{SessionStatus, TrackState};
use cavetto_rune_host_renderer::harness::benchmark::{run_window, Draw};
use cavetto_scene_mutation::Scene;
use serde_json::{json, Value};
use std::{fs, path::PathBuf, time::Instant};

struct Replay {
    frames: std::vec::IntoIter<Vec<Value>>,
    tracks: usize,
    path: PathBuf,
    clicks: usize,
    samples: Vec<Value>,
    previous: Option<Instant>,
    pending: Option<(Instant, Instant)>,
}

impl Replay {
    fn record(&mut self, draw: &Draw<'_>, start: Instant, applied: Instant) -> Result<(), String> {
        let (seq, gaps) = draw.view.motion_progress();
        let domain = draw.view.motion();
        let motion = domain.lock();
        if gaps != 0 || seq != draw.host.scene.motion_seq() || !motion.diagnostics.is_empty() {
            return Err(format!(
                "Motion journal error at {seq}, gaps {gaps}, {:?}",
                motion.diagnostics
            ));
        }
        let channels = motion.resolved_channels.len();
        let cancelled = motion
            .tracks
            .get("cancelled-track")
            .is_some_and(|t| t.state == TrackState::Cancelled);
        let retarget = motion.tracks.get("spring-retarget");
        if self.tracks != 0 {
            if self.tracks != channels || seq as usize != self.tracks * (self.samples.len() + 1) {
                return Err(format!("Missing T5.6 channels or commands at {seq}"));
            }
        } else {
            if channels == 0 || retarget.is_none() {
                return Err("Missing B4 channels or retarget track".into());
            }
            if self.samples.is_empty() {
                let id = draw
                    .host
                    .scene
                    .find_by_public_id("anim-node-0")
                    .ok_or("missing B4 target")?;
                let rect = draw
                    .host
                    .painted_bounds
                    .get(&id)
                    .ok_or("missing B4 bounds")?;
                let point = format!(
                    "{:.0} {:.0}",
                    rect.x + rect.width * 0.3,
                    rect.y + rect.height * 0.5
                );
                let tmp = self.path.with_extension("writing");
                fs::write(&tmp, point)
                    .and_then(|_| fs::rename(tmp, self.path.with_extension("point")))
                    .map_err(|e| e.to_string())?;
            }
        }
        let interval = self
            .previous
            .replace(draw.drawn)
            .map(|last| draw.drawn.duration_since(last).as_micros());
        self.samples.push(json!({
            "frame_seq":draw.host.frame_seq,
            "mutation_us":applied.duration_since(start).as_micros(),
            "tree_us":draw.tree_finished.duration_since(draw.tree_started).as_micros(),
            "through_paint_us":draw.drawn.duration_since(start).as_micros(),
            "paint_interval_us":interval, "seq":seq, "channels":channels, "command_gaps":gaps,
            "trace_evictions":motion.trace_stats().dropped_events,
            "interruptions":retarget.map_or(0, |t| t.interruption_count),
            "cancelled":cancelled,
            "shared_proxy":draw.view.drawn_live_proxies() == 1
                && motion.sessions.get("b4-hero").is_some_and(|s| s.status == SessionStatus::Active && s.proxy.is_some()),
            "clicks":self.clicks,
        }));
        Ok(())
    }

    fn drawn(&mut self, draw: Draw<'_>) -> Result<Option<Scene>, String> {
        for input in &draw.inputs {
            if input.event.event_type != "click"
                || input.event.point.is_none()
                || Some(input.event.target_node_id) != input.origin.find_by_public_id("anim-node-0")
            {
                return Err("Unexpected B4 click target".into());
            }
            self.clicks += 1;
        }
        if let Some((start, applied)) = self.pending.take() {
            self.record(&draw, start, applied)?;
        }
        if let Some(batch) = self.frames.next() {
            let mut scene = draw.host.scene.clone();
            let start = Instant::now();
            scene.apply_batch(&batch)?;
            self.pending = Some((start, Instant::now()));
            return Ok(Some(scene));
        }
        if self.tracks == 0
            && (!self.samples.last().is_some_and(|s| s["cancelled"] == true)
                || !self.samples.iter().any(|s| s["shared_proxy"] == true)
                || !self
                    .samples
                    .iter()
                    .any(|s| s["interruptions"].as_u64().unwrap_or(0) > 0))
        {
            return Err(format!(
                "Incomplete B4 playback: cancellation={}, shared proxy={}, interruptions={}",
                self.samples.last().is_some_and(|s| s["cancelled"] == true),
                self.samples.iter().any(|s| s["shared_proxy"] == true),
                self.samples
                    .iter()
                    .filter_map(|s| s["interruptions"].as_u64())
                    .max()
                    .unwrap_or_default()
            ));
        }
        let report = json!({"backend":"rune", "samples":self.samples});
        fs::write(&self.path, report.to_string()).map_err(|e| e.to_string())?;
        Ok(None)
    }
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err("expected SOURCE OUTPUT TRACKS".into());
    }
    let input = fs::read(&args[0]).map_err(|e| e.to_string())?;
    let batches: Vec<Vec<Value>> = serde_json::from_slice(&input).map_err(|e| e.to_string())?;
    let mut frames = batches.into_iter();
    let mut scene = Scene::default();
    scene.apply_batch(&frames.next().ok_or("missing scene setup")?)?;
    if frames.len() == 0 {
        return Err("no measured motion frames".into());
    }
    let mut replay = Replay {
        frames,
        tracks: args[2]
            .to_string_lossy()
            .parse()
            .map_err(|_| "invalid track count")?,
        path: PathBuf::from(&args[1]),
        clicks: 0,
        samples: vec![],
        previous: None,
        pending: None,
    };
    run_window(
        "Cavetto Motion Benchmark",
        (800., 720.),
        scene,
        move |draw| replay.drawn(draw),
    )
}
