//! DT4.4–DT4.9, DT5.5–DT5.8, R5: Deep UI Inspector, Read-Only Hit-Test Inspection,
//! Annotated Overlay Capture, Unified Diagnostics Projection, Perf Snapshot/Diff,
//! and Bounded Flight Recorder (keeping T4 GPU present metrics strictly null).

use crate::sourcemap::SourceLookupRegistry;
use cavetto_evidence_store::{monotonic_ns_now, EvidenceStoreBackend};
use cavetto_scene_mutation::contract::{extract_public_id, parse_focus_props, BoundsRect};
use cavetto_scene_mutation::Scene;
use image::{Rgba, RgbaImage};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::io::Cursor;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerfInstrumentationLevel {
    Off,
    Lightweight,
    Deep,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerfSnapshotRecord {
    pub snapshot_id: String,
    pub captured_monotonic_ns: u64,
    pub instrumentation_level: PerfInstrumentationLevel,
    pub scene_revision: u64,
    pub node_count: usize,
    pub bounds_count: usize,
    pub listener_count: usize,
    pub active_overlay_count: usize,
    pub p50_step_ms: f64,
    pub p95_step_ms: f64,
    pub p99_step_ms: f64,
    pub instrumentation_overhead_ms: f64,
    pub render_stats: Value,
    /// Agents §2 non-negotiable invariant: T4 metrics MUST remain strictly null unless physically measured.
    pub t4_gpu_present_latency_ms: Option<f64>,
    pub gpu_present_latency_ms: Option<f64>,
    pub end_to_end_latency_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlightRecordEntry {
    pub seq: u64,
    pub monotonic_ns: u64,
    pub level: String,
    pub category: String,
    pub summary: String,
    pub data: Value,
}

struct PerfAndFlightInner {
    snapshots: BTreeMap<String, PerfSnapshotRecord>,
    recording_active: bool,
    recording_started_ns: u64,
    recording_samples_ms: Vec<f64>,
    instrumentation: PerfInstrumentationLevel,
    flight_capacity: usize,
    flight_seq: u64,
    flight_dropped: u64,
    flight_ring: VecDeque<FlightRecordEntry>,
}

pub struct DiagnosticsAndPerfEngine {
    inner: Mutex<PerfAndFlightInner>,
}

impl Default for DiagnosticsAndPerfEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DiagnosticsAndPerfEngine {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(PerfAndFlightInner {
                snapshots: BTreeMap::new(),
                recording_active: false,
                recording_started_ns: 0,
                recording_samples_ms: Vec::new(),
                instrumentation: PerfInstrumentationLevel::Lightweight,
                flight_capacity: 256,
                flight_seq: 0,
                flight_dropped: 0,
                flight_ring: VecDeque::with_capacity(256),
            }),
        }
    }

    pub fn push_flight(&self, level: &str, category: &str, summary: &str, data: Value) {
        let mut g = self.inner.lock();
        if g.flight_capacity == 0 {
            g.flight_dropped += 1;
            return;
        }
        g.flight_seq += 1;
        let seq = g.flight_seq;
        while g.flight_ring.len() >= g.flight_capacity {
            g.flight_ring.pop_front();
            g.flight_dropped += 1;
        }
        g.flight_ring.push_back(FlightRecordEntry {
            seq,
            monotonic_ns: monotonic_ns_now(),
            level: level.to_string(),
            category: category.to_string(),
            summary: summary.to_string(),
            data,
        });
    }

    pub fn configure_flight(&self, capacity: Option<usize>, clear: bool) -> Value {
        let mut g = self.inner.lock();
        if let Some(cap) = capacity {
            g.flight_capacity = cap.clamp(16, 16_384);
            while g.flight_ring.len() > g.flight_capacity {
                g.flight_ring.pop_front();
                g.flight_dropped += 1;
            }
        }
        if clear {
            g.flight_ring.clear();
            g.flight_dropped = 0;
        }
        json!({
            "capacity": g.flight_capacity,
            "buffered": g.flight_ring.len(),
            "dropped": g.flight_dropped,
            "lastSeq": g.flight_seq,
        })
    }

    pub fn flight_status(&self) -> Value {
        let g = self.inner.lock();
        json!({
            "capacity": g.flight_capacity,
            "buffered": g.flight_ring.len(),
            "dropped": g.flight_dropped,
            "lastSeq": g.flight_seq,
        })
    }

    pub fn dump_flight(
        &self,
        evidence: &Arc<dyn EvidenceStoreBackend>,
        session_id: &str,
        generation_id: &str,
        op_id: &str,
    ) -> Result<Value, String> {
        let (entries, dropped, capacity) = {
            let g = self.inner.lock();
            (
                g.flight_ring.iter().cloned().collect::<Vec<_>>(),
                g.flight_dropped,
                g.flight_capacity,
            )
        };
        let payload = json!({
            "schema": "cavetto.flight_recorder.v1",
            "session_id": session_id,
            "generation_id": generation_id,
            "capacity": capacity,
            "count": entries.len(),
            "dropped": dropped,
            "entries": entries,
        });
        let raw = serde_json::to_vec_pretty(&payload).unwrap_or_default();
        let art = evidence.write_artifact(
            "flight_recorder_dump",
            "application/json",
            &raw,
            Some(session_id),
            Some(generation_id),
            Some(op_id),
        )?;
        Ok(json!({
            "artifact": art,
            "count": payload["count"],
            "dropped": dropped,
            "capacity": capacity,
        }))
    }

    pub fn record_step_sample(&self, duration_ms: f64) {
        let mut g = self.inner.lock();
        if g.recording_active && duration_ms.is_finite() && duration_ms >= 0.0 {
            g.recording_samples_ms.push(duration_ms);
        }
    }

    pub fn start_perf_recording(&self, level: Option<PerfInstrumentationLevel>) -> Value {
        let mut g = self.inner.lock();
        if let Some(l) = level {
            g.instrumentation = l;
        }
        g.recording_active = true;
        g.recording_started_ns = monotonic_ns_now();
        g.recording_samples_ms.clear();
        json!({
            "recording": true,
            "startedMonotonicNs": g.recording_started_ns,
            "instrumentationLevel": g.instrumentation,
        })
    }

    pub fn capture_perf_snapshot(
        &self,
        scene: &Scene,
        bounds: &BTreeMap<u64, BoundsRect>,
        render_stats: Value,
        extra_samples_ms: &[f64],
    ) -> PerfSnapshotRecord {
        let t0 = std::time::Instant::now();
        let listener_count: usize = scene.nodes().values().map(|n| n.listeners.len()).sum();
        let overlay_count = scene
            .nodes()
            .values()
            .filter(|n| n.attrs.get("overlayIntent").is_some() || n.name == "overlay")
            .count();

        let mut g = self.inner.lock();
        let mut samples = g.recording_samples_ms.clone();
        samples.extend_from_slice(extra_samples_ms);
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let pct = |p: f64| -> f64 {
            if samples.is_empty() {
                return 0.0;
            }
            let idx = ((samples.len() as f64 - 1.0) * p).round() as usize;
            samples[idx.min(samples.len() - 1)]
        };

        let snap = PerfSnapshotRecord {
            snapshot_id: format!("perf-{}", Uuid::new_v4()),
            captured_monotonic_ns: monotonic_ns_now(),
            instrumentation_level: g.instrumentation,
            scene_revision: scene.revision(),
            node_count: scene.nodes().len(),
            bounds_count: bounds.len(),
            listener_count,
            active_overlay_count: overlay_count,
            p50_step_ms: pct(0.50),
            p95_step_ms: pct(0.95),
            p99_step_ms: pct(0.99),
            instrumentation_overhead_ms: t0.elapsed().as_secs_f64() * 1000.0,
            render_stats,
            t4_gpu_present_latency_ms: None,
            gpu_present_latency_ms: None,
            end_to_end_latency_ms: None,
        };
        g.snapshots.insert(snap.snapshot_id.clone(), snap.clone());
        snap
    }

    pub fn stop_perf_recording(
        &self,
        scene: &Scene,
        bounds: &BTreeMap<u64, BoundsRect>,
        render_stats: Value,
    ) -> PerfSnapshotRecord {
        let snap = self.capture_perf_snapshot(scene, bounds, render_stats, &[]);
        let mut g = self.inner.lock();
        g.recording_active = false;
        snap
    }

    pub fn diff_snapshots(&self, baseline_id: &str, current_id: &str) -> Result<Value, String> {
        let g = self.inner.lock();
        let b = g
            .snapshots
            .get(baseline_id)
            .ok_or_else(|| format!("NOT_FOUND: baseline perf snapshot '{baseline_id}'"))?;
        let c = g
            .snapshots
            .get(current_id)
            .ok_or_else(|| format!("NOT_FOUND: current perf snapshot '{current_id}'"))?;
        Ok(json!({
            "baselineId": baseline_id,
            "currentId": current_id,
            "deltaNodes": (c.node_count as isize) - (b.node_count as isize),
            "deltaListeners": (c.listener_count as isize) - (b.listener_count as isize),
            "deltaOverlays": (c.active_overlay_count as isize) - (b.active_overlay_count as isize),
            "deltaP50Ms": c.p50_step_ms - b.p50_step_ms,
            "deltaP95Ms": c.p95_step_ms - b.p95_step_ms,
            "deltaP99Ms": c.p99_step_ms - b.p99_step_ms,
            "t4_gpu_present_latency_ms": Value::Null,
        }))
    }
}

#[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
pub fn inspect_node_detail(
    scene: &Scene,
    bounds: &BTreeMap<u64, BoundsRect>,
    focused_node: Option<u64>,
    motion_snapshot: Option<&Value>,
    sources: &SourceLookupRegistry,
    active_code_revision: &str,
    node_id: Option<u64>,
    public_id: Option<&str>,
) -> Result<Value, String> {
    let target_id = if let Some(nid) = node_id {
        if scene.node(nid).is_none() {
            return Err(format!("NODE_NOT_FOUND: id={nid}"));
        }
        nid
    } else if let Some(pid) = public_id {
        scene
            .nodes()
            .iter()
            .find_map(|(&id, n)| {
                if extract_public_id(&n.attrs).as_deref() == Some(pid) {
                    Some(id)
                } else {
                    None
                }
            })
            .ok_or_else(|| format!("NODE_NOT_FOUND: publicId='{pid}'"))?
    } else {
        return Err("INVALID_ARGUMENT: requires nodeId or publicId".into());
    };

    let node = scene.node(target_id).unwrap();
    let mut diags = Vec::new();
    let (layout, visual, _overlay, _render_meta) =
        scene.parse_node_layout(node, &mut diags);
    let focus = parse_focus_props(&node.attrs);

    let mut ancestors = Vec::new();
    let mut cur = node.parent;
    while let Some(pid) = cur {
        if let Some(pnode) = scene.node(pid) {
            ancestors.push(json!({
                "nodeId": pid,
                "publicId": extract_public_id(&pnode.attrs),
                "tag": pnode.name,
            }));
            cur = pnode.parent;
        } else {
            break;
        }
    }

    let box_bounds = bounds.get(&target_id).cloned();
    let pad_px = layout.padding.unwrap_or([0.0; 4]);
    let border_w = visual.border_width.unwrap_or(0.0);
    let content_rect = box_bounds.as_ref().map(|b| {
        json!({
            "x": b.x + border_w + pad_px[3],
            "y": b.y + border_w + pad_px[0],
            "width": (b.width - 2.0 * border_w - pad_px[1] - pad_px[3]).max(0.0),
            "height": (b.height - 2.0 * border_w - pad_px[0] - pad_px[2]).max(0.0),
        })
    });

    let src_info = sources.lookup_by_node(active_code_revision, scene, bounds, Some(target_id), None);

    Ok(json!({
        "identity": {
            "nodeId": target_id,
            "publicId": extract_public_id(&node.attrs),
            "tag": node.name,
            "kind": format!("{:?}", node.kind),
            "data": node.data,
            "ancestors": ancestors,
        },
        "boxModel": {
            "bounds": box_bounds,
            "paddingPx": pad_px,
            "borderWidth": border_w,
            "contentRect": content_rect,
            "overflow": layout.overflow.map(|o| format!("{o:?}")),
            "clip": layout.clip,
            "boundsAvailable": box_bounds.is_some(),
        },
        "styles": {
            "source": "declared_scene_attrs",
            "attrs": node.attrs,
            "opacity": visual.opacity,
            "motionSnapshot": motion_snapshot,
        },
        "stateFlags": {
            "focused": focused_node == Some(target_id),
            "tabIndex": focus.tab_index,
            "focusable": focus.focusable,
            "focusScope": focus.focus_scope,
            "disabled": node.attrs.get("disabled").and_then(Value::as_bool).unwrap_or(false),
            "listeners": node.listeners.keys().collect::<Vec<_>>(),
        },
        "source": src_info,
        "diagnostics": diags,
    }))
}

pub fn inspect_hit_test(
    scene: &Scene,
    bounds: &BTreeMap<u64, BoundsRect>,
    x: f32,
    y: f32,
    expected_target_id: Option<&str>,
) -> Value {
    let mut hits: Vec<(u64, Option<String>, &str, &BoundsRect, f32)> = scene
        .nodes()
        .iter()
        .filter_map(|(&id, node)| {
            let b = bounds.get(&id)?;
            // The observation map includes collapsed motion tracks for layout inspection.
            // Inclusive edge tests must not turn them into hit candidates.
            if b.width <= 0. || b.height <= 0. {
                return None;
            }
            if x >= b.x && x <= b.x + b.width && y >= b.y && y <= b.y + b.height {
                let area = b.width * b.height;
                Some((id, extract_public_id(&node.attrs), node.name.as_str(), b, area))
            } else {
                None
            }
        })
        .collect();

    // Smallest/deepest candidate first, higher nodeId tiebreaker for later DOM/paint order
    hits.sort_by(|a, b| {
        a.4.partial_cmp(&b.4)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.0.cmp(&a.0))
    });

    let candidates: Vec<Value> = hits
        .iter()
        .enumerate()
        .map(|(rank, (id, pid, tag, b, _))| {
            let n = scene.node(*id);
            json!({
                "rank": rank,
                "nodeId": id,
                "publicId": pid,
                "tag": tag,
                "bounds": b,
                "listeners": n.map(|nn| nn.listeners.keys().collect::<Vec<_>>()),
            })
        })
        .collect();

    let top_match = candidates.first().cloned();
    let expected_matched = match (expected_target_id, top_match.as_ref()) {
        (Some(exp), Some(top)) => top.get("publicId").and_then(Value::as_str) == Some(exp),
        (Some(_), None) => false,
        (None, _) => true,
    };

    json!({
        "point": [x, y],
        "readOnly": true,
        "eventsDispatched": false,
        "topCandidate": top_match,
        "candidates": candidates,
        "expectedTargetId": expected_target_id,
        "expectedMatched": expected_matched,
    })
}

fn draw_rect_outline(img: &mut RgbaImage, b: &BoundsRect, color: Rgba<u8>) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let x0 = (b.x.round() as i32).clamp(0, w.saturating_sub(1));
    let y0 = (b.y.round() as i32).clamp(0, h.saturating_sub(1));
    let x1 = ((b.x + b.width).round() as i32).clamp(0, w.saturating_sub(1));
    let y1 = ((b.y + b.height).round() as i32).clamp(0, h.saturating_sub(1));
    for x in x0..=x1 {
        img.put_pixel(x as u32, y0 as u32, color);
        img.put_pixel(x as u32, y1 as u32, color);
    }
    for y in y0..=y1 {
        img.put_pixel(x0 as u32, y as u32, color);
        img.put_pixel(x1 as u32, y as u32, color);
    }
}

pub fn annotate_png_overlay(
    raw_png: &[u8],
    scene: &Scene,
    bounds: &BTreeMap<u64, BoundsRect>,
    highlight_public_id: Option<&str>,
    point: Option<(f32, f32)>,
) -> Result<Vec<u8>, String> {
    let mut img = image::load_from_memory(raw_png)
        .map_err(|e| format!("decode raw PNG for annotation: {e}"))?
        .to_rgba8();

    let mut box_count = 0usize;
    for (nid, b) in bounds {
        if b.width <= 0.0 || b.height <= 0.0 {
            continue;
        }
        let is_hl = highlight_public_id
            .and_then(|hp| {
                scene
                    .node(*nid)
                    .and_then(|n| extract_public_id(&n.attrs))
                    .map(|p| p == hp)
            })
            .unwrap_or(false);
        let color = if is_hl {
            Rgba([0, 255, 255, 255])
        } else {
            Rgba([60, 220, 90, 255])
        };
        draw_rect_outline(&mut img, b, color);
        box_count += 1;
        if box_count > 500 {
            break;
        }
    }

    if let Some((px, py)) = point {
        let w = img.width() as i32;
        let h = img.height() as i32;
        let cx = px.round() as i32;
        let cy = py.round() as i32;
        for d in -6..=6 {
            if cx + d >= 0 && cx + d < w && cy >= 0 && cy < h {
                img.put_pixel((cx + d) as u32, cy as u32, Rgba([255, 32, 64, 255]));
            }
            if cx >= 0 && cx < w && cy + d >= 0 && cy + d < h {
                img.put_pixel(cx as u32, (cy + d) as u32, Rgba([255, 32, 64, 255]));
            }
        }
    }

    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| format!("encode annotated PNG: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visual::encode_rgba_png;

    #[test]
    fn inspector_reports_selection_on_the_owner_and_preserves_anonymous_text() {
        let mut scene = Scene::default();
        scene.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "label", ""]),
            json!(["attr", 2, "id", "pages"]),
            json!(["attr", 2, "selectable", true]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "text", "", "Pages: "]),
            json!(["insert", 2, 3, null]),
            json!(["create", 4, "text", "", "9"]),
            json!(["insert", 2, 4, null]),
        ]).unwrap();
        let bounds = BTreeMap::from([(2, BoundsRect {
            x: 10., y: 30., width: 160., height: 28.,
            coordinate_space: "window_logical".into(), scale_factor: Some(1.),
        })]);
        let sources = SourceLookupRegistry::new();
        let inspect = |scene: &Scene, id| {
            inspect_node_detail(scene, &bounds, None, None, &sources, "rev-2", Some(id), None).unwrap()
        };
        let label = inspect(&scene, 2);
        assert_eq!(label["styles"]["attrs"]["selectable"], true);
        assert_eq!(label["boxModel"]["bounds"]["width"], 160.);
        assert_eq!(label["diagnostics"], json!([]));
        let fragment = inspect(&scene, 3);
        assert_eq!(fragment["identity"]["data"], "Pages: ");
        assert_eq!(fragment["boxModel"]["boundsAvailable"], false);
        scene.apply_batch(&[json!(["attr", 4, "id", "explicit-fragment"])]).unwrap();
        assert_eq!(inspect(&scene, 2)["diagnostics"][0]["code"], "unsupported_property");
    }

    #[test]
    fn inspector_excludes_collapsed_nodes_over_a_visible_button() {
        let mut scene = Scene::default();
        scene.apply_batch(&[
            json!(["create", 1, "element", "button", ""]),
            json!(["create", 2, "element", "view", ""]),
            json!(["create", 3, "element", "view", ""]),
        ]).unwrap();
        let rect = BoundsRect {
            x: 4., y: 3., width: 16., height: 8.,
            coordinate_space: "window_logical".into(), scale_factor: Some(1.),
        };
        let bounds = BTreeMap::from([
            (1, rect.clone()),
            (2, BoundsRect { width: 0., ..rect.clone() }),
            (3, BoundsRect { height: 0., ..rect }),
        ]);
        let hit = inspect_hit_test(&scene, &bounds, 4., 3., None);
        assert_eq!(hit["candidates"].as_array().unwrap().len(), 1);
        assert_eq!(hit["topCandidate"]["nodeId"], 1);
    }

    #[test]
    fn inspector_hit_test_annotated_capture_and_t4_null_perf() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "view", ""]),
                json!(["attr", 2, "padding", 12]),
                json!(["attr", 2, "background", "#1b1c1a"]),
                json!(["create", 3, "element", "button", ""]),
                json!(["attr", 3, "id", "save-btn"]),
                json!(["event", 3, "click", true]),
                json!(["insert", 2, 3, null]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let mut bounds = BTreeMap::new();
        bounds.insert(2, BoundsRect { x: 0.0, y: 0.0, width: 320.0, height: 160.0, coordinate_space: "window_logical".into(), scale_factor: Some(1.0) });
        bounds.insert(3, BoundsRect { x: 20.0, y: 20.0, width: 120.0, height: 40.0, coordinate_space: "window_logical".into(), scale_factor: Some(1.0) });

        let sources = SourceLookupRegistry::new();
        let detail = inspect_node_detail(&scene, &bounds, Some(3), None, &sources, "rev-1", None, Some("save-btn")).unwrap();
        assert_eq!(detail["identity"]["nodeId"], 3);
        assert_eq!(detail["stateFlags"]["focused"], true);
        assert_eq!(detail["boxModel"]["boundsAvailable"], true);

        let hit = inspect_hit_test(&scene, &bounds, 50.0, 35.0, Some("save-btn"));
        assert_eq!(hit["eventsDispatched"], false);
        assert_eq!(hit["expectedMatched"], true);
        assert_eq!(hit["topCandidate"]["nodeId"], 3);

        let blank = encode_rgba_png(&RgbaImage::from_pixel(64, 64, Rgba([10, 10, 10, 255]))).unwrap();
        let ann = annotate_png_overlay(&blank, &scene, &bounds, Some("save-btn"), Some((30.0, 30.0))).unwrap();
        let dec = image::load_from_memory(&ann).unwrap().to_rgba8();
        assert_eq!(dec.get_pixel(30, 30).0, [255, 32, 64, 255]);

        let eng = DiagnosticsAndPerfEngine::new();
        eng.start_perf_recording(Some(PerfInstrumentationLevel::Lightweight));
        eng.record_step_sample(4.0);
        eng.record_step_sample(8.0);
        let s1 = eng.stop_perf_recording(&scene, &bounds, json!({}));
        assert_eq!(s1.t4_gpu_present_latency_ms, None);
        assert_eq!(s1.gpu_present_latency_ms, None);
        assert_eq!(s1.end_to_end_latency_ms, None);
        assert_eq!(s1.listener_count, 1);
    }
}
