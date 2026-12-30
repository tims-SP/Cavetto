//! One Rune application per page. The coordinator publishes immutable scenes
//! without ever waiting for a Worker, frame, condition variable or channel.

use cavetto_motion::MotionDomain;
use cavetto_rune_host_renderer::{frame_drawn_with_viewports, view, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{publish_ui_host_state, UiEventSink, UiHostState},
    Scene, WebSurfaces,
};
use parking_lot::{Condvar, Mutex};
#[cfg(not(feature = "static-web"))]
use rune::{col, Cx, El};
use rune::{AppHandle, AppSpec};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::{mpsc::Sender, Arc};
use wasm_bindgen::prelude::*;

/// Host-only subtitle timeline. Keep the bounded parser and timing rules
/// shared with native; neither source bytes nor cues enter the Scene.
#[wasm_bindgen]
pub struct CavettoCaptions(cavetto_host_video::TimedCaptions);

#[wasm_bindgen]
impl CavettoCaptions {
    #[wasm_bindgen(constructor)]
    pub fn new(input: &str) -> Result<CavettoCaptions, JsValue> {
        cavetto_host_video::TimedCaptions::parse(input)
            .map(CavettoCaptions)
            .map_err(|_| JsValue::from_str("Invalid timed captions"))
    }

    /// Only the trusted player, when a cue becomes visible, calls this.
    pub fn prepare_visible_caption(text: &str) -> bool {
        if !needs_han(text) {
            return false;
        }
        js_request_caption_han(cfg!(feature = "static-web"));
        true
    }

    pub fn text_at(&self, position_us: f64) -> Option<String> {
        if !(0.0..=86_400_000_000.0).contains(&position_us) || position_us.fract() != 0.0 {
            return None;
        }
        self.0.text_at(position_us as i64)
    }
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = "__cavettoWebHostOnEvents")]
    fn js_on_host_events(events_json: &str, input: LocalInput);
    #[wasm_bindgen(js_name = "__cavettoWebHostOnFrame")]
    fn js_on_frame_drawn(frame_seq: u64, revision: u64, visible: bool);
    #[wasm_bindgen(js_name = "__cavettoWebHostOnCapture")]
    fn js_on_capture(id: u32, width: u32, height: u32, scale: f32, rgba: &[u8], error: &str);
}

#[wasm_bindgen(module = "/src/han.js")]
extern "C" {
    #[wasm_bindgen(js_name = requestHan)]
    fn js_request_han(static_web: bool, done: JsValue);
    #[wasm_bindgen(js_name = requestCaptionHan)]
    fn js_request_caption_han(static_web: bool);
}

// Match the bundled Han subset in tools/build_han.py. Punctuation already
// covered by Inter (in particular · and …) must not fetch a second face.
fn needs_han(text: &str) -> bool {
    !text.is_ascii() && text.chars().any(|ch| {
        matches!(ch as u32,
            0x4E00..=0x9FEF | 0x3000..=0x3003 | 0x3005..=0x3011 |
            0x3014..=0x301F | 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6 |
            0x203B | 0x3030 | 0x303B | 0x303D)
    })
}

fn request_han(text: &str) -> bool {
    if !needs_han(text) {
        return false;
    }
    // Fonts belong to the page. A generation change during this request
    // must neither revive an old Scene nor lose the one-time registration.
    let done = Closure::once_into_js(|bytes: Vec<u8>| {
        if bytes.is_empty() {
            return;
        }
        if let Ok(current) = page() {
            current.app.update_if(move |_, tx| {
                tx.instant();
                !tx.add_font(bytes).is_empty()
            });
        }
    });
    js_request_han(cfg!(feature = "static-web"), done);
    true
}

type Shared = Arc<(Mutex<UiHostState>, Condvar)>;

const MAX_GENERATION: u64 = (1 << 53) - 1; // Number.MAX_SAFE_INTEGER

fn next_generation(current: u64) -> Result<u64, JsValue> {
    (current < MAX_GENERATION)
        .then(|| current + 1)
        .ok_or_else(|| JsValue::from_str("Web generation exhausted"))
}

#[derive(Default)]
struct Draw {
    effects: [usize; 3],
    render_path: Value,
    viewports: Vec<Value>,
    virtual_lists: Vec<Value>,
}

pub(super) struct Page {
    shared: Shared,
    surfaces: RefCell<WebSurfaces>,
    app: AppHandle<RuneView>,
    last_draw: Rc<RefCell<Draw>>,
    // Only resolved LocalInput handles keep this generation alive, up to
    // their Worker acknowledgements or cancellation. No separate counter.
    editing: RefCell<Weak<u64>>,
    pub(super) motion: Arc<Mutex<MotionDomain>>,
}

impl Page {
    fn current_edit(&self, generation: u64) -> Option<Rc<u64>> {
        self.editing
            .borrow()
            .upgrade()
            .filter(|active| **active == generation)
    }

    fn admit_edit(&self, generation: u64) -> Rc<u64> {
        self.current_edit(generation).unwrap_or_else(|| {
            let active = Rc::new(generation);
            self.editing.replace(Rc::downgrade(&active));
            active
        })
    }

    pub(super) fn refresh(&self, force: bool) {
        self.app.update_if(move |state, tx| {
            tx.instant();
            state.refresh_with_focus(force, tx)
        });
    }

    fn publish(&self, scene: Scene, surfaces: WebSurfaces, generation: u64) {
        self.surfaces.replace(surfaces);
        publish_ui_host_state(&self.shared, &scene, generation, |_| {});
        self.refresh(false);
    }
}

thread_local! {
    static PAGE: RefCell<Option<Rc<Page>>> = const { RefCell::new(None) };
}

pub(super) fn page() -> Result<Rc<Page>, JsValue> {
    PAGE.with_borrow(Clone::clone)
        .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))
}

/// Keep the exact painted Scene until it reaches the command queue. This
/// handle is not serializable and never enters an application or the bridge.
#[wasm_bindgen]
pub struct LocalInput {
    generation: u64,
    origin: Scene,
    chain: Vec<HostEvent>,
    editing: Option<Rc<u64>>,
    on_stale: Option<Box<dyn FnOnce() + Send + Sync>>,
}

#[wasm_bindgen]
impl LocalInput {
    pub fn resolve(&mut self) -> Result<String, JsValue> {
        let runtime = page()?;
        let host = runtime.shared.0.lock();
        if host.generation != self.generation {
            drop(host);
            self.on_stale = None;
            return Err(JsValue::from_str("Stale input revision or binding"));
        }
        if !host.scene.accept_native_input(&self.origin, &mut self.chain) {
            let changed = !host.scene.same_snapshot(&self.origin);
            drop(host);
            if let Some(on_stale) = self.on_stale.take() {
                if changed {
                    on_stale();
                }
            }
            return Err(JsValue::from_str("Stale input revision or binding"));
        }
        drop(host);
        self.on_stale = None;
        let events =
            serde_json::to_string(&self.chain).map_err(|e| JsValue::from_str(&e.to_string()))?;
        if self.editing.is_none()
            && self.chain.first().is_some_and(|event| {
                event.event_type == "input" && event.input_epoch.is_some() && event.text.is_some()
            })
        {
            self.editing = Some(runtime.admit_edit(self.generation));
        }
        Ok(events)
    }
}

struct BrowserInput;

impl BrowserInput {
    fn enqueue(generation: u64, origin: &Scene, chain: Vec<HostEvent>) -> Result<(), String> {
        Self::enqueue_with_retry(generation, origin, chain, None)
    }

    fn enqueue_with_retry(
        generation: u64,
        origin: &Scene,
        mut chain: Vec<HostEvent>,
        on_stale: Option<Box<dyn FnOnce() + Send + Sync>>,
    ) -> Result<(), String> {
        if chain.is_empty() {
            return Ok(());
        }
        // The shared renderer stamps the main application window. Use the
        // same Web identities here as control dispatch and GCP inspection.
        for event in &mut chain {
            event.window_id = "web-main".into();
            if let Some(frame) = event.frame_id.as_mut() {
                frame.insert_str(0, "web-");
            }
        }
        let events = serde_json::to_string(&chain).map_err(|e| e.to_string())?;
        js_on_host_events(
            &events,
            LocalInput {
                generation,
                origin: origin.clone(),
                chain,
                editing: None,
                on_stale,
            },
        );
        Ok(())
    }
}

impl UiEventSink for BrowserInput {
    fn dispatch_range_change(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        Self::enqueue(generation, origin, events)
    }

    fn dispatch_range_change_with_retry(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
        on_stale: Box<dyn FnOnce() + Send + Sync>,
        _on_capacity: Option<&Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<(), String> {
        Self::enqueue_with_retry(generation, origin, events, Some(on_stale))
    }

    fn dispatch_native_events(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        Self::enqueue(generation, origin, events)
    }

    fn dispatch_events(
        &self,
        _generation: u64,
        _events: Vec<HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        // Browser automation dispatches real DOM events and awaits the
        // Worker acknowledgement on the JS side. Blocking here deadlocks it.
        let reason = "Web input requires a painted origin and asynchronous delivery";
        if let Some(sender) = reply {
            let _ = sender.send(Err(reason.into()));
        }
        Err(reason.into())
    }
}

/// Local Reader input stays in the browser. Only the Host receives private
/// article bodies and links. No parser error may echo the selected document.
#[cfg(feature = "static-web")]
#[wasm_bindgen]
pub fn parse_local_feed(input: &[u8]) -> Result<String, JsValue> {
    let feed = cavetto_host_feeds::read_local_feed(input)
        .map_err(|_| JsValue::from_str("Invalid RSS or Atom document"))?;
    serde_json::to_string(&feed.stories)
        .map_err(|_| JsValue::from_str("Could not prepare reading list"))
}

/// Project a local EPUB into plain text, with zero-based chapter starts.
/// The caller must also check the input size before copying it into WASM.
#[cfg(feature = "static-web")]
#[wasm_bindgen]
pub fn parse_local_epub(name: &str, input: &[u8]) -> Result<String, JsValue> {
    use cavetto_host_books::{Book, LIMIT};

    if name.len() > 255
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
        || !name.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.trim().is_empty() && ext.eq_ignore_ascii_case("epub")
        })
    {
        return Err(JsValue::from_str("Invalid local EPUB file name"));
    }
    if input.len() as u64 > LIMIT {
        return Err(JsValue::from_str("EPUB exceeds the 32 MiB input limit"));
    }

    let book = Book::parse(name, input)
        .map_err(|_| JsValue::from_str("Invalid local EPUB document"))?;
    serde_json::to_string(&json!({
        "title": book.title,
        "author": book.author,
        "passages": book.passages,
        "chapters": book.chapters,
    }))
    .map_err(|_| JsValue::from_str("Could not prepare EPUB content"))
}

/// Parse a local OPML proposal without fetching its URLs.
#[cfg(feature = "static-web")]
#[wasm_bindgen]
pub fn preview_local_opml(input: &[u8], catalog: &str) -> Result<String, JsValue> {
    let directory:cavetto_host_feeds::directory::Directory=serde_json::from_str(catalog)
        .map_err(|_| JsValue::from_str("Invalid subscription directory"))?;
    let preview = cavetto_host_feeds::directory::preview_with(input,&directory)
        .map_err(|_| JsValue::from_str("Invalid local OPML document"))?;
    serde_json::to_string(&preview).map_err(|_| JsValue::from_str("Could not prepare OPML preview"))
}

/// Export an application's confirmed directory using the common L2 writer.
#[cfg(feature = "static-web")]
#[wasm_bindgen]
pub fn export_local_opml(catalog: &str, name: &str) -> Result<String, JsValue> {
    let directory: cavetto_host_feeds::directory::Directory = serde_json::from_str(catalog)
        .map_err(|_| JsValue::from_str("Invalid subscription directory"))?;
    let (count,text) = directory.cache().and_then(|cache|cache.export_opml(name))
        .map_err(|_| JsValue::from_str("Could not export subscriptions"))?;
    Ok(serde_json::json!({"count":count,"text":text}).to_string())
}

#[cfg(not(feature = "static-web"))]
fn preview(state: &RuneView, cx: &mut Cx<RuneView>) -> El {
    // Keep Rune's full-window mode so its CPU renderer remains available.
    // The bar is outside the application, but bounds stay viewport-relative.
    col()
        .w_full()
        .h_full()
        .pt(40.0)
        .child(view(state, cx).grow(1.0))
}

#[wasm_bindgen]
pub fn cavetto_web_start(width: f32, height: f32, generation: u64) -> Result<(), JsValue> {
    if PAGE.with_borrow(Option::is_some) {
        return Err(JsValue::from_str("Web host is already running"));
    }
    if !width.is_finite() || width <= 0.0 || !height.is_finite() || height <= 0.0 {
        return Err(JsValue::from_str("Expected nonempty viewport dimensions"));
    }
    if generation == 0 || generation > MAX_GENERATION {
        return Err(JsValue::from_str("Invalid initial Web generation"));
    }
    let shared = Arc::new((
        Mutex::new(UiHostState {
            generation,
            ..Default::default()
        }),
        Condvar::new(),
    ));
    let state = RuneView::new(shared.clone(), Arc::new(BrowserInput));
    state.watch_text(request_han);
    let motion = state.motion();
    let frames = shared.clone();
    let last_draw = Rc::new(RefCell::new(Draw::default()));
    let painted = last_draw.clone();
    #[cfg(feature = "static-web")]
    let mut spec = AppSpec::without_init("Cavetto", (width, height), view);
    #[cfg(not(feature = "static-web"))]
    let mut spec = AppSpec::without_init("Cavetto Web Preview", (width, height), preview);
    spec.setup = Some(RuneView::setup);
    spec.poll = Some(|state, _, tx| state.poll(tx));
    let app = state
        .application(spec)
        // Keep the first application layout and hit geometry on the same
        // font faces as subsequent frames. Rune awaits these during startup.
        .font_url("/pkg/Inter-Regular.ttf")
        .font_url("/pkg/Inter-Medium.ttf")
        .font_url("/pkg/Inter-SemiBold.ttf")
        .on_frame_drawn(move |runtime| {
            let before = frames.0.lock().frame_seq;
            let mut viewports = Vec::new();
            frame_drawn_with_viewports(runtime, Some(&mut viewports));
            let (frame, revision, visible) = {
                let host = frames.0.lock();
                // A generation can retire while a previous draw is pending.
                if host.frame_seq == before {
                    return;
                }
                (
                    host.frame_seq,
                    host.painted_scene_rev,
                    !host.painted_bounds.is_empty(),
                )
            };
            painted.replace(Draw {
                effects: runtime.state.drawn_effects(),
                render_path: runtime.state.render_path(),
                virtual_lists: runtime.state.virtual_list_stats(),
                viewports: viewports
                    .into_iter()
                    .map(|v| json!({"node":v.node,"publicId":v.public_id,"offset":v.offset}))
                    .collect(),
            });
            // The callback may request a snapshot, so release all locks first.
            js_on_frame_drawn(frame, revision, visible);
        });
    PAGE.replace(Some(Rc::new(Page {
        app: app.handle(),
        last_draw,
        editing: RefCell::default(),
        shared,
        motion,
        surfaces: RefCell::default(),
    })));
    if let Err(message) = app.try_run() {
        PAGE.replace(None);
        return Err(JsValue::from_str(&message));
    }
    Ok(())
}

/// Request the live render target through Rune. A canvas may have handed
/// over to WebGPU, or its last texture may already be discarded by the UA.
/// The callback runs on a later turn. Never block the browser UI thread.
#[wasm_bindgen]
pub fn cavetto_web_capture_frame(id: u32) -> Result<(), JsValue> {
    let runtime = page()?;
    let shared = runtime.shared.clone();
    let (generation, scene) = {
        let host = shared.0.lock();
        if host.painted_bounds.is_empty()
            || host.painted_generation != host.generation
            || !host
                .painted_scene
                .as_ref()
                .is_some_and(|paint| paint.same_snapshot(&host.scene))
        {
            return Err(JsValue::from_str("No current Rune frame"));
        }
        (host.generation, host.scene.clone())
    };
    runtime.app.update_if(move |_, tx| {
        tx.capture_frame(move |_: &mut RuneView, result, _| {
            let valid = {
                let host = shared.0.lock();
                host.generation == generation && scene.same_snapshot(&host.scene)
            };
            if !valid {
                js_on_capture(id, 0, 0, 0., &[], "The captured scene has retired");
                return;
            }
            match result {
                Ok(frame) => {
                    js_on_capture(id, frame.width, frame.height, frame.scale, &frame.rgba, "")
                }
                Err(reason) => {
                    js_on_capture(id, 0, 0, 0., &[], &format!("Frame readback: {reason:?}"))
                }
            };
        });
        false
    });
    Ok(())
}

#[wasm_bindgen]
pub fn cavetto_web_validate_batches(batches_json: &str, reset: bool) -> Result<(), JsValue> {
    let batches: Vec<Value> = serde_json::from_str(batches_json)
        .map_err(|e| JsValue::from_str(&format!("invalid candidate batches: {e}")))?;
    let runtime = page()?;
    let (mut scene, mut surfaces) = if reset {
        // Initial load also validates from empty. Only an existing scene
        // needs a new generation, checked before the old workers retire.
        let host = runtime.shared.0.lock();
        if host.scene.root_id().is_some() {
            next_generation(host.generation)?;
        }
        (Scene::default(), WebSurfaces::default())
    } else {
        (
            runtime.shared.0.lock().scene.clone(),
            runtime.surfaces.borrow().clone(),
        )
    };
    for batch in batches {
        surfaces
            .commit(&mut scene, &batch)
            .map_err(|e| JsValue::from_str(&format!("invalid candidate scene: {e}")))?;
    }
    if scene.root_id().is_none() {
        return Err(JsValue::from_str("candidate scene has no root"));
    }
    Ok(())
}

#[wasm_bindgen]
pub fn cavetto_web_commit_batch(batch_json: &str) -> Result<String, JsValue> {
    let batch: Value = serde_json::from_str(batch_json)
        .map_err(|e| JsValue::from_str(&format!("invalid mutation batch: {e}")))?;
    let runtime = page()?;
    let (mut scene, generation) = {
        let host = runtime.shared.0.lock();
        (host.scene.clone(), host.generation)
    };
    let mut surfaces = runtime.surfaces.borrow().clone();
    surfaces
        .commit(&mut scene, &batch)
        .map_err(|e| JsValue::from_str(&format!("scene commit failed: {e}")))?;
    let receipt = json!({
        "ok":true, "sceneRevision":scene.revision(), "nodeCount":scene.node_count(),
        "operations":scene.operations(), "motionSeq":scene.motion_seq(),
    });
    runtime.publish(scene, surfaces, generation);
    Ok(receipt.to_string())
}

#[wasm_bindgen]
pub fn cavetto_web_reset_scene() -> Result<String, JsValue> {
    let runtime = page()?;
    let generation = next_generation(runtime.shared.0.lock().generation)?;
    // Keep lifetime counters but retire all draw state until the new paint.
    runtime.last_draw.replace(Draw::default());
    runtime.publish(Scene::default(), WebSurfaces::default(), generation);
    Ok(json!({ "ok":true, "sceneRevision":0 }).to_string())
}

fn current_draw(host: &UiHostState) -> bool {
    host.painted_generation == host.generation
        && host
            .painted_scene
            .as_ref()
            .is_some_and(|paint| paint.same_snapshot(&host.scene))
}

/// Pass false for geometry polling. The default includes both trees.
#[wasm_bindgen]
pub fn cavetto_web_snapshot(include_tree: Option<bool>) -> Result<String, JsValue> {
    let runtime = page()?;
    let motion = runtime.motion.lock().snapshot();
    let host = runtime.shared.0.lock();
    let scene = &host.scene;
    let current = current_draw(&host);
    // Rune can repaint the edited field on the old revision before the app
    // answers. Its controls cannot yet supply a fresh hit. Once the app
    // publishes, current_draw still requires the new revision to be painted.
    let editing = runtime.current_edit(host.generation).is_some();
    let actionable = current && !editing;
    let empty = Default::default();
    let bounds = if actionable {
        &host.painted_bounds
    } else {
        &empty
    };
    let focus = host.painted_focused.filter(|_| current);
    let draw = runtime.last_draw.borrow();
    let viewports = if actionable {
        draw.viewports.as_slice()
    } else {
        &[]
    };
    let collapsed = if actionable {
        host.collapsed_layout()
            .collect::<std::collections::BTreeMap<_, _>>()
    } else {
        Default::default()
    };
    let mut report = json!({
        "ok":true, "sceneRevision":scene.revision(), "nodeCount":scene.node_count(),
        "operations":scene.operations(), "frameSeq":host.frame_seq, "focusedNode":focus,
        "generation":host.generation, "boundsByNode":bounds, "motion":motion,
        "collapsedBounds":collapsed, "editPending":editing,
        "scrollViewports":viewports, "mediaSlots":crate::media_slots(&host),
    });
    if include_tree.unwrap_or(true) {
        let captured_ns = web_sys::window()
            .and_then(|window| window.performance())
            .map(|clock| (clock.now() * 1_000_000.0) as u64)
            .ok_or_else(|| JsValue::from_str("Browser timing is unavailable"))?;
        report["gcp"] = scene
            .to_gcp_snapshot(
                "cavetto-rune-web-host",
                &format!("web-app-{}", host.generation),
                "web-main",
                "web-win-1",
                "web-events",
                host.frame_seq,
                captured_ns,
                bounds,
                focus,
            )
            .unwrap_or(Value::Null);
        report["sceneSnapshot"] = scene.snapshot().unwrap_or(Value::Null);
        #[cfg(feature = "static-web")]
        {
            let runs = bounds.keys().filter_map(|&id| {
                let text = scene.plain_text_children(id)?;
                (!text.trim().is_empty()).then(|| format!("scene:{id}:rev:{}", scene.revision()))
            });
            report["plainTextRuns"] = json!(runs.collect::<Vec<_>>());
        }
    }
    Ok(report.to_string())
}

#[wasm_bindgen]
pub fn cavetto_web_render_stats() -> Result<String, JsValue> {
    let runtime = page()?;
    let memory = runtime.app.memory().map(|memory| {
        json!({
            "logicalGpuBytes":memory.gpu_bytes(),
            "estimatedCpuBytes":memory.total_cpu_bytes(),
            "gpuDeviceActive":memory.gpu.is_some(),
        })
    });
    let host = runtime.shared.0.lock();
    let frame = host.frame_seq;
    let draw = runtime.last_draw.borrow();
    // Only this publication's layout can supply list offsets.
    let virtual_lists = if current_draw(&host) {
        draw.virtual_lists.as_slice()
    } else {
        &[]
    };
    let [content, backdrop, group] = draw.effects;
    Ok(
        json!({"ok":true,"backend":"rune","drawn_frames":frame,"memory":memory,
              "render_path":draw.render_path,"virtual_lists":virtual_lists,
              "generation":host.painted_generation,"revision":host.painted_scene_rev,
              "visible_scene_nodes":host.painted_bounds.len(),
              "drawn_content_blur_nodes":content,
              "drawn_backdrop_blur_nodes":backdrop,
              "drawn_group_opacity_nodes":group,
              "presentedAt":Value::Null})
        .to_string(),
    )
}
