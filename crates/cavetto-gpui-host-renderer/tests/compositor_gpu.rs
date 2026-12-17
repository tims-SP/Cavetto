#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#![expect(clippy::arc_with_non_send_sync, reason = "GPUI compositor test layers are single-threaded test doubles; Arc only satisfies the compositor layer API")]

fn gpu_telemetry_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(target_os = "linux")]
mod linux_wgpu_tests {
    use super::gpu_telemetry_lock;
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
        PlatformHeadlessRenderer, Point, Quad, Radians, Render, ScaledPixels,
        Scene as GpuiScene, Size, TestAppContext, TestDispatcher, TransformationMatrix, Window,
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

    fn assert_rgba_near(
        img: &image::RgbaImage,
        x: u32,
        y: u32,
        expected: [u8; 4],
        tol: u8,
        label: &str,
    ) {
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
    let _guard = gpu_telemetry_lock();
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
    let _guard = gpu_telemetry_lock();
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
    let _guard = gpu_telemetry_lock();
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
    let _guard = gpu_telemetry_lock();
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

#[test]
fn g2_dual_source_multiply_and_screen_blending() -> anyhow::Result<()> {
    let _guard = gpu_telemetry_lock();
    let mut renderer = WgpuHeadlessRenderer::new()?;

    let left_bg = gpui::Hsla::from(gpui::Rgba {
        r: 0.5,
        g: 1.0,
        b: 0.0,
        a: 1.0,
    });
    let right_bg = gpui::Hsla::from(gpui::Rgba {
        r: 0.5,
        g: 0.0,
        b: 0.5,
        a: 1.0,
    });
    let gray50 = gpui::Hsla::from(gpui::Rgba {
        r: 0.5,
        g: 0.5,
        b: 0.5,
        a: 1.0,
    });
    let blend_layer_color = gpui::Hsla::from(gpui::Rgba {
        r: 0.5,
        g: 0.5,
        b: 0.0,
        a: 1.0,
    });

    let mut mul_child = GpuiScene::default();
    mul_child.insert_primitive(solid_quad(0, 10.0, 20.0, 50.0, 80.0, gray50));
    mul_child.finish();

    let mut screen_child = GpuiScene::default();
    screen_child.insert_primitive(solid_quad(0, 70.0, 20.0, 50.0, 80.0, blend_layer_color));
    screen_child.finish();

    let mul_bounds = Bounds {
        origin: Point {
            x: ScaledPixels::from(10.0),
            y: ScaledPixels::from(20.0),
        },
        size: Size {
            width: ScaledPixels::from(50.0),
            height: ScaledPixels::from(80.0),
        },
    };
    let screen_bounds = Bounds {
        origin: Point {
            x: ScaledPixels::from(70.0),
            y: ScaledPixels::from(20.0),
        },
        size: Size {
            width: ScaledPixels::from(50.0),
            height: ScaledPixels::from(80.0),
        },
    };

    let mut scene = GpuiScene::default();
    scene.insert_primitive(solid_quad(0, 0.0, 0.0, 64.0, 128.0, left_bg));
    scene.insert_primitive(solid_quad(1, 64.0, 0.0, 64.0, 128.0, right_bg));
    scene.insert_primitive(CompositorLayer {
        order: 2,
        bounds: mul_bounds,
        transformed_bounds: mul_bounds,
        content_mask: full_mask(128.0, 128.0),
        corner_radii: Corners::default(),
        opacity: 1.0,
        transform: TransformationMatrix::unit(),
        content_blur_radius: ScaledPixels::from(0.0),
        content_blur_algorithm: CompositorBlurAlgorithm::Auto,
        backdrop_blur_radius: ScaledPixels::from(0.0),
        backdrop_tint: gpui::transparent_black(),
        blend_mode: CompositorBlendMode::Multiply,
        content: Arc::new(mul_child),
    });
    scene.insert_primitive(CompositorLayer {
        order: 3,
        bounds: screen_bounds,
        transformed_bounds: screen_bounds,
        content_mask: full_mask(128.0, 128.0),
        corner_radii: Corners::default(),
        opacity: 1.0,
        transform: TransformationMatrix::unit(),
        content_blur_radius: ScaledPixels::from(0.0),
        content_blur_algorithm: CompositorBlurAlgorithm::Auto,
        backdrop_blur_radius: ScaledPixels::from(0.0),
        backdrop_tint: gpui::transparent_black(),
        blend_mode: CompositorBlendMode::Screen,
        content: Arc::new(screen_child),
    });
    scene.finish();
    assert!(scene.needs_backdrop_capture());

    let img = renderer.render_scene_to_image(&scene, dev_size(128, 128))?;
    // Multiply: (0.5, 1.0, 0.0) * (0.5, 0.5, 0.5) = (0.25, 0.5, 0.0) -> (64, 128, 0, 255)
    assert_rgba_near(&img, 30, 60, [64, 128, 0, 255], 6, "G2 dual-source Multiply");
    // Screen: 1 - (1 - (0.5, 0.0, 0.5)) * (1 - (0.5, 0.5, 0.0)) = (0.75, 0.5, 0.5) -> (191, 128, 128, 255)
    assert_rgba_near(&img, 95, 60, [191, 128, 128, 255], 6, "G2 dual-source Screen");
    // Surrounding background remains untouched
    assert_rgba_near(&img, 5, 5, [128, 255, 0, 255], 6, "G2 untouched left bg");
    assert_rgba_near(&img, 122, 5, [128, 0, 128, 255], 6, "G2 untouched right bg");
    Ok(())
}

#[test]
fn g4_auto_blur_selection_and_devtools_override() -> anyhow::Result<()> {
    let _guard = gpu_telemetry_lock();
    gpui::set_compositor_blur_algorithm_override(None);
    let mut renderer = WgpuHeadlessRenderer::new()?;

    let build_auto = |radius: f32, size_px: f32| -> GpuiScene {
        let mut child = GpuiScene::default();
        child.insert_primitive(solid_quad(0, 8.0, 8.0, size_px, size_px, gpui::white()));
        child.finish();
        let b = Bounds {
            origin: Point {
                x: ScaledPixels::from(8.0),
                y: ScaledPixels::from(8.0),
            },
            size: Size {
                width: ScaledPixels::from(size_px),
                height: ScaledPixels::from(size_px),
            },
        };
        let mut s = GpuiScene::default();
        s.insert_primitive(CompositorLayer {
            order: 0,
            bounds: b,
            transformed_bounds: b,
            content_mask: full_mask(size_px + 32.0, size_px + 32.0),
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: ScaledPixels::from(radius),
            content_blur_algorithm: CompositorBlurAlgorithm::Auto,
            backdrop_blur_radius: ScaledPixels::from(0.0),
            backdrop_tint: gpui::transparent_black(),
            blend_mode: CompositorBlendMode::Normal,
            content: Arc::new(child),
        });
        s.finish();
        s
    };

    let _ = renderer.render_scene_to_image(&build_auto(4.0, 48.0), dev_size(96, 96))?;
    assert_eq!(
        gpui::latest_compositor_telemetry().last_resolved_blur_algorithm,
        CompositorBlurAlgorithm::GaussianSeparable,
        "small-radius Auto blur must resolve to GaussianSeparable"
    );

    let _ = renderer.render_scene_to_image(&build_auto(14.0, 64.0), dev_size(128, 128))?;
    assert_eq!(
        gpui::latest_compositor_telemetry().last_resolved_blur_algorithm,
        CompositorBlurAlgorithm::DualKawase,
        "large-radius Auto blur must resolve to DualKawase"
    );

    gpui::set_compositor_blur_algorithm_override(Some(CompositorBlurAlgorithm::DualKawase));
    let _ = renderer.render_scene_to_image(&build_auto(4.0, 48.0), dev_size(96, 96))?;
    assert_eq!(
        gpui::latest_compositor_telemetry().last_resolved_blur_algorithm,
        CompositorBlurAlgorithm::DualKawase,
        "DevTools override must force DualKawase even for small radius"
    );
    gpui::set_compositor_blur_algorithm_override(None);
    Ok(())
}

#[test]
fn g5_backdrop_blur_scroll_offset_updates_output() -> anyhow::Result<()> {
    let _guard = gpu_telemetry_lock();
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let make_scrolled_scene = |scroll_y: f32| -> GpuiScene {
        let mut overlay_content = GpuiScene::default();
        overlay_content.finish();

        let overlay_bounds = Bounds {
            origin: Point {
                x: ScaledPixels::from(24.0),
                y: ScaledPixels::from(24.0),
            },
            size: Size {
                width: ScaledPixels::from(80.0),
                height: ScaledPixels::from(48.0),
            },
        };
        let mut s = GpuiScene::default();
        // Top band red [0..120], scrolled down band green [120..240]
        s.insert_primitive(solid_quad(0, 0.0, 0.0 - scroll_y, 128.0, 120.0, gpui::red()));
        s.insert_primitive(solid_quad(1, 0.0, 120.0 - scroll_y, 128.0, 120.0, gpui::green()));
        s.insert_primitive(CompositorLayer {
            order: 2,
            bounds: overlay_bounds,
            transformed_bounds: overlay_bounds,
            content_mask: full_mask(128.0, 128.0),
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: ScaledPixels::from(0.0),
            content_blur_algorithm: CompositorBlurAlgorithm::Auto,
            backdrop_blur_radius: ScaledPixels::from(8.0),
            backdrop_tint: gpui::transparent_black(),
            blend_mode: CompositorBlendMode::Normal,
            content: Arc::new(overlay_content),
        });
        s.finish();
        s
    };

    let img_top = renderer.render_scene_to_image(&make_scrolled_scene(0.0), dev_size(128, 128))?;
    let px_top = img_top.get_pixel(64, 48).0;
    assert!(px_top[0] > 200 && px_top[1] < 30, "unscrolled backdrop expected red, got {px_top:?}");

    let img_scrolled = renderer.render_scene_to_image(&make_scrolled_scene(120.0), dev_size(128, 128))?;
    let px_scrolled = img_scrolled.get_pixel(64, 48).0;
    assert!(
        px_scrolled[1] >= 110 && px_scrolled[0] < 30,
        "scrolled backdrop expected green (#008000), got {px_scrolled:?}"
    );
    Ok(())
}

#[test]
fn g3_motion_transform_interruption_and_pointer_drag_in_gpui_window() -> anyhow::Result<()> {
    let mut app_cx = TestAppContext::build(TestDispatcher::new(0), None);
    let host_state = Rc::new(RefCell::new(HostStateTable::new()));

    {
        let mut hs = host_state.borrow_mut();
        hs.element_id_by_node.insert(3, "drag-card".into());
        hs.node_id_by_element.insert("drag-card".into(), 3);
        hs.motion_domain
            .clock
            .set_mode(cavetto_motion::ClockMode::DeterministicTest);
        hs.motion_domain
            .clock
            .reset(0, Some(cavetto_motion::ClockMode::DeterministicTest));

        // Submit Transform2D tween: translate [0,0] -> [120, 0] over 200ms
        hs.apply_motion_op(cavetto_scene_mutation::contract::MotionOp::SubmitTrack {
            track: cavetto_motion::MotionTrackDescriptor {
                track_id: "card-tf".to_string(),
                identity: cavetto_motion::MotionIdentity {
                    scene_id: "main".to_string(),
                    element_id: "drag-card".to_string(),
                    scope_id: None,
                    shared_id: None,
                },
                channel: cavetto_motion::MotionPropertyChannel::Transform2D,
                driver: cavetto_motion::DriverKind::Tween {
                    duration_ms: 200,
                    easing: cavetto_motion::EasingCurve::Linear,
                },
                from: cavetto_motion::MotionValue::Transform2D(
                    cavetto_motion::Transform2DValue::default(),
                ),
                to: cavetto_motion::MotionValue::Transform2D(cavetto_motion::Transform2DValue {
                    translate: [120.0, 0.0],
                    ..Default::default()
                }),
                initial_velocity: vec![],
                interruption: cavetto_motion::InterruptionPolicy::RetargetPreserveVelocity,
                composition: cavetto_motion::CompositionRule::Replace,
                priority: 0,
                delay_ms: 0,
                repeat_count: None,
                auto_reverse: false,
                reduce_motion_fallback: None,
                declared_fallback: None,
                group_id: None,
                source: None,
            },
        });

        hs.motion_domain.advance_ms(100.0);
        let (mid_channels, _) = hs.resolved_node_channels(3);
        let mid_tx = match mid_channels
            .iter()
            .find(|(ch, _)| *ch == cavetto_motion::MotionPropertyChannel::Transform2D)
            .map(|(_, v)| v)
        {
            Some(cavetto_motion::MotionValue::Transform2D(v)) => v.translate[0],
            other => anyhow::bail!("expected Transform2D mid-flight, got {other:?}"),
        };
        assert!(
            (mid_tx - 60.0).abs() < 2.0,
            "mid-flight translate[0] expected ~60.0, got {mid_tx}"
        );

        // Retarget mid-flight to [40, 20] + 45deg rotation with RetargetPreserveVelocity
        hs.apply_motion_op(cavetto_scene_mutation::contract::MotionOp::SubmitTrack {
            track: cavetto_motion::MotionTrackDescriptor {
                track_id: "card-tf".to_string(),
                identity: cavetto_motion::MotionIdentity {
                    scene_id: "main".to_string(),
                    element_id: "drag-card".to_string(),
                    scope_id: None,
                    shared_id: None,
                },
                channel: cavetto_motion::MotionPropertyChannel::Transform2D,
                driver: cavetto_motion::DriverKind::Tween {
                    duration_ms: 100,
                    easing: cavetto_motion::EasingCurve::Linear,
                },
                from: cavetto_motion::MotionValue::Transform2D(cavetto_motion::Transform2DValue {
                    translate: [mid_tx, 0.0],
                    ..Default::default()
                }),
                to: cavetto_motion::MotionValue::Transform2D(cavetto_motion::Transform2DValue {
                    translate: [40.0, 20.0],
                    rotate_deg: 0.0,
                    ..Default::default()
                }),
                initial_velocity: vec![],
                interruption: cavetto_motion::InterruptionPolicy::RetargetPreserveVelocity,
                composition: cavetto_motion::CompositionRule::Replace,
                priority: 0,
                delay_ms: 0,
                repeat_count: None,
                auto_reverse: false,
                reduce_motion_fallback: None,
                declared_fallback: None,
                group_id: None,
                source: None,
            },
        });

        let (inter_channels, _) = hs.resolved_node_channels(3);
        let interrupted_tx = match inter_channels
            .iter()
            .find(|(ch, _)| *ch == cavetto_motion::MotionPropertyChannel::Transform2D)
            .map(|(_, v)| v)
        {
            Some(cavetto_motion::MotionValue::Transform2D(v)) => v.translate[0],
            other => anyhow::bail!("expected Transform2D after interrupt, got {other:?}"),
        };
        assert!(
            (interrupted_tx - mid_tx).abs() < 2.0,
            "interrupted motion must start smoothly near {mid_tx}, got {interrupted_tx}"
        );

        // Verify pointer drag arbitration
        hs.motion_domain
            .pointer_arbitrator
            .begin_drag("drag-card", "drag", [70.0, 30.0], 100_000);
        hs.motion_domain.advance_ms(16.0);
        let d1 = hs
            .motion_domain
            .pointer_arbitrator
            .move_drag([94.0, 42.0], 116_000);
        assert_eq!(d1, [24.0, 12.0]);
        let _vel = hs.motion_domain.pointer_arbitrator.end_drag(116_000);
    }

    let mut cavetto_scene = CavettoScene::default();
    cavetto_scene
        .apply_batch(
            json!([
                ["create", 1, "fragment", "", ""],
                ["create", 2, "element", "panel", ""],
                ["attr", 2, "position", "relative"],
                ["attr", 2, "width", 300],
                ["attr", 2, "height", 200],
                ["create", 3, "element", "box", ""],
                ["attr", 3, "id", "drag-card"],
                ["attr", 3, "position", "absolute"],
                ["attr", 3, "left", 10],
                ["attr", 3, "top", 10],
                ["attr", 3, "width", 40],
                ["attr", 3, "height", 40],
                ["attr", 3, "background", "#3366ff"],
                ["event", 3, "click", true],
                ["insert", 2, 3, null],
                ["insert", 1, 2, null]
            ])
            .as_array()
            .unwrap(),
        )
        .map_err(|e| anyhow::anyhow!("scene apply_batch failed: {e}"))?;

    struct DragView {
        scene: CavettoScene,
        host_state: Rc<RefCell<HostStateTable>>,
    }
    impl Render for DragView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let dispatcher: EventDispatcherFn = Rc::new(|_| {});
            self.host_state.borrow_mut().sync_with_scene(&self.scene, cx);
            render_scene_tree(
                &self.scene,
                self.host_state.clone(),
                "motion-test".to_string(),
                dispatcher,
                window,
                cx,
            )
        }
    }

    let hs_c = host_state.clone();
    let (_view, win_cx) = app_cx.add_window_view(move |_w, _cx| DragView {
        scene: cavetto_scene,
        host_state: hs_c,
    });
    win_cx
        .refresh()
        .map_err(|e| anyhow::anyhow!("window refresh failed: {e:?}"))?;

    // Advance remainder of interrupted curve so translate = [40, 20] -> center moves from (30,30) to (70,50)
    host_state.borrow_mut().motion_domain.advance_ms(120.0);
    win_cx
        .refresh()
        .map_err(|e| anyhow::anyhow!("window refresh 2 failed: {e:?}"))?;
    assert_eq!(host_state.borrow().hit_test_node([70.0, 50.0]), Some(3));
    Ok(())
}
}

#[cfg(target_os = "macos")]
#[test]
fn metal_g2_g5_compositor_and_blur_parity() -> anyhow::Result<()> {
    let _guard = gpu_telemetry_lock();
    gpui_apple::metal_renderer::compositor_tests::metal_g2_g5_compositor_and_blur_parity_check()
}

#[cfg(target_os = "windows")]
#[test]
fn dx11_g2_g5_compositor_and_blur_parity() -> anyhow::Result<()> {
    let _guard = gpu_telemetry_lock();
    gpui_windows::dx11_g2_g5_compositor_and_blur_parity_check()
}

