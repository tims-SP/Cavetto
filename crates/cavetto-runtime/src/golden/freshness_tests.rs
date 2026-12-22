//! Host-contract fixtures only, not graphical or platform acceptance evidence.
use super::*;
use crate::{CoherentHostSnapshot, DebugTargetDescriptor, HostDriver};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use cavetto_scene_mutation::{contract::BoundsRect, Scene};
use parking_lot::Mutex;
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

fn scene() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[json!(["create", 1, "text", "caption", "ready"])])
        .unwrap();
    scene
}
fn pixels() -> Vec<u8> {
    visual::encode_rgba_png(&image::RgbaImage::from_pixel(
        8,
        4,
        image::Rgba([24, 0, 10, 255]),
    ))
    .unwrap()
}
struct CaptureHost {
    inner: Arc<dyn HostDriver>,
    scene: Mutex<Scene>,
    mode: usize,
    session_id: String,
    generation_id: String,
    captures: AtomicUsize,
}
impl CaptureHost {
    fn frame_sequence(&self) -> u64 {
        match self.mode {
            6 => 1 + self.captures.load(Ordering::SeqCst) as u64,
            7 if self.captures.load(Ordering::SeqCst) > 0 => 0,
            _ => 1,
        }
    }
}
impl HostDriver for CaptureHost {
    fn snapshot_scene(&self) -> Scene {
        self.scene.lock().clone()
    }
    fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
        BTreeMap::new()
    }
    fn focused_node(&self) -> Option<u64> {
        None
    }
    fn frame_id(&self) -> Option<String> {
        Some(format!("frame-{}", self.frame_sequence()))
    }
    fn target_descriptor(&self) -> DebugTargetDescriptor {
        let mut target = self.inner.target_descriptor();
        target.session_id = self.session_id.clone();
        target.generation_id = self.generation_id.clone();
        if self.mode == 4 && self.captures.load(Ordering::SeqCst) > 0 {
            target.generation_id = "replaced".into();
        }
        target
    }
    fn coherent_observation(&self) -> CoherentHostSnapshot {
        let logical = self.snapshot_scene();
        let rendered = match self.mode {
            1 => Scene::default(),
            5 => scene(),
            _ => logical.clone(),
        };
        CoherentHostSnapshot {
            logical_scene_revision: logical.revision(),
            rendered_scene_revision: rendered.revision(),
            logical_scene: logical,
            rendered_scene: rendered,
            bounds: BTreeMap::new(),
            focused_node: None,
            window_id: if self.mode == 8 && self.captures.load(Ordering::SeqCst) > 0 {
                "replacement-window".into()
            } else {
                "fixture-window".into()
            },
            frame_seq: self.frame_sequence(),
            frame_id: self.frame_id(),
            bounds_consistent: self.mode != 2,
        }
    }
    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        self.capture_render_png(None, None, None)
    }
    fn capture_render_png(
        &self,
        _: Option<u32>,
        _: Option<u32>,
        _: Option<f32>,
    ) -> Result<Vec<u8>, String> {
        self.captures.fetch_add(1, Ordering::SeqCst);
        if self.mode == 3 {
            *self.scene.lock() = scene();
        }
        Ok(pixels())
    }
    fn trigger_hot_reload(&self) -> Result<u64, String> {
        self.inner.trigger_hot_reload()
    }
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        self.inner.trigger_debugger_pause()
    }
    fn step_or_continue_debugger(&self, action: &str) -> Result<(), String> {
        self.inner.step_or_continue_debugger(action)
    }
}
fn fixture(mode: usize) -> (tempfile::TempDir, Arc<CavettoRuntime>, Arc<CaptureHost>) {
    let (dir, original) = crate::tests::make_runtime(false);
    let session = original.session_snapshot();
    let host = Arc::new(CaptureHost {
        inner: original.host.clone(),
        scene: Mutex::new(scene()),
        mode,
        session_id: session.session_id.clone(),
        generation_id: session.generation_id.clone(),
        captures: AtomicUsize::new(0),
    });
    let runtime = CavettoRuntime::new(
        original.session_snapshot(),
        original.evidence.clone(),
        original.permissions.clone(),
        original.network.clone(),
        original.capability_backend.clone(),
        host.clone(),
    );
    (dir, runtime, host)
}
fn request(runtime: &CavettoRuntime, method: &str, epoch: Option<u64>, params: Value) -> Value {
    runtime.handle_request(RuntimeRequest {
        request_id: String::new(),
        method: method.into(),
        principal_id: "golden-freshness-fixture".into(),
        lease_epoch: epoch,
        params,
    })
}
#[test]
fn stale_or_unproven_rendered_scene_cannot_match_identical_pixels() {
    for mode in [1, 2, 5] {
        let (_dir, rt, host) = fixture(mode);
        let result = request(
            &rt,
            "golden.diff",
            None,
            json!({"expectedPngBase64":STANDARD.encode(pixels())}),
        );
        assert_eq!(result["error"]["code"], "FRAME_NOT_READY", "{result}");
        assert_eq!(host.captures.load(Ordering::SeqCst), 0);
    }
}
#[test]
fn equal_revision_from_another_producer_or_generation_is_not_a_capture_match() {
    for (mode, code) in [(3, "FRAME_CHANGED"), (4, "FRAME_NOT_READY")] {
        let (_dir, rt, host) = fixture(mode);
        let result = request(
            &rt,
            "golden.diff",
            None,
            json!({"expectedPngBase64":STANDARD.encode(pixels())}),
        );
        assert_eq!(result["error"]["code"], code, "{result}");
        assert_eq!(host.captures.load(Ordering::SeqCst), 1);
    }
}
#[test]
fn coherent_render_and_explicit_imported_pixels_keep_their_distinct_paths() {
    let (_dir, rt, host) = fixture(0);
    let expected = STANDARD.encode(pixels());
    let captured = request(
        &rt,
        "golden.diff",
        None,
        json!({"expectedPngBase64":expected}),
    );
    assert_eq!(captured["ok"], true, "{captured}");
    assert_eq!(captured["data"]["outcome"]["matched"], true);
    assert_eq!(host.captures.load(Ordering::SeqCst), 1);
    let (_dir, rt, host) = fixture(1);
    let imported = request(
        &rt,
        "golden.diff",
        None,
        json!({"expectedPngBase64":expected,"actualPngBase64":expected}),
    );
    assert_eq!(imported["ok"], true, "{imported}");
    assert_eq!(imported["data"]["captureSource"], "provided_png");
    assert_eq!(host.captures.load(Ordering::SeqCst), 0);
}
#[test]
fn repaint_of_the_same_snapshot_is_allowed_but_frame_rollback_or_window_change_is_not() {
    let (_dir, rt, host) = fixture(6);
    let result = request(
        &rt,
        "golden.diff",
        None,
        json!({"expectedPngBase64":STANDARD.encode(pixels())}),
    );
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["data"]["outcome"]["matched"], true);
    assert_eq!(host.captures.load(Ordering::SeqCst), 1);
    for mode in [7, 8] {
        let (_dir, rt, host) = fixture(mode);
        let result = request(
            &rt,
            "golden.diff",
            None,
            json!({"expectedPngBase64":STANDARD.encode(pixels())}),
        );
        assert_eq!(result["error"]["code"], "FRAME_CHANGED", "{result}");
        assert_eq!(host.captures.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn a_fresh_coherent_frame_still_reports_a_real_pixel_difference() {
    let (_dir, rt, host) = fixture(0);
    let expected = visual::encode_rgba_png(&image::RgbaImage::from_pixel(
        8,
        4,
        image::Rgba([25, 0, 10, 255]),
    ))
    .unwrap();
    let result = request(
        &rt,
        "golden.diff",
        None,
        json!({"expectedPngBase64":STANDARD.encode(expected)}),
    );
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["data"]["outcome"]["matched"], false, "{result}");
    assert_eq!(host.captures.load(Ordering::SeqCst), 1);
}

#[test]
fn stale_update_and_compare_preserve_reviewed_manifest_and_baseline() {
    for method in ["golden.compare", "golden.update"] {
        let (_dir, rt, host) = fixture(1);
        let epoch = request(
            &rt,
            "session.lease.acquire",
            None,
            json!({"role":"controller"}),
        )["data"]["lease_epoch"]
            .as_u64();
        let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let manifest = dir.path().join("manifest.json");
        let baseline = dir.path().join("current.png");
        let raw =
            json!({"schema":"cavetto.golden.manifest.v1","suite_id":"freshness","locale":"en",
            "profile":{"os":std::env::consts::OS,"width":8,"height":4,"scale_factor":1.0},
            "entries":[{"name":"frame","png_file":"current.png"}]})
            .to_string();
        std::fs::write(&manifest, &raw).unwrap();
        std::fs::write(&baseline, pixels()).unwrap();
        let result = request(
            &rt,
            method,
            epoch,
            json!({"manifestPath":manifest,"entryName":"frame"}),
        );
        assert_eq!(result["error"]["code"], "FRAME_NOT_READY", "{result}");
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), raw);
        assert_eq!(std::fs::read(&baseline).unwrap(), pixels());
        assert_eq!(host.captures.load(Ordering::SeqCst), 0);
    }
}
