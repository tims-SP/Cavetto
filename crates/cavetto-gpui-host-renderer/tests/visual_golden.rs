#![recursion_limit = "256"]
#![cfg(not(target_family = "wasm"))]

use cavetto_evidence_store::visual::{
    compare_png_bytes, encode_rgba_png, verify_visual_profile, GoldenManifest, GoldenManifestEntry,
    VisualProfile,
};
use cavetto_gpui_host_renderer::{render_scene_tree, EventDispatcherFn, HostStateTable};
use cavetto_scene_mutation::contract::TextRenderingModeProp;
use cavetto_scene_mutation::Scene;
use gpui::{px, size, AppContext, Context, HeadlessAppContext, IntoElement, Render, Window};
use gpui_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};
use image::RgbaImage;
use serde_json::json;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

static GPU_RENDER_LOCK: Mutex<()> = Mutex::new(());

struct GoldenView {
    scene: Scene,
    host_state: Rc<RefCell<HostStateTable>>,
    dispatcher: EventDispatcherFn,
}

impl Render for GoldenView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_scene_tree(
            &self.scene,
            self.host_state.clone(),
            "visual-golden".to_string(),
            self.dispatcher.clone(),
            window,
            cx,
        )
    }
}

fn render_offscreen(
    scene: &Scene,
    width: u32,
    height: u32,
    scale_factor: f32,
) -> anyhow::Result<RgbaImage> {
    Ok(render_offscreen_with_state(scene, width, height, scale_factor)?.0)
}

fn render_offscreen_with_state(
    scene: &Scene,
    width: u32,
    height: u32,
    scale_factor: f32,
) -> anyhow::Result<(RgbaImage, Rc<RefCell<HostStateTable>>)> {
    let text_system = Arc::new(CosmicTextSystem::new("fallback"));
    let mut app_cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
        Ok(Some(Box::new(WgpuHeadlessRenderer::new()?)))
    });
    let sc = scene.clone();
    let hs = Rc::new(RefCell::new(HostStateTable::new()));
    let hs_view = hs.clone();
    let disp: EventDispatcherFn = Rc::new(|_| {});

    let handle = app_cx.open_window(size(px(width as f32), px(height as f32)), move |_, cx| {
        cx.new(|_| GoldenView {
            scene: sc,
            host_state: hs_view,
            dispatcher: disp,
        })
    })?;
    app_cx.simulate_window_scale_factor_change(handle.into(), scale_factor);
    app_cx.run_until_parked();
    let img = app_cx.capture_screenshot(handle.into())?;
    Ok((img, hs))
}

fn build_scene(ops: serde_json::Value) -> anyhow::Result<Scene> {
    let mut scene = Scene::default();
    scene
        .apply_batch(ops.as_array().expect("ops array"))
        .map_err(|e| anyhow::anyhow!("scene apply_batch failed: {e}"))?;
    Ok(scene)
}

fn button_card_scene(
    bg_hex: &str,
    offset_x: f32,
    label: &str,
    include_button: bool,
) -> anyhow::Result<Scene> {
    let mut ops = vec![
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "view", ""]),
        json!(["attr", 2, "width", 320]),
        json!(["attr", 2, "height", 160]),
        json!(["attr", 2, "background", "#1b1c1a"]),
        json!(["attr", 2, "padding", 20]),
        json!(["attr", 2, "flexDirection", "column"]),
        json!(["attr", 2, "justifyContent", "center"]),
        json!(["create", 3, "element", "view", ""]),
        json!(["attr", 3, "background", "#2f312e"]),
        json!(["attr", 3, "borderColor", "#444741"]),
        json!(["attr", 3, "borderWidth", 1]),
        json!(["attr", 3, "borderRadius", 10]),
        json!(["attr", 3, "padding", 16]),
        json!(["attr", 3, "gap", 12]),
        json!(["attr", 3, "flexDirection", "column"]),
        json!(["create", 4, "element", "text", ""]),
        json!(["create", 5, "text", "", "Settings Sync"]),
        json!(["attr", 4, "color", "#f4f1ea"]),
        json!(["attr", 4, "fontSize", 16]),
        json!(["insert", 4, 5, null]),
        json!(["insert", 3, 4, null]),
    ];
    if include_button {
        ops.extend([
            json!(["create", 6, "element", "button", ""]),
            json!(["attr", 6, "id", "save-btn"]),
            json!(["attr", 6, "position", "relative"]),
            json!(["attr", 6, "left", offset_x]),
            json!(["attr", 6, "width", 160]),
            json!(["attr", 6, "height", 36]),
            json!(["attr", 6, "background", bg_hex]),
            json!(["attr", 6, "borderRadius", 6]),
            json!(["attr", 6, "alignItems", "center"]),
            json!(["attr", 6, "justifyContent", "center"]),
            json!(["create", 7, "element", "text", ""]),
            json!(["create", 8, "text", "", label]),
            json!(["attr", 7, "color", "#1b1c1a"]),
            json!(["attr", 7, "fontSize", 14]),
            json!(["insert", 7, 8, null]),
            json!(["insert", 6, 7, null]),
            json!(["insert", 3, 6, null]),
        ]);
    }
    ops.extend([json!(["insert", 2, 3, null]), json!(["insert", 1, 2, null])]);
    build_scene(serde_json::Value::Array(ops))
}

fn confirm_dialog_scene() -> anyhow::Result<Scene> {
    build_scene(json!([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "element", "view", ""],
        ["attr", 2, "width", 360],
        ["attr", 2, "height", 220],
        ["attr", 2, "background", "#121311"],
        ["attr", 2, "padding", 24],
        ["attr", 2, "alignItems", "center"],
        ["attr", 2, "justifyContent", "center"],
        ["create", 3, "element", "view", ""],
        ["attr", 3, "width", 300],
        ["attr", 3, "background", "#2f312e"],
        ["attr", 3, "borderColor", "#444741"],
        ["attr", 3, "borderWidth", 1],
        ["attr", 3, "borderRadius", 12],
        ["attr", 3, "padding", 18],
        ["attr", 3, "gap", 12],
        ["attr", 3, "flexDirection", "column"],
        ["create", 4, "element", "text", ""],
        ["create", 5, "text", "", "Confirm Reset"],
        ["attr", 4, "color", "#f4f1ea"],
        ["attr", 4, "fontSize", 18],
        ["insert", 4, 5, null],
        ["create", 6, "element", "text", ""],
        ["create", 7, "text", "", "Reset local settings?"],
        ["attr", 6, "color", "#b9bbb3"],
        ["attr", 6, "fontSize", 13],
        ["insert", 6, 7, null],
        ["create", 8, "element", "view", ""],
        ["attr", 8, "flexDirection", "row"],
        ["attr", 8, "justifyContent", "end"],
        ["attr", 8, "gap", 10],
        ["create", 9, "element", "button", ""],
        ["attr", 9, "id", "cancel-btn"],
        ["attr", 9, "width", 96],
        ["attr", 9, "height", 34],
        ["attr", 9, "background", "#353733"],
        ["attr", 9, "borderRadius", 6],
        ["attr", 9, "alignItems", "center"],
        ["attr", 9, "justifyContent", "center"],
        ["create", 10, "element", "text", ""],
        ["create", 11, "text", "", "Cancel"],
        ["attr", 10, "color", "#f4f1ea"],
        ["attr", 10, "fontSize", 13],
        ["insert", 10, 11, null],
        ["insert", 9, 10, null],
        ["create", 12, "element", "button", ""],
        ["attr", 12, "id", "confirm-btn"],
        ["attr", 12, "width", 96],
        ["attr", 12, "height", 34],
        ["attr", 12, "background", "#829d89"],
        ["attr", 12, "borderRadius", 6],
        ["attr", 12, "alignItems", "center"],
        ["attr", 12, "justifyContent", "center"],
        ["create", 13, "element", "text", ""],
        ["create", 14, "text", "", "Confirm"],
        ["attr", 13, "color", "#1b1c1a"],
        ["attr", 13, "fontSize", 13],
        ["insert", 13, 14, null],
        ["insert", 12, 13, null],
        ["insert", 8, 9, null],
        ["insert", 8, 12, null],
        ["insert", 3, 4, null],
        ["insert", 3, 6, null],
        ["insert", 3, 8, null],
        ["insert", 2, 3, null],
        ["insert", 1, 2, null]
    ]))
}

fn assert_px_near(img: &RgbaImage, x: u32, y: u32, expected: [u8; 4], tol: u8, label: &str) {
    let p = img.get_pixel(x, y).0;
    for i in 0..4 {
        assert!(
            p[i].abs_diff(expected[i]) <= tol,
            "{label} at ({x},{y}) channel {i}: expected {expected:?}, got {p:?}"
        );
    }
}

fn count_pixels_in(
    img: &RgbaImage,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    predicate: impl Fn([u8; 4]) -> bool,
) -> usize {
    let mut count = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if predicate(img.get_pixel(x, y).0) {
                count += 1;
            }
        }
    }
    count
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/visual/settings/golden")
        .join(std::env::consts::OS)
}

fn custom_paint_text_scene() -> anyhow::Result<Scene> {
    build_scene(json!([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "element", "view", ""],
        ["attr", 2, "width", 240],
        ["attr", 2, "height", 80],
        ["attr", 2, "background", "#101010"],
        ["create", 3, "element", "custom_paint", ""],
        ["attr", 3, "width", 240],
        ["attr", 3, "height", 80],
        ["attr", 3, "paintCommands", [
            {"kind": "text", "x": 16.0, "y": 24.0, "text": "Golden Text", "size": 20.0,
             "color": {"r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0}}
        ]],
        ["insert", 2, 3, null],
        ["insert", 1, 2, null]
    ]))
}

fn linear_gradient_scene() -> anyhow::Result<Scene> {
    build_scene(json!([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "element", "view", ""],
        ["attr", 2, "width", 200],
        ["attr", 2, "height", 200],
        ["attr", 2, "gradient", {"angle": 180.0, "colors": ["#ff0000", "#0000ff"]}],
        ["insert", 1, 2, null]
    ]))
}

fn box_shadow_scene() -> anyhow::Result<Scene> {
    build_scene(json!([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "element", "view", ""],
        ["attr", 2, "width", 240],
        ["attr", 2, "height", 120],
        ["attr", 2, "background", "#eeeeee"],
        ["attr", 2, "flexDirection", "column"],
        ["attr", 2, "alignItems", "center"],
        ["create", 3, "element", "view", ""],
        ["attr", 3, "width", 160],
        ["attr", 3, "height", 60],
        ["attr", 3, "background", "#ffffff"],
        ["attr", 3, "boxShadow", {"color": "rgba(0,0,0,0.55)", "offsetY": 8.0, "blurRadius": 14.0}],
        ["insert", 2, 3, null],
        ["insert", 1, 2, null]
    ]))
}

fn root_text_mode_scene() -> anyhow::Result<Scene> {
    build_scene(json!([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "element", "view", ""],
        ["attr", 2, "width", 200],
        ["attr", 2, "height", 60],
        ["attr", 2, "background", "#101010"],
        ["attr", 2, "textRenderingMode", "grayscale"],
        ["create", 3, "element", "text", ""],
        ["create", 4, "text", "", "Mode"],
        ["attr", 3, "color", "#ffffff"],
        ["attr", 3, "fontSize", 16],
        ["insert", 3, 4, null],
        ["insert", 2, 3, null],
        ["insert", 1, 2, null]
    ]))
}

fn extended_golden_scenes() -> anyhow::Result<Vec<(&'static str, Scene, u32, u32)>> {
    Ok(vec![
        ("custom-paint-text", custom_paint_text_scene()?, 240, 80),
        ("linear-gradient", linear_gradient_scene()?, 200, 200),
        ("box-shadow", box_shadow_scene()?, 240, 120),
        ("root-text-mode", root_text_mode_scene()?, 200, 60),
    ])
}

fn extended_golden_entry(name: &str, width: u32, height: u32) -> GoldenManifestEntry {
    let is_text = matches!(name, "custom-paint-text" | "root-text-mode");
    // Text goldens depend on the host's fallback font rasterizer; keep
    // anti-aliasing/glyph-hinting drift bounded while semantic ink tests still
    // reject missing or unreadable text. Non-text primitives stay tight.
    let mismatch_ratio = if is_text { 0.065 } else { 0.002 };
    GoldenManifestEntry {
        name: name.into(),
        png_file: format!("{name}.png"),
        max_channel_diff: if is_text { 4 } else { 2 },
        max_mismatch_ratio: mismatch_ratio,
        profile: Some(VisualProfile {
            os: std::env::consts::OS.to_string(),
            gpu_renderer: Some(format!("{}-wgpu-headless", std::env::consts::OS)),
            width,
            height,
            scale_factor: 1.0,
        }),
    }
}

#[test]
fn calibration_known_color_orientation_scale_and_stability() -> anyhow::Result<()> {
    let _guard = GPU_RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // 1. Known-color identity
    let solid_scene = build_scene(json!([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "element", "view", ""],
        ["attr", 2, "width", 128],
        ["attr", 2, "height", 128],
        ["attr", 2, "background", "#ff2244"],
        ["insert", 1, 2, null]
    ]))?;
    let solid_img = render_offscreen(&solid_scene, 128, 128, 1.0)?;
    assert_eq!((solid_img.width(), solid_img.height()), (128, 128));
    assert_px_near(&solid_img, 64, 64, [255, 34, 68, 255], 2, "known-color #ff2244");

    // 2. Orientation (zero Y-flip / channel swap) & 1x/2x scale fidelity
    let quad_scene = build_scene(json!([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "element", "view", ""],
        ["attr", 2, "width", 128],
        ["attr", 2, "height", 128],
        ["attr", 2, "flexDirection", "column"],
        ["create", 3, "element", "view", ""],
        ["attr", 3, "width", 128],
        ["attr", 3, "height", 64],
        ["attr", 3, "flexDirection", "row"],
        ["create", 4, "element", "view", ""],
        ["attr", 4, "width", 64],
        ["attr", 4, "height", 64],
        ["attr", 4, "background", "#ff0000"],
        ["create", 5, "element", "view", ""],
        ["attr", 5, "width", 64],
        ["attr", 5, "height", 64],
        ["attr", 5, "background", "#00ff00"],
        ["insert", 3, 4, null],
        ["insert", 3, 5, null],
        ["create", 6, "element", "view", ""],
        ["attr", 6, "width", 128],
        ["attr", 6, "height", 64],
        ["attr", 6, "flexDirection", "row"],
        ["create", 7, "element", "view", ""],
        ["attr", 7, "width", 64],
        ["attr", 7, "height", 64],
        ["attr", 7, "background", "#0000ff"],
        ["create", 8, "element", "view", ""],
        ["attr", 8, "width", 64],
        ["attr", 8, "height", 64],
        ["attr", 8, "background", "#ffffff"],
        ["insert", 6, 7, null],
        ["insert", 6, 8, null],
        ["insert", 2, 3, null],
        ["insert", 2, 6, null],
        ["insert", 1, 2, null]
    ]))?;
    for scale in [1.0_f32, 2.0_f32] {
        let qimg = render_offscreen(&quad_scene, 128, 128, scale)?;
        let w = qimg.width();
        let h = qimg.height();
        assert_px_near(&qimg, w / 4, h / 4, [255, 0, 0, 255], 2, "top-left red");
        assert_px_near(&qimg, (3 * w) / 4, h / 4, [0, 255, 0, 255], 2, "top-right green");
        assert_px_near(&qimg, w / 4, (3 * h) / 4, [0, 0, 255, 255], 2, "bottom-left blue");
        assert_px_near(&qimg, (3 * w) / 4, (3 * h) / 4, [255, 255, 255, 255], 2, "bottom-right white");
    }

    // 3. Repeat-render stability
    let card = button_card_scene("#829d89", 0.0, "Save Settings", true)?;
    let r1 = render_offscreen(&card, 320, 160, 1.0)?;
    let r2 = render_offscreen(&card, 320, 160, 1.0)?;
    let p1 = encode_rgba_png(&r1).map_err(|e| anyhow::anyhow!(e))?;
    let p2 = encode_rgba_png(&r2).map_err(|e| anyhow::anyhow!(e))?;
    let stab = compare_png_bytes(&p1, &p2, 0, 0.0).map_err(|e| anyhow::anyhow!(e))?;
    assert!(stab.matched, "repeat render was non-deterministic: {stab:?}");

    Ok(())
}

#[test]
fn golden_button_dialog_and_negative_defects() -> anyhow::Result<()> {
    let _guard = GPU_RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = golden_dir();
    let manifest_path = dir.join("manifest.json");

    let card_scene = button_card_scene("#829d89", 0.0, "Save Settings", true)?;
    let card_img = render_offscreen(&card_scene, 320, 160, 1.0)?;
    let card_png = encode_rgba_png(&card_img).map_err(|e| anyhow::anyhow!(e))?;

    let dialog_scene = confirm_dialog_scene()?;
    let dialog_img = render_offscreen(&dialog_scene, 360, 220, 1.0)?;
    let dialog_png = encode_rgba_png(&dialog_img).map_err(|e| anyhow::anyhow!(e))?;

    if std::env::var("CAVETTO_UPDATE_GOLDEN").as_deref() == Ok("1") {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("button-card.png"), &card_png)?;
        std::fs::write(dir.join("confirm-dialog.png"), &dialog_png)?;
        let mut manifest = GoldenManifest {
            schema: "cavetto.golden.manifest.v1".into(),
            suite_id: "settings-minimal-v1".into(),
            profile: VisualProfile {
                os: std::env::consts::OS.to_string(),
                gpu_renderer: Some(format!("{}-wgpu-headless", std::env::consts::OS)),
                width: 320,
                height: 160,
                scale_factor: 1.0,
            },
            entries: vec![
                GoldenManifestEntry {
                    name: "button-card".into(),
                    png_file: "button-card.png".into(),
                    max_channel_diff: 2,
                    max_mismatch_ratio: 0.002,
                    profile: Some(VisualProfile {
                        os: std::env::consts::OS.to_string(),
                        gpu_renderer: Some(format!("{}-wgpu-headless", std::env::consts::OS)),
                        width: 320,
                        height: 160,
                        scale_factor: 1.0,
                    }),
                },
                GoldenManifestEntry {
                    name: "confirm-dialog".into(),
                    png_file: "confirm-dialog.png".into(),
                    max_channel_diff: 2,
                    max_mismatch_ratio: 0.002,
                    profile: Some(VisualProfile {
                        os: std::env::consts::OS.to_string(),
                        gpu_renderer: Some(format!("{}-wgpu-headless", std::env::consts::OS)),
                        width: 360,
                        height: 220,
                        scale_factor: 1.0,
                    }),
                },
            ],
        };
        for (name, scene, width, height) in extended_golden_scenes()? {
            let img = render_offscreen(&scene, width, height, 1.0)?;
            let png = encode_rgba_png(&img).map_err(|e| anyhow::anyhow!(e))?;
            std::fs::write(dir.join(format!("{name}.png")), &png)?;
            manifest.entries.push(extended_golden_entry(name, width, height));
        }
        std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest)? + "\n",
        )?;
    }

    let raw_manifest = std::fs::read_to_string(&manifest_path)?;
    let manifest: GoldenManifest = serde_json::from_str(&raw_manifest)?;

    // Check both committed goldens match
    let card_entry = manifest.entries.iter().find(|e| e.name == "button-card").unwrap();
    let card_expected = std::fs::read(dir.join(&card_entry.png_file))?;
    let card_profile = VisualProfile {
        os: std::env::consts::OS.to_string(),
        gpu_renderer: Some(format!("{}-wgpu-headless", std::env::consts::OS)),
        width: card_img.width(),
        height: card_img.height(),
        scale_factor: 1.0,
    };
    verify_visual_profile(card_entry.profile.as_ref().unwrap_or(&manifest.profile), &card_profile)
        .map_err(|e| anyhow::anyhow!(e))?;
    let card_cmp = compare_png_bytes(
        &card_expected,
        &card_png,
        card_entry.max_channel_diff,
        card_entry.max_mismatch_ratio,
    )
    .map_err(|e| anyhow::anyhow!(e))?;
    assert!(card_cmp.matched, "button-card golden mismatch: {card_cmp:?}");

    let dlg_entry = manifest.entries.iter().find(|e| e.name == "confirm-dialog").unwrap();
    let dlg_expected = std::fs::read(dir.join(&dlg_entry.png_file))?;
    let dlg_profile = VisualProfile {
        os: std::env::consts::OS.to_string(),
        gpu_renderer: Some(format!("{}-wgpu-headless", std::env::consts::OS)),
        width: dialog_img.width(),
        height: dialog_img.height(),
        scale_factor: 1.0,
    };
    verify_visual_profile(dlg_entry.profile.as_ref().unwrap_or(&manifest.profile), &dlg_profile)
        .map_err(|e| anyhow::anyhow!(e))?;
    let dlg_cmp = compare_png_bytes(
        &dlg_expected,
        &dialog_png,
        dlg_entry.max_channel_diff,
        dlg_entry.max_mismatch_ratio,
    )
    .map_err(|e| anyhow::anyhow!(e))?;
    assert!(dlg_cmp.matched, "confirm-dialog golden mismatch: {dlg_cmp:?}");

    // Negative defect 1: Color defect
    let color_defect = encode_rgba_png(&render_offscreen(
        &button_card_scene("#ff3366", 0.0, "Save Settings", true)?,
        320,
        160,
        1.0,
    )?)
    .map_err(|e| anyhow::anyhow!(e))?;
    let cmp_color = compare_png_bytes(&card_expected, &color_defect, card_entry.max_channel_diff, card_entry.max_mismatch_ratio)
        .map_err(|e| anyhow::anyhow!(e))?;
    assert!(!cmp_color.matched, "color defect MUST fail golden comparison");

    // Negative defect 2: Position defect
    let pos_defect = encode_rgba_png(&render_offscreen(
        &button_card_scene("#829d89", 36.0, "Save Settings", true)?,
        320,
        160,
        1.0,
    )?)
    .map_err(|e| anyhow::anyhow!(e))?;
    let cmp_pos = compare_png_bytes(&card_expected, &pos_defect, card_entry.max_channel_diff, card_entry.max_mismatch_ratio)
        .map_err(|e| anyhow::anyhow!(e))?;
    assert!(!cmp_pos.matched, "position defect MUST fail golden comparison");

    // Negative defect 3: Text defect
    let text_defect = encode_rgba_png(&render_offscreen(
        &button_card_scene("#829d89", 0.0, "Delete Everything", true)?,
        320,
        160,
        1.0,
    )?)
    .map_err(|e| anyhow::anyhow!(e))?;
    let cmp_text = compare_png_bytes(&card_expected, &text_defect, card_entry.max_channel_diff, card_entry.max_mismatch_ratio)
        .map_err(|e| anyhow::anyhow!(e))?;
    assert!(!cmp_text.matched, "text defect MUST fail golden comparison");

    // Negative defect 4: Absence defect (button missing)
    let absent_defect = encode_rgba_png(&render_offscreen(
        &button_card_scene("#829d89", 0.0, "Save Settings", false)?,
        320,
        160,
        1.0,
    )?)
    .map_err(|e| anyhow::anyhow!(e))?;
    let cmp_absent = compare_png_bytes(&card_expected, &absent_defect, card_entry.max_channel_diff, card_entry.max_mismatch_ratio)
        .map_err(|e| anyhow::anyhow!(e))?;
    assert!(!cmp_absent.matched, "absence defect MUST fail golden comparison");

    // Negative defect 5: Profile mismatch
    let bad_profile = VisualProfile {
        width: 640,
        ..card_profile
    };
    let err = verify_visual_profile(card_entry.profile.as_ref().unwrap(), &bad_profile).unwrap_err();
    assert!(err.starts_with("PROFILE_MISMATCH:"), "expected PROFILE_MISMATCH, got: {err}");

    Ok(())
}

/// Extended feature goldens: custom paint text, linear gradient, box shadow and
/// root text mode. They are recorded under `tests/visual/settings/golden/linux/`
/// only today; other hosts regenerate them with `CAVETTO_UPDATE_GOLDEN=1`.
/// Linux must carry the full set; elsewhere an entry is compared when present
/// and skipped when the platform has not recorded it yet (the semantic pixel
/// tests for each feature still run on every platform).
#[test]
fn extended_feature_goldens_match_manifest() -> anyhow::Result<()> {
    let _guard = GPU_RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = golden_dir();
    let raw_manifest = std::fs::read_to_string(dir.join("manifest.json"))?;
    let manifest: GoldenManifest = serde_json::from_str(&raw_manifest)?;
    let require_recorded = cfg!(target_os = "linux");

    for (name, scene, width, height) in extended_golden_scenes()? {
        let Some(entry) = manifest.entries.iter().find(|e| e.name == name) else {
            if require_recorded {
                anyhow::bail!("missing manifest entry for {name}");
            }
            eprintln!(
                "visual golden '{name}' is not recorded for {}; skipping PNG comparison",
                std::env::consts::OS
            );
            continue;
        };
        let img = render_offscreen(&scene, width, height, 1.0)?;
        let png = encode_rgba_png(&img).map_err(|e| anyhow::anyhow!(e))?;
        let expected = std::fs::read(dir.join(&entry.png_file))?;
        let profile = VisualProfile {
            os: std::env::consts::OS.to_string(),
            gpu_renderer: Some(format!("{}-wgpu-headless", std::env::consts::OS)),
            width: img.width(),
            height: img.height(),
            scale_factor: 1.0,
        };
        verify_visual_profile(entry.profile.as_ref().unwrap_or(&manifest.profile), &profile)
            .map_err(|e| anyhow::anyhow!(e))?;
        let cmp = compare_png_bytes(
            &expected,
            &png,
            entry.max_channel_diff,
            entry.max_mismatch_ratio,
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        assert!(cmp.matched, "{name} golden mismatch: {cmp:?}");
    }

    Ok(())
}

#[test]
fn custom_paint_primitives_render_expected_pixels() -> anyhow::Result<()> {
    let _guard = GPU_RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let scene = build_scene(json!([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "element", "view", ""],
        ["attr", 2, "width", 240],
        ["attr", 2, "height", 120],
        ["attr", 2, "background", "#101010"],
        ["create", 3, "element", "custom_paint", ""],
        ["attr", 3, "width", 240],
        ["attr", 3, "height", 120],
        ["attr", 3, "paintCommands", [
            {"kind": "rect", "x": 10.0, "y": 10.0, "w": 60.0, "h": 40.0, "color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0}},
            {"kind": "line", "x1": 90.0, "y1": 70.0, "x2": 210.0, "y2": 70.0, "width": 8.0, "color": {"r": 0.0, "g": 1.0, "b": 0.0, "a": 1.0}},
            {"kind": "path", "fill": true, "color": {"r": 0.0, "g": 0.0, "b": 1.0, "a": 1.0}, "ops": [
                {"op": "move_to", "x": 20.0, "y": 90.0},
                {"op": "line_to", "x": 60.0, "y": 90.0},
                {"op": "line_to", "x": 40.0, "y": 112.0},
                {"op": "close"}
            ]},
            {"kind": "path", "fill": false, "stroke_width": 4.0, "line_cap": "round", "dash": [8.0, 4.0],
             "color": {"r": 1.0, "g": 1.0, "b": 0.0, "a": 1.0}, "ops": [
                {"op": "move_to", "x": 100.0, "y": 20.0},
                {"op": "cubic_to", "x": 200.0, "y": 20.0, "cp1x": 130.0, "cp1y": 0.0, "cp2x": 170.0, "cp2y": 40.0}
            ]},
            {"kind": "path", "fill": true, "fill_rule": "evenodd", "color": {"r": 1.0, "g": 0.0, "b": 1.0, "a": 1.0}, "ops": [
                {"op": "move_to", "x": 170.0, "y": 80.0},
                {"op": "line_to", "x": 230.0, "y": 80.0},
                {"op": "line_to", "x": 230.0, "y": 115.0},
                {"op": "line_to", "x": 170.0, "y": 115.0},
                {"op": "close"},
                {"op": "move_to", "x": 185.0, "y": 90.0},
                {"op": "line_to", "x": 215.0, "y": 90.0},
                {"op": "line_to", "x": 215.0, "y": 105.0},
                {"op": "line_to", "x": 185.0, "y": 105.0},
                {"op": "close"}
            ]}
        ]],
        ["insert", 2, 3, null],
        ["insert", 1, 2, null]
    ]))?;
    let img = render_offscreen(&scene, 240, 120, 1.0)?;
    assert_eq!((img.width(), img.height()), (240, 120));
    assert_px_near(&img, 40, 30, [255, 0, 0, 255], 3, "custom paint red rect");
    assert_px_near(&img, 150, 70, [0, 255, 0, 255], 3, "custom paint green line");
    assert_px_near(&img, 40, 100, [0, 0, 255, 255], 3, "custom paint blue filled path");
    assert_px_near(&img, 20, 60, [16, 16, 16, 255], 3, "custom paint background");
    assert_px_near(&img, 175, 85, [255, 0, 255, 255], 3, "custom paint evenodd outer ring");
    assert_px_near(&img, 200, 97, [16, 16, 16, 255], 3, "custom paint evenodd hole");
    Ok(())
}

#[test]
fn custom_paint_text_renders_ink_pixels() -> anyhow::Result<()> {
    let _guard = GPU_RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let scene = custom_paint_text_scene()?;
    let img = render_offscreen(&scene, 240, 80, 1.0)?;
    let ink = count_pixels_in(&img, 16, 18, 180, 58, |p| p[0] > 170 && p[1] > 170 && p[2] > 170);
    assert!(ink >= 12, "expected white custom-paint text ink pixels, got {ink}");
    assert_px_near(&img, 220, 60, [16, 16, 16, 255], 3, "custom paint text background");
    Ok(())
}

#[test]
fn linear_gradient_renders_distinct_endpoint_colors() -> anyhow::Result<()> {
    let _guard = GPU_RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let scene = linear_gradient_scene()?;
    let img = render_offscreen(&scene, 200, 200, 1.0)?;
    let top = img.get_pixel(100, 8).0;
    let bottom = img.get_pixel(100, 192).0;
    assert!(
        top[0].abs_diff(bottom[0]) > 40 || top[2].abs_diff(bottom[2]) > 40,
        "gradient endpoints did not differ: top={top:?} bottom={bottom:?}"
    );
    let top_red = top[0] > 140 && top[2] < 110;
    let bottom_red = bottom[0] > 140 && bottom[2] < 110;
    let top_blue = top[2] > 140 && top[0] < 110;
    let bottom_blue = bottom[2] > 140 && bottom[0] < 110;
    assert!(
        (top_red && bottom_blue) || (top_blue && bottom_red),
        "expected red/blue gradient endpoints, top={top:?} bottom={bottom:?}"
    );
    Ok(())
}

#[test]
fn box_shadow_renders_outside_card_shadow() -> anyhow::Result<()> {
    let _guard = GPU_RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let scene = box_shadow_scene()?;
    let img = render_offscreen(&scene, 240, 120, 1.0)?;
    let shadow = count_pixels_in(&img, 50, 70, 190, 94, |p| p[0] < 190 && p[1] < 190 && p[2] < 190);
    assert!(shadow >= 5, "expected shadow pixels below the card, got {shadow}");
    assert_px_near(&img, 120, 30, [255, 255, 255, 255], 8, "card interior stays white");
    Ok(())
}

#[test]
fn root_text_rendering_mode_propagates_and_renders_ink() -> anyhow::Result<()> {
    let _guard = GPU_RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let scene = root_text_mode_scene()?;
    let (img, host_state) = render_offscreen_with_state(&scene, 200, 60, 1.0)?;
    assert_eq!(
        host_state.borrow().last_text_rendering_mode,
        Some(TextRenderingModeProp::Grayscale)
    );
    let ink = count_pixels_in(&img, 10, 12, 160, 46, |p| p[0] > 170 && p[1] > 170 && p[2] > 170);
    assert!(ink >= 8, "expected grayscale text ink pixels, got {ink}");
    Ok(())
}
