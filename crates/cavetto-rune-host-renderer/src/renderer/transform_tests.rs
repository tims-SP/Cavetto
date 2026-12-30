//! Spec: docs/specs/rune-backend.md. Shared projection samples must agree with paint.
use super::rotation_components;

#[test]
fn pixel_origin_compensation_keeps_exact_quarter_turn_axes() {
    for (angle, expected) in [
        (0., (0., 1.)),
        (90., (1., 0.)),
        (180., (0., -1.)),
        (270., (-1., 0.)),
    ] {
        assert_eq!(rotation_components(angle), expected);
        assert_eq!(rotation_components((angle - 360.) % 360.), expected);
    }
    let (sin, _) = rotation_components(180.);
    assert_eq!(sin * 16_777_216., 0.);
    let near = f32::from_bits(90_f32.to_bits() - 1);
    assert_eq!(rotation_components(near), near.to_radians().sin_cos());
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn shared_projection_observes_collapsed_ancestors_and_endpoints() {
    use super::{project, Color, RuneView, Type};
    use cavetto_scene_mutation::ui_backend::UiHostState;
    use parking_lot::{Condvar, Mutex};
    use serde_json::json;
    use std::sync::Arc;

    let font = Type {
        size: 14.,
        weight: 400.,
        color: Color::srgb(0x171717),
    };
    for id in [2, 3] {
        for (spec, visible) in [
            (json!({"rotateDeg":90}), true),
            (json!({"scaleX":0}), false),
            (json!({"skewXDeg":30,"skewYDeg":60}), false),
            (
                json!({"rotateDeg":180,"origin":{"x":3.0e38,"y":0,"unit":"px"}}),
                false,
            ),
        ] {
            let mut host = UiHostState::default();
            host.scene
                .apply_batch(&[
                    json!(["create", 1, "fragment", "", ""]),
                    json!(["create", 2, "element", "column", ""]),
                    json!(["create", 3, "element", "label", ""]),
                    json!(["attr", 3, "text", "Source"]),
                    json!(["attr", id, "transform2d", spec]),
                    json!(["insert", 1, 2, null]),
                    json!(["insert", 2, 3, null]),
                ])
                .unwrap();
            let shared = Arc::new((Mutex::new(host), Condvar::new()));
            let view = RuneView::new(shared, Arc::new(crate::capture::ReadOnly));
            assert_eq!(project(&view, 3, font).is_some(), visible, "{id}: {spec}");
            assert_eq!(view.adapted_transforms.get(), 0);
        }
    }
}
