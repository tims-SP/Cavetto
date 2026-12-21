// Controlled L4 transport probe. The only synthesized input is the raw RGBA
// decoder output. The real RuneUiBackend owns the native window, channel,
// events, generation and presentation.
use cavetto_rune_host_renderer::RuneUiBackend;
use cavetto_scene_mutation::contract::HostEvent;
use cavetto_scene_mutation::ui_backend::{
    publish_ui_host_state, UiBackendHost, UiEventSink, UiHostState, UiMediaStream, UiMotionCommand,
    UiWindowSpec,
};
use cavetto_scene_mutation::Scene;
use parking_lot::{Condvar, Mutex};
use serde_json::json;
use std::io::{self, BufRead, Write};
use std::sync::{mpsc, Arc};
use std::time::Duration;

struct Sink(Mutex<Vec<(String, u64)>>);
impl UiEventSink for Sink {
    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<mpsc::Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0
            .lock()
            .extend(events.into_iter().map(|e| (e.event_type, e.target_node_id)));
        Ok(())
    }
}
const NAME: &str = "video-output";
fn provider(background: &str) -> Scene {
    let mut app = Scene::default();
    app.apply_batch(&[
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "media_surface", ""]),
        json!(["attr", 2, "id", NAME]),
        json!(["attr", 2, "surfaceId", NAME]),
        json!(["attr", 2, "width", "full"]),
        json!(["attr", 2, "height", 172]),
        json!(["attr", 2, "flexShrink", 0]),
        json!(["attr", 2, "background", background]),
        json!(["event", 2, "click", true]),
        json!(["insert", 1, 2, null]),
    ])
    .unwrap();
    app
}
fn scene() -> Scene {
    let mut shell = Scene::default();
    shell
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["attr", 2, "id", "main"]),
            json!(["attr", 2, "width", "full"]),
            json!(["attr", 2, "height", 90]),
            json!(["attr", 2, "overflow", "hidden"]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "column", ""]),
            json!(["attr", 3, "id", "aux"]),
            json!(["attr", 3, "width", "full"]),
            json!(["attr", 3, "height", 172]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
    shell
        .mount_surfaces(
            &[
                ("main", &provider("#08080a"), 7),
                ("aux", &provider("#0d5133"), 9),
            ],
            1,
        )
        .unwrap()
}
fn submit(stream: &UiMediaStream, w: u32, h: u32, first: [u8; 4], second: [u8; 4]) {
    let n = (w * h / 2) as usize;
    let mut p = first.repeat(n);
    p.extend_from_slice(&second.repeat(n));
    assert!(stream.publish(w, h, p.into()));
}
fn main() {
    let (wake, rx) = async_channel::bounded(2);
    let (motion, mrx) = async_channel::bounded(2);
    let host = Arc::new((
        Mutex::new(UiHostState {
            motion_rx: Some(mrx),
            ..Default::default()
        }),
        Condvar::new(),
    ));
    let backend = Arc::new(RuneUiBackend::new());
    let mut scene = scene();
    let first = UiMediaStream::new();
    publish_ui_host_state(&host, &scene, 1, |state| {
        assert!(state.bind_media(7, NAME, Some(&first)))
    });
    let control = host.clone();
    let sink = Arc::new(Sink(Mutex::new(Vec::new())));
    let actions = sink.clone();
    let engine = backend.clone();
    std::thread::spawn(move || {
        let mut next = None;
        for line in io::stdin().lock().lines() {
            let cmd = line.unwrap();
            let answer = match cmd.as_str() {
                "stats" => {
                    let (reply, result) = mpsc::channel();
                    motion
                        .send_blocking(UiMotionCommand::RenderStats { reply })
                        .unwrap();
                    let stats = result
                        .recv_timeout(Duration::from_secs(100))
                        .unwrap()
                        .unwrap();
                    let state = control.0.lock();
                    json!({"stats":stats,"adapter":engine.gpu_renderer_name(),"actions":actions.0.lock().clone(),
                         "bounds":state.painted_bounds,"local":state.local_bounds_by_node})
                }
                "landscape" => {
                    submit(&first, 1600, 800, [255, 0, 0, 255], [0, 0, 255, 255]);
                    json!(true)
                }
                "portrait" => {
                    submit(&first, 240, 480, [245, 0, 245, 255], [255, 203, 0, 255]);
                    json!(true)
                }
                "bad" => json!(first.publish(240, 480, Arc::from([2]))),
                "burst" => {
                    for i in 0..96 {
                        let color = [i * 2, 251 - i, 12, 255];
                        submit(&first, 24, 24, color, color);
                    }
                    json!(true)
                }
                "same" => {
                    scene
                        .apply_batch(&[json!(["attr", 2, "padding", 0])])
                        .unwrap();
                    publish_ui_host_state(&control, &scene, 1, |state| {
                        assert!(state.bind_media(7, NAME, Some(&first)))
                    });
                    wake.send_blocking(()).unwrap();
                    json!(true)
                }
                "replace" => {
                    let fresh = UiMediaStream::new();
                    submit(&fresh, 320, 320, [0, 227, 160, 255], [0, 227, 160, 255]);
                    publish_ui_host_state(&control, &scene, 1, |state| {
                        assert!(state.bind_media(7, NAME, Some(&fresh)))
                    });
                    next = Some(fresh);
                    wake.send_blocking(()).unwrap();
                    json!(true)
                }
                "late" => {
                    submit(&first, 320, 320, [255, 0, 0, 255], [255, 0, 0, 255]);
                    json!(true)
                }
                "drop" => {
                    drop(next.take().unwrap());
                    json!(true)
                }
                "wrong" => {
                    publish_ui_host_state(&control, &scene, 1, |state| {
                        assert!(!state.bind_media(9, NAME, Some(&first)))
                    });
                    wake.send_blocking(()).unwrap();
                    json!(true)
                }
                "aux" => {
                    let fresh = UiMediaStream::new();
                    publish_ui_host_state(&control, &scene, 1, |state| {
                        assert!(state.bind_media(9, NAME, Some(&fresh)))
                    });
                    submit(&fresh, 28, 28, [70, 85, 246, 255], [70, 85, 246, 255]);
                    next = Some(fresh);
                    wake.send_blocking(()).unwrap();
                    json!(true)
                }
                "detach" => {
                    publish_ui_host_state(&control, &scene, 1, |_| {});
                    wake.send_blocking(()).unwrap();
                    json!(true)
                }
                _ => panic!(),
            };
            println!("{}", json!({"command":cmd,"answer":answer}));
            io::stdout().flush().unwrap();
        }
    });
    let spec = UiWindowSpec {
        title: "Cavetto inline video probe".into(),
        width_px: 240.,
        height_px: 320.,
        ..Default::default()
    };
    backend.run_window(spec, host, sink, rx).unwrap();
}
