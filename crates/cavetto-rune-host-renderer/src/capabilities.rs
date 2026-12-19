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
