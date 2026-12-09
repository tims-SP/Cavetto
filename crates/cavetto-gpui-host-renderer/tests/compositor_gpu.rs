#![cfg(target_os = "linux")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use cavetto_gpui_host_renderer::{EventDispatcherFn, HostStateTable, render_scene_tree};
use cavetto_scene_mutation::Scene as CavettoScene;
use cavetto_scene_mutation::contract::HostEvent;
use gpui::{
    BorderStyle, Bounds, CompositorBlendMode, CompositorBlurAlgorithm, CompositorLayer,
    ContentMask, Context, Corners, DevicePixels, Edges, Hsla, IntoElement, Modifiers, Pixels,
    PlatformHeadlessRenderer, Point, Quad, Radians, Render, ScaledPixels, Scene as GpuiScene, Size,
    TestAppContext, TestDispatcher, TransformationMatrix, Window,
};
use gpui_wgpu::WgpuHeadlessRenderer;
use serde_json::json;

fn dev_size(w: i32, h: i32) -> Size<DevicePixels> {
    Size {
        width: DevicePixels(w),
        height: DevicePixels(h),
    }
}

fn solid_quad(order: u32, x: f32, y: f32, width: f32, height: f32, color: Hsla) -> Quad {
    let bounds = Bounds {
        origin: Point {
            x: ScaledPixels::from(x),
            y: ScaledPixels::from(y),
        },
        size: Size {
            width: ScaledPixels::from(width),
            height: ScaledPixels::from(height),
        },
    };
    Quad {
        order,
        border_style: BorderStyle::Solid,
        bounds,
        content_mask: ContentMask { bounds },
        background: color.into(),
        border_color: color,
        corner_radii: Corners::default(),
        border_widths: Edges::default(),
    }
}

fn full_mask(width: f32, height: f32) -> ContentMask<ScaledPixels> {
    ContentMask {
        bounds: Bounds {
            origin: Point {
                x: ScaledPixels::from(0.0),
                y: ScaledPixels::from(0.0),
            },
            size: Size {
                width: ScaledPixels::from(width),
                height: ScaledPixels::from(height),
            },
        },
    }
}

fn assert_rgba_near(img: &image::RgbaImage, x: u32, y: u32, expected: [u8; 4], tol: u8, label: &str) {
    let actual = img.get_pixel(x, y).0;
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) <= tol),
        "{label}: pixel ({x}, {y}) was {actual:?}, expected {expected:?} (tol={tol})"
    );
}

#[test]
fn g2_group_opacity_porter_duff_isolation_and_pool_reuse() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;

    let mut child_scene = GpuiScene::default();
    child_scene.insert_primitive(solid_quad(0, 16.0, 16.0, 64.0, 64.0, gpui::red()));
    child_scene.insert_primitive(solid_quad(1, 32.0, 32.0, 64.0, 64.0, gpui::blue()));
    child_scene.finish();

    let layer_bounds = Bounds {
        origin: Point {
            x: ScaledPixels::from(16.0),
            y: ScaledPixels::from(16.0),
        },
        size: Size {
            width: ScaledPixels::from(80.0),
            height: ScaledPixels::from(80.0),
        },
    };
    let mut scene = GpuiScene::default();
    scene.insert_primitive(CompositorLayer {
        order: 0,
        bounds: layer_bounds,
        transformed_bounds: layer_bounds,
        content_mask: full_mask(128.0, 128.0),
        corner_radii: Corners::default(),
        opacity: 0.5,
        transform: TransformationMatrix::unit(),
        content_blur_radius: ScaledPixels::from(0.0),
        content_blur_algorithm: CompositorBlurAlgorithm::GaussianSeparable,
        backdrop_blur_radius: ScaledPixels::from(0.0),
        backdrop_tint: gpui::transparent_black(),
        blend_mode: CompositorBlendMode::Normal,
        content: Arc::new(child_scene),
    });
    scene.finish();

    let img = renderer.render_scene_to_image(&scene, dev_size(128, 128))?;
    // Inside isolated layer: red [16..80] then blue [32..96] leaves opaque blue at (48,48),
    // then layer composites at opacity=0.5 over clear black -> (0, 0, 128).
    // Without layer isolation, red and blue would each alpha-blend and leak R ~ 64!
    assert_rgba_near(&img, 24, 24, [128, 0, 0, 255], 6, "G2 red-only region at opacity 0.5");
    assert_rgba_near(&img, 48, 48, [0, 0, 128, 255], 6, "G2 isolated overlap must not leak red");

    for _ in 0..5 {
        let _ = renderer.render_scene_to_image(&scene, dev_size(128, 128))?;
    }
    let stats_after_reuse = renderer.compositor_stats();
    assert!(
        stats_after_reuse.targets_reused > 0,
        "expected pooled target reuse across identical frames: {stats_after_reuse:?}"
    );
    assert!(
        stats_after_reuse.active_pool_bytes <= 64 * 1024 * 1024,
        "pool exceeded 64 MiB budget: {stats_after_reuse:?}"
    );

    // Resize stress across multiple distinct bucket sizes to exercise LRU eviction cap.
    for step in 0..12_i32 {
        let dim = 256 + step * 128;
        let _ = renderer.render_scene_to_image(&scene, dev_size(dim, dim))?;
    }
    let stats_after_stress = renderer.compositor_stats();
    assert!(
        stats_after_stress.active_pool_bytes <= 64 * 1024 * 1024,
        "pool exceeded 64 MiB after resize stress: {stats_after_stress:?}"
    );
    assert!(stats_after_stress.compositor_layers_drawn >= 18);
    Ok(())
}

#[test]
fn g3_2d_transform_gpu_raster_and_real_gpui_window_hit_test() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;

    let mut child_scene = GpuiScene::default();
    child_scene.insert_primitive(solid_quad(0, 20.0, 10.0, 40.0, 20.0, gpui::green()));
    child_scene.finish();

    let local_bounds = Bounds {
        origin: Point {
            x: ScaledPixels::from(20.0),
            y: ScaledPixels::from(10.0),
        },
        size: Size {
            width: ScaledPixels::from(40.0),
            height: ScaledPixels::from(20.0),
        },
    };
    let tf = TransformationMatrix::unit()
        .translate(Point {
            x: ScaledPixels::from(100.0),
            y: ScaledPixels::from(50.0),
        })
        .rotate(Radians(std::f32::consts::FRAC_PI_2))
        .scale(Size {
            width: 2.0,
            height: 2.0,
        });
    let local_bounds_px = Bounds {
        origin: Point {
            x: Pixels::from(20.0),
            y: Pixels::from(10.0),
        },
        size: Size {
            width: Pixels::from(40.0),
            height: Pixels::from(20.0),
        },
    };
    let transformed_px = tf.transform_bounds_pixels(local_bounds_px);
    let transformed_bounds = Bounds {
        origin: Point {
            x: ScaledPixels::from(f32::from(transformed_px.origin.x)),
            y: ScaledPixels::from(f32::from(transformed_px.origin.y)),
        },
        size: Size {
            width: ScaledPixels::from(f32::from(transformed_px.size.width)),
            height: ScaledPixels::from(f32::from(transformed_px.size.height)),
        },
    };

    let mut scene = GpuiScene::default();
    scene.insert_primitive(CompositorLayer {
        order: 0,
        bounds: local_bounds,
        transformed_bounds,
        content_mask: full_mask(256.0, 256.0),
        corner_radii: Corners::default(),
        opacity: 1.0,
        transform: tf,
        content_blur_radius: ScaledPixels::from(0.0),
        content_blur_algorithm: CompositorBlurAlgorithm::GaussianSeparable,
        backdrop_blur_radius: ScaledPixels::from(0.0),
        backdrop_tint: gpui::transparent_black(),
        blend_mode: CompositorBlendMode::Normal,
        content: Arc::new(child_scene),
    });
    scene.finish();

    let img = renderer.render_scene_to_image(&scene, dev_size(256, 256))?;
    // Local (30, 20) -> S(2,2) (60,40) -> R(90deg) (-40,60) -> T(100,50) (60, 110).
    // gpui::green() is #008000 = (0, 128, 0, 255).
    assert_rgba_near(&img, 60, 110, [0, 128, 0, 255], 6, "G3 transformed quad center");
    assert_rgba_near(&img, 30, 20, [0, 0, 0, 255], 3, "G3 original pre-transform rect stays empty");

    // Now verify real GPUI Window::render_scene -> RenderedFrame::hit_test + simulate_click + HostStateTable
    struct HarnessView {
        cavetto_scene: CavettoScene,
        host_state: Rc<RefCell<HostStateTable>>,
        dispatched: Rc<RefCell<Vec<HostEvent>>>,
    }

    impl Render for HarnessView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let events_sink = self.dispatched.clone();
            let dispatcher: EventDispatcherFn = Rc::new(move |evs| {
                events_sink.borrow_mut().extend(evs);
            });
            self.host_state
                .borrow_mut()
                .sync_with_scene(&self.cavetto_scene, cx);
            render_scene_tree(
                &self.cavetto_scene,
                self.host_state.clone(),
                "gpu-test".to_string(),
                dispatcher,
                window,
                cx,
            )
        }
    }

    let mut cavetto_scene = CavettoScene::default();
    cavetto_scene
        .apply_batch(
            json!([
                ["create", 1, "fragment", "", ""],
                ["create", 2, "element", "panel", ""],
                ["attr", 2, "position", "relative"],
                ["attr", 2, "width", 300],
                ["attr", 2, "height", 300],
                ["create", 3, "element", "button", ""],
                ["attr", 3, "id", "rotated-btn"],
                ["attr", 3, "position", "absolute"],
                ["attr", 3, "left", 0],
                ["attr", 3, "top", 0],
                ["attr", 3, "width", 40],
                ["attr", 3, "height", 20],
                ["attr", 3, "background", "#00ff00"],
                ["attr", 3, "transformOrigin", [0.0, 0.0]],
                ["attr", 3, "transform2d", {
                    "translateX": 100.0,
                    "translateY": 50.0,
                    "rotateDeg": 90.0,
                    "scaleX": 2.0,
                    "scaleY": 2.0
                }],
                ["event", 3, "click", true],
                ["insert", 2, 3, null],
                ["insert", 1, 2, null]
            ])
            .as_array()
            .unwrap(),
        )
        .map_err(|e| anyhow::anyhow!("scene apply_batch failed: {e}"))?;

    let mut app_cx = TestAppContext::build(TestDispatcher::new(0), None);
    let host_state = Rc::new(RefCell::new(HostStateTable::new()));
    let dispatched = Rc::new(RefCell::new(Vec::new()));
    let hs_view = host_state.clone();
    let ev_view = dispatched.clone();
    let (_view, win_cx) = app_cx.add_window_view(move |_window, _cx| HarnessView {
        cavetto_scene,
        host_state: hs_view,
        dispatched: ev_view,
    });
    win_cx.refresh().map_err(|e| anyhow::anyhow!("window refresh failed: {e:?}"))?;

    // Original untransformed center (20, 10): hits parent panel (node 2), NOT rotated child (node 3)
    assert_eq!(host_state.borrow().hit_test_node([20.0, 10.0]), Some(2));
    win_cx.simulate_click(
        Point {
            x: gpui::px(20.0),
            y: gpui::px(10.0),
        },
        Modifiers::none(),
    );
    assert_eq!(
        dispatched.borrow().len(),
        0,
        "untransformed original coordinates must NOT trigger rotated child"
    );

    // Transformed point: local (20, 10) -> S(2,2) (40, 20) -> R(90deg) (-20, 40) -> T(100, 50) (80, 90)
    assert_eq!(host_state.borrow().hit_test_node([80.0, 90.0]), Some(3));
    win_cx.simulate_click(
        Point {
            x: gpui::px(80.0),
            y: gpui::px(90.0),
        },
        Modifiers::none(),
    );
    let events = dispatched.borrow();
    assert!(
        events.iter().any(|ev| ev.target_node_id == 3 && ev.event_type == "click"),
        "expected GPUI window hit_test to route click on (80, 90) to node 3, got {events:?}"
    );
    Ok(())
}

#[test]
fn g4_content_blur_gaussian_vs_dual_kawase_and_crisp_sibling() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;

    let build_scene = |algo: CompositorBlurAlgorithm| -> GpuiScene {
        let mut blurred_child = GpuiScene::default();
        blurred_child.insert_primitive(solid_quad(0, 10.0, 20.0, 20.0, 40.0, gpui::white()));
        blurred_child.finish();

        let layer_bounds = Bounds {
            origin: Point {
                x: ScaledPixels::from(10.0),
                y: ScaledPixels::from(20.0),
            },
            size: Size {
                width: ScaledPixels::from(20.0),
                height: ScaledPixels::from(40.0),
            },
        };
        let mut scene = GpuiScene::default();
        scene.insert_primitive(CompositorLayer {
            order: 0,
            bounds: layer_bounds,
            transformed_bounds: layer_bounds,
            content_mask: full_mask(96.0, 80.0),
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: ScaledPixels::from(6.0),
            content_blur_algorithm: algo,
            backdrop_blur_radius: ScaledPixels::from(0.0),
            backdrop_tint: gpui::transparent_black(),
            blend_mode: CompositorBlendMode::Normal,
            content: Arc::new(blurred_child),
        });
        // Crisp sibling outside blurred compositor subtree
        scene.insert_primitive(solid_quad(1, 60.0, 20.0, 16.0, 40.0, gpui::white()));
        scene.finish();
        scene
    };

    let t0 = Instant::now();
    let img_gauss = renderer.render_scene_to_image(
        &build_scene(CompositorBlurAlgorithm::GaussianSeparable),
        dev_size(96, 80),
    )?;
    let gauss_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let stats_gauss = renderer.compositor_stats();

    let interior_px = img_gauss.get_pixel(20, 40).0;
    let edge_bleed_px = img_gauss.get_pixel(32, 40).0;
    assert!(interior_px[0] >= 80, "blurred interior unexpectedly dark: {interior_px:?}");
    assert!(edge_bleed_px[0] >= 8, "Gaussian blur did not soften outside boundary (32,40): {edge_bleed_px:?}");
    assert_rgba_near(&img_gauss, 58, 40, [0, 0, 0, 255], 3, "G4 adjacent to crisp sibling must stay black");
    assert_rgba_near(&img_gauss, 68, 40, [255, 255, 255, 255], 3, "G4 crisp sibling stays sharp white");

    let t1 = Instant::now();
    let img_kawase = renderer.render_scene_to_image(
        &build_scene(CompositorBlurAlgorithm::DualKawase),
        dev_size(96, 80),
    )?;
    let kawase_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let stats_kawase = renderer.compositor_stats();

    let kawase_bleed_px = img_kawase.get_pixel(32, 40).0;
    assert!(
        kawase_bleed_px[0] >= 5,
        "Dual-Kawase blur did not soften outside boundary (32,40): {kawase_bleed_px:?}"
    );
    assert!(stats_kawase.blur_passes_executed > stats_gauss.blur_passes_executed);
    eprintln!(
        "[G4 TELEMETRY] gaussian={gauss_ms:.2}ms (passes={}) | dual_kawase={kawase_ms:.2}ms (total_passes={})",
        stats_gauss.blur_passes_executed, stats_kawase.blur_passes_executed
    );
    Ok(())
}

#[test]
fn g5_backdrop_blur_softens_underlying_boundary_without_feedback() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;

    let mut overlay_content = GpuiScene::default();
    overlay_content.finish();

    let overlay_bounds = Bounds {
        origin: Point {
            x: ScaledPixels::from(40.0),
            y: ScaledPixels::from(32.0),
        },
        size: Size {
            width: ScaledPixels::from(48.0),
            height: ScaledPixels::from(64.0),
        },
    };
    let mut scene = GpuiScene::default();
    scene.insert_primitive(solid_quad(0, 0.0, 0.0, 64.0, 128.0, gpui::red()));
    scene.insert_primitive(solid_quad(1, 64.0, 0.0, 64.0, 128.0, gpui::blue()));
    scene.insert_primitive(CompositorLayer {
        order: 2,
        bounds: overlay_bounds,
        transformed_bounds: overlay_bounds,
        content_mask: full_mask(128.0, 128.0),
        corner_radii: Corners::default(),
        opacity: 1.0,
        transform: TransformationMatrix::unit(),
        content_blur_radius: ScaledPixels::from(0.0),
        content_blur_algorithm: CompositorBlurAlgorithm::GaussianSeparable,
        backdrop_blur_radius: ScaledPixels::from(10.0),
        backdrop_tint: Hsla {
            h: 0.33,
            s: 1.0,
            l: 0.5,
            a: 0.25,
        },
        blend_mode: CompositorBlendMode::Normal,
        content: Arc::new(overlay_content),
    });
    scene.finish();

    let img1 = renderer.render_scene_to_image(&scene, dev_size(128, 128))?;
    let seam_px = img1.get_pixel(64, 64).0;
    assert!(
        seam_px[0] >= 20 && seam_px[1] >= 20 && seam_px[2] >= 20,
        "G5 backdrop blur over red/blue seam + green tint should blend all channels, got {seam_px:?}"
    );
    assert_rgba_near(&img1, 10, 10, [255, 0, 0, 255], 3, "G5 outside floating panel remains sharp red");

    // Re-render to verify zero self-feedback accumulation across frames
    let img2 = renderer.render_scene_to_image(&scene, dev_size(128, 128))?;
    let seam_px2 = img2.get_pixel(64, 64).0;
    assert!(
        seam_px.iter().zip(seam_px2).all(|(a, b)| a.abs_diff(b) <= 1),
        "G5 backdrop blur must be frame-deterministic without self-feedback: {seam_px:?} vs {seam_px2:?}"
    );
    let stats = renderer.compositor_stats();
    assert!(
        stats.backdrop_captures_executed >= 2,
        "expected >=2 backdrop captures across two frames, got {stats:?}"
    );
    Ok(())
}
