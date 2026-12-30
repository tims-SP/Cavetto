//! Spec: docs/specs/rune-backend.md. Capture the real window through Tx.
//! Offscreen rendering is a separate API and never supplies window evidence.
use super::{view, RuneView};
use cavetto_scene_mutation::contract::HostEvent;
use cavetto_scene_mutation::ui_backend::{UiEventSink, UiHostState};
use cavetto_scene_mutation::Scene;
use parking_lot::{Condvar, Mutex};
use rune::{AppHandle, Env, FramePixels, Runtime};
use std::sync::{mpsc, Arc};
use std::time::Duration;

pub(super) fn window(handle: &AppHandle<RuneView>) -> Result<Vec<u8>, String> {
    let (reply, receive) = mpsc::channel();
    handle.update_if(move |_, tx| {
        tx.capture_frame(move |_: &mut RuneView, frame, _| {
            let _ = reply.send(frame.map_err(|e| format!("frame readback: {e:?}")));
        });
        false
    });
    let frame = receive
        .recv_timeout(Duration::from_secs(5))
        .map_err(|e| format!("no captured frame: {e}"))??;
    frame
        .to_png()
        .ok_or_else(|| "invalid captured frame".into())
}

pub(super) struct ReadOnly;

impl UiEventSink for ReadOnly {
    fn dispatch_events(
        &self,
        _: u64,
        _: Vec<HostEvent>,
        _: Option<mpsc::Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        Err("offscreen render has no event target".into())
    }
}

pub(super) fn render(
    scene: &Scene,
    width: u32,
    height: u32,
    scale: f32,
) -> Result<Vec<u8>, String> {
    if width == 0
        || height == 0
        || !scale.is_finite()
        || !(0.25..=8.).contains(&scale)
        || width.max(height) > 16384
        || f64::from(width) * f64::from(height) * f64::from(scale).powi(2) > 16_777_216.
    {
        return Err("invalid or excessive offscreen dimensions".into());
    }
    let host = UiHostState {
        scene: scene.clone(),
        generation: 1,
        ..Default::default()
    };
    let state = RuneView::new(
        Arc::new((Mutex::new(host), Condvar::new())),
        Arc::new(ReadOnly),
    );
    let mut runtime = Runtime::new(
        state,
        view,
        (width as f32, height as f32),
        Env::new(false, scale),
    );
    runtime.set_renderer_kind(rune::RendererKind::Cpu);
    // Only layout materializes virtual rows. Wait for their actual handles
    // here in the isolated CPU snapshot, never on the live window thread.
    // A failed decoder can release the only free slot. Allow a reservation
    // and a decode per candidate, plus the initial layout and final paint.
    let mut remaining = scene.node_count().saturating_mul(2).saturating_add(2);
    loop {
        runtime.frame(0.);
        let reserved = super::images::Images::reserve_snapshot(&runtime);
        runtime.state.images.settle_offscreen();
        if !runtime.state.images.completed() && !reserved {
            break;
        }
        remaining -= 1;
        if remaining == 0 {
            return Err("offscreen image layout did not settle".into());
        }
        runtime.update(|_, tx| tx.instant());
    }
    let pixels = runtime.capture_subtree_pixels("cavetto-surface")?;
    let (width, height) = pixels.size();
    FramePixels {
        width,
        height,
        scale,
        rgba: pixels.rgba().into(),
    }
    .to_png()
    .ok_or_else(|| "invalid offscreen frame".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn separators_have_ink_and_respect_explicit_layout_and_visibility() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["insert", 1, 2, null]),
                json!(["attr", 2, "width", 128]),
                json!(["attr", 2, "height", 60]),
                json!(["attr", 2, "padding", 8]),
                json!(["attr", 2, "background", "#ffffff"]),
                json!(["create", 3, "element", "divider", ""]),
                json!(["insert", 2, 3, null]),
                json!(["create", 4, "element", "separator", ""]),
                json!(["insert", 2, 4, null]),
                json!(["attr", 4, "hidden", true]),
                json!(["create", 5, "element", "hr", ""]),
                json!(["insert", 2, 5, null]),
                json!(["attr", 5, "width", 24]),
                json!(["attr", 5, "height", 3]),
                json!(["attr", 5, "background", "#ff0000"]),
            ])
            .unwrap();
        let host = UiHostState {
            scene,
            generation: 1,
            ..Default::default()
        };
        let state = RuneView::new(
            Arc::new((Mutex::new(host), Condvar::new())),
            Arc::new(ReadOnly),
        );
        let mut runtime = Runtime::new(state, view, (128., 60.), Env::new(false, 1.));
        runtime.set_renderer_kind(rune::RendererKind::Cpu);
        runtime.frame(0.);
        crate::frame_drawn(&runtime);
        {
            let host = runtime.state.shared.0.lock();
            let bounds = &host.painted_bounds;
            assert_eq!((bounds[&3].width, bounds[&3].height), (112., 1.));
            assert!(!bounds.contains_key(&4));
            assert_eq!((bounds[&5].width, bounds[&5].height), (24., 3.));
        }
        let pixels = runtime.capture_subtree_pixels("cavetto-surface").unwrap();
        assert_eq!(pixels.size(), (128, 60));
        let rgba = pixels.rgba();
        let rgb = |x: usize, y: usize| {
            let start = (y * 128 + x) * 4;
            &rgba[start..start + 3]
        };
        assert_eq!(rgb(7, 8), [255; 3]);
        assert_eq!(rgb(8, 8), [0x44, 0x47, 0x41]);
        assert_eq!(rgb(119, 8), [0x44, 0x47, 0x41]);
        assert_eq!(rgb(120, 8), [255; 3]);
        assert_eq!(rgb(31, 11), [255, 0, 0]);
        assert_eq!(rgb(32, 11), [255; 3]);
        assert_eq!(rgb(31, 12), [255; 3]);
    }
}
