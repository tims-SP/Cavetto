//! Spec: docs/specs/rune-backend.md and docs/specs/motion.md (CON-MOTION-ENGINE).
//! The adapter declares exactly the Motion channels it can map to Rune.
//! These flags describe implemented mappings. GPU and presentation evidence
//! come separately from the actual window or browser.
use cavetto_motion::RendererCapabilities;

pub(super) fn renderer() -> RendererCapabilities {
    RendererCapabilities {
        renderer_id: "rune".into(),
        supports_compositor_layers: true,
        supports_subtree_transform_2d: true,
        supports_content_blur: true,
        supports_backdrop_blur: true,
        supports_linear_gradient: true,
        supports_box_shadow: true,
        // Capturing shared layout does not by itself draw a shared proxy.
        ..RendererCapabilities::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_motion::{CapabilityStatus, MotionPropertyChannel as Channel};

    #[test]
    fn reports_only_channels_consumed_by_the_adapter() {
        let caps = renderer();
        assert_eq!(caps.renderer_id, "rune");
        assert!(caps.supports_compositor_layers);
        for channel in [
            Channel::Transform2D,
            Channel::ContentBlur,
            Channel::BackdropBlur,
            Channel::LinearGradient,
            Channel::BoxShadow,
        ] {
            assert_eq!(
                caps.check_channel(channel, None),
                CapabilityStatus::Supported
            );
        }
        for channel in [
            Channel::Transform3D,
            Channel::PathProgress,
            Channel::ClipRect,
            Channel::NumericValue,
            Channel::ScrollOffset,
            Channel::ZIndex,
        ] {
            assert!(matches!(
                caps.check_channel(channel, None),
                CapabilityStatus::Unsupported { reason } if reason.contains("rune")
            ));
        }
        assert!(!caps.supports_bounds_flip);
        assert!(!caps.supports_live_proxy);
        assert!(!caps.supports_resource_proxy);
        assert!(!caps.supports_snapshot_proxy);
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod paths {
    use crate::RuneView;
    use cavetto_scene_mutation::{
        contract::HostEvent,
        ui_backend::{UiEventSink, UiHostState},
        Scene,
    };
    use parking_lot::{Condvar, Mutex};
    use rune::{Env, RendererKind, Runtime};
    use serde_json::json;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::Sender,
        Arc,
    };

    #[derive(Default)]
    struct Clicks(AtomicUsize);
    impl UiEventSink for Clicks {
        fn dispatch_events(
            &self,
            _: u64,
            events: Vec<HostEvent>,
            _: Option<Sender<Result<(), String>>>,
        ) -> Result<(), String> {
            self.0.fetch_add(
                events.iter().filter(|e| e.event_type == "click").count(),
                Ordering::Relaxed,
            );
            Ok(())
        }
    }

    #[test]
    fn cpu_hit_area_matches_drawn_button_and_handover_restores_requested_style() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["attr", 2, "width", 112]),
                json!(["attr", 2, "height", 32]),
                json!(["attr", 2, "background", "#DF0000"]),
                json!(["attr", 2, "transform2d", {"rotateDeg": 48}]),
                json!(["attr", 2, "contentBlur", 5]),
                json!(["event", 2, "click", true]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let host = UiHostState {
            scene,
            generation: 2,
            ..Default::default()
        };
        let clicks = Arc::new(Clicks::default());
        let view = RuneView::new(Arc::new((Mutex::new(host), Condvar::new())), clicks.clone());
        let mut rt = Runtime::new(view, crate::view, (170., 160.), Env::new(false, 1.));
        rt.set_renderer_kind(RendererKind::Cpu);
        rt.frame(0.);
        let path = rt.state.render_path();
        assert_eq!(path["renderer"], "cpu");
        assert_eq!(path["adapted_transforms"], 1);
        assert_eq!(path["omitted_content_blurs"], 1);
        let pixels = rt
            .capture_subtree_pixels("cavetto-surface")
            .expect("CPU capture");
        let (w, _) = pixels.size();
        let index = 4 * (10 * w as usize + 8);
        let pixel = &pixels.rgba()[index..index + 4];
        assert!(
            pixel[0] >= 215 && pixel[1] <= 3 && pixel[2] <= 3,
            "{pixel:?}"
        );
        rt.pointer_down(8., 10.);
        rt.pointer_up(8., 10.);
        rt.frame(0.);
        assert_eq!(clicks.0.load(Ordering::SeqCst), 1);
        // This exercises view invalidation. It is not a physical GPU test.
        rt.set_renderer_kind(RendererKind::Gpu);
        rt.frame(0.);
        let path = rt.state.render_path();
        assert_eq!(path["renderer"], "gpu");
        assert_eq!(path["adapted_transforms"], 0);
        assert_eq!(path["omitted_content_blurs"], 0);
        // Rune animates the appearance of layer filters at a renderer
        // handover. Let the public frame clock reach the requested sigma.
        for _ in 0..60 {
            rt.frame(1. / 60.);
        }
        let el = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("cvt-2-2"))
            .unwrap();
        assert_eq!(el.blur, 5.);
    }
}
