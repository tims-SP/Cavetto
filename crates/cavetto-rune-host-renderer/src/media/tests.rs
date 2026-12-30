//! Real CPU layout and RGBA readback of typed synthetic decoder input.
//! This does not exercise a codec, sound, a GPU, or display scanout.
use super::*;
use crate::{capture, frame_drawn, view, RuneView};
use cavetto_scene_mutation::{
    ui_backend::{publish_ui_host_state, UiHostState, UiMediaStream},
    Scene,
};
use parking_lot::Condvar;
use rune::{Env, RendererKind, Runtime};
use serde_json::json;

const NODE: u64 = (7 << 32) | 2;
const NAME: &str = "video-output";
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const DARK: [u8; 4] = [8, 8, 10, 255];

fn app() -> Scene {
    let mut app = Scene::default();
    app.apply_batch(&[
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "media_surface", ""]),
        json!(["attr", 2, "id", NAME]),
        json!(["attr", 2, "surfaceId", NAME]),
        json!(["attr", 2, "width", "full"]),
        json!(["attr", 2, "height", 172]),
        json!(["attr", 2, "flexShrink", 0]),
        json!(["attr", 2, "background", "#08080a"]),
        json!(["insert", 1, 2, null]),
    ])
    .unwrap();
    app
}

fn scene(height: u32) -> Scene {
    let mut shell = Scene::default();
    shell
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["attr", 2, "id", "slot"]),
            json!(["attr", 2, "height", height]),
            json!(["attr", 2, "width", "full"]),
            json!(["attr", 2, "overflow", "hidden"]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    shell.mount_surfaces(&[("slot", &app(), 7)], 1).unwrap()
}

fn viewer(scene: Scene, stream: Option<&UiMediaStream>) -> Runtime<RuneView> {
    let mut host = UiHostState {
        scene,
        generation: 1,
        ..Default::default()
    };
    assert_eq!(host.bind_media(7, NAME, stream), stream.is_some());
    let state = RuneView::new(
        Arc::new((Mutex::new(host), Condvar::new())),
        Arc::new(capture::ReadOnly),
    );
    let mut rt = Runtime::new(state, view, (120., 180.), Env::new(false, 1.));
    rt.set_renderer_kind(RendererKind::Cpu);
    rt
}

fn draw(rt: &mut Runtime<RuneView>) -> Vec<u8> {
    rt.frame(0.);
    frame_drawn(rt);
    let frame = rt.capture_subtree_pixels("cavetto-surface").unwrap();
    assert_eq!(frame.size(), (120, 180));
    frame.with_rgba(|_, _, rgba| rgba.to_vec()).unwrap()
}

fn pixel(frame: &[u8], x: usize, y: usize) -> &[u8] {
    let index = (120 * y + x) * 4;
    &frame[index..index + 4]
}

fn republish(rt: &mut Runtime<RuneView>, scene: &Scene, stream: Option<&UiMediaStream>) {
    publish_ui_host_state(&rt.state.shared, scene, 1, |host| {
        if let Some(stream) = stream {
            assert!(host.bind_media(7, NAME, Some(stream)));
        }
    });
    rt.update(|state, tx| {
        assert!(state.refresh_with_focus(false, tx));
        tx.instant();
    });
}

#[test]
fn fits_in_a_narrow_clipped_slot_without_reflow_or_pixel_mutations() {
    let scene = scene(90);
    let source = UiMediaStream::new();
    assert!(source.publish(16, 8, RED.repeat(128).into()));
    let mut rt = viewer(scene.clone(), Some(&source));
    let frame = draw(&mut rt);
    let bounds = &rt.state.shared.0.lock().painted_bounds[&NODE].clone();
    assert_eq!((bounds.width, bounds.height), (120., 90.));
    // The 2:1 picture fits in the full 120x172 element. Clipping the outer
    // container at y=90 neither rescales it nor paints over the next item.
    assert_eq!(pixel(&frame, 60, 53), DARK);
    assert_eq!(pixel(&frame, 60, 60), RED);
    assert_eq!(pixel(&frame, 60, 88), RED);
    assert_eq!(pixel(&frame, 60, 92), [255; 4]);
    let texture = rt.state.media.0.as_ref().unwrap().texture.clone();
    assert_eq!(*texture.serial.lock(), Some(1));
    let decode = source.clone();
    std::thread::spawn(move || {
        assert!(decode.publish(8, 16, BLUE.repeat(128).into()));
        assert!(!decode.publish(8, 16, Arc::from([255])));
    })
    .join()
    .unwrap();
    let frame = draw(&mut rt);
    assert_eq!(pixel(&frame, 60, 20), BLUE);
    assert_eq!(pixel(&frame, 5, 20), DARK);
    assert_eq!(pixel(&frame, 60, 92), [255; 4]);
    assert!(rt.state.scene.same_snapshot(&scene));
    assert_eq!(*texture.serial.lock(), Some(2));

    let mut ordinary = scene.clone();
    ordinary
        .apply_batch(&[json!(["attr", 2, "padding", 0])])
        .unwrap();
    republish(&mut rt, &ordinary, Some(&source));
    let frame = draw(&mut rt);
    assert_eq!(pixel(&frame, 60, 20), BLUE);
    assert!(Arc::ptr_eq(
        &texture,
        &rt.state.media.0.as_ref().unwrap().texture
    ));
    assert_eq!(*texture.serial.lock(), Some(2));
}

#[test]
fn replacement_detachment_and_last_publisher_drop_erase_existing_pixels() {
    let scene = scene(172);
    let first = UiMediaStream::new();
    let next = UiMediaStream::new();
    let mut rt = viewer(scene.clone(), Some(&first));
    assert_eq!(pixel(&draw(&mut rt), 60, 80), DARK);
    assert!(first.publish(1, 1, RED.into()));
    assert_eq!(pixel(&draw(&mut rt), 60, 80), RED);
    let old_texture = rt.state.media.0.as_ref().unwrap().texture.clone();
    assert!(next.publish(1, 1, BLUE.into()));
    let previous_frame = rt.state.shared.0.lock().frame_seq;
    republish(&mut rt, &scene, Some(&next));
    // An outstanding draw callback still sees the outgoing element tree.
    frame_drawn(&rt);
    assert_eq!(rt.state.shared.0.lock().frame_seq, previous_frame);
    assert!(first.publish(1, 1, RED.into()));
    assert_eq!(old_texture.pixels.size(), (0, 0));
    assert_eq!(pixel(&draw(&mut rt), 60, 80), BLUE);

    // A second view sees the authorized latest frame; replaying an identical
    // snapshot by itself grants nothing. Detaching one view spares the other.
    let mut other = viewer(scene.clone(), Some(&next));
    assert_eq!(pixel(&draw(&mut other), 60, 80), BLUE);
    assert_eq!(pixel(&draw(&mut viewer(scene.clone(), None)), 60, 80), DARK);
    republish(&mut rt, &scene, None);
    assert_eq!(pixel(&draw(&mut rt), 60, 80), DARK);
    assert!(next.publish(1, 1, RED.into()));
    assert_eq!(pixel(&draw(&mut other), 60, 80), RED);
    assert_eq!(pixel(&draw(&mut rt), 60, 80), DARK);
    drop(next);
    assert_eq!(pixel(&draw(&mut other), 60, 80), DARK);
}

#[test]
fn older_delivery_cannot_rollback_or_resurrect_a_texture() {
    let pixels = Pixels::new();
    let texture = Texture {
        pixels: pixels.clone(),
        serial: Mutex::new(Some(0)),
    };
    let frame = |serial, color: [u8; 4]| UiMediaFrame {
        serial,
        width: 1,
        height: 1,
        rgba: color.into(),
    };
    texture.present(frame(2, BLUE));
    texture.present(frame(1, RED));
    pixels
        .with_rgba(|_, _, rgba| assert_eq!(rgba, BLUE))
        .unwrap();
    texture.retire();
    texture.present(frame(3, RED));
    assert_eq!(pixels.size(), (0, 0));
}

#[test]
fn a_second_retirement_finishes_an_interrupted_clear() {
    let texture = Texture {
        pixels: Pixels::new(),
        serial: Mutex::new(Some(0)),
    };
    texture.present(UiMediaFrame {
        serial: 1,
        width: 1,
        height: 1,
        rgba: BLUE.into(),
    });
    // A stream revoker stopped deliveries but has not cleared Pixels yet.
    *texture.serial.lock() = None;
    texture.retire();
    assert_eq!(texture.pixels.size(), (0, 0));
}
