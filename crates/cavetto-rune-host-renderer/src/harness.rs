//! Spec: docs/specs/rune-backend.md (CON-RUNE-HOST-RENDERER).
//! Standalone offscreen interaction probes using the same view as the window.
//! These frames do not publish to UiHostState, satisfy host.input barriers,
//! or count as evidence of a native window or GPU presentation.

pub mod benchmark;

use super::{node_key, shared_layout, RuneView, SharedHost};
use cavetto_motion::{LayoutSnapshot, MotionDomain};
use cavetto_scene_mutation::{ui_backend::UiEventSink, Scene};
use parking_lot::Mutex;
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use std::{io, ops::Range, sync::Arc};

// Test gestures can exercise hit-testing and queue dispatch but must not
// produce a user gesture origin or authorize a native action.
struct OffscreenSink(Arc<dyn UiEventSink>);

impl UiEventSink for OffscreenSink {
    fn dispatch_events(
        &self,
        generation: u64,
        events: Vec<cavetto_scene_mutation::contract::HostEvent>,
        reply: Option<std::sync::mpsc::Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0.dispatch_events(generation, events, reply)
    }
}

/// CPU-rendered interaction surface for integration tests.
pub struct OffscreenSurface {
    runtime: Runtime<RuneView>,
}

impl OffscreenSurface {
    /// Create the view using a real publication stream and event sink.
    pub fn new(shared: SharedHost, sink: Arc<dyn UiEventSink>, size: (f32, f32)) -> Self {
        let state = RuneView::new(shared, Arc::new(OffscreenSink(sink)));
        let mut runtime = Runtime::new(state, super::view, size, Env::new(false, 1.));
        runtime.set_wheel_glide(false);
        runtime.frame(0.);
        Self { runtime }
    }

    /// The retained Scene incarnation in this test surface.
    pub fn generation(&self) -> u64 {
        self.runtime.state.generation
    }

    /// The same timeline sampled by the adapter.
    pub fn motion(&self) -> Arc<Mutex<MotionDomain>> {
        self.runtime.state.motion()
    }

    /// Sample the latest publication without advancing the application clock.
    pub fn refresh(&mut self) {
        self.runtime.update(|state, tx| {
            state.refresh(true);
            // Cavetto already sampled the timeline. Avoid a second implicit
            // interpolation by the renderer between deterministic samples.
            tx.instant();
        });
        self.runtime.frame(0.);
    }

    /// A CPU raster of the current subtree in RGBA byte order.
    ///
    /// # Errors
    /// Returns an error for unavailable or unsupported offscreen readback.
    pub fn rgba(&mut self) -> io::Result<Vec<u8>> {
        let pixels = self
            .runtime
            .capture_subtree_pixels("cavetto-surface")
            .map_err(io::Error::other)?;
        Ok(pixels.rgba().to_vec())
    }

    /// Unclipped geometry for a mounted, visible node.
    pub fn rect(&self, id: u64) -> Option<[f32; 4]> {
        let key = node_key(self.generation(), id);
        self.runtime
            .elements()
            .into_iter()
            .find(|e| {
                e.key.as_deref() == Some(&key)
                    && !e.exiting
                    && !e.virtual_extent
                    && e.visible[2] > 0.
                    && e.visible[3] > 0.
                    && e.opacity > 0.
                    && e.layer_opacity > 0.
            })
            .map(|e| e.rect)
    }

    /// Measure an explicitly shared node in this layout, without marking the
    /// production host as drawn.
    pub fn shared_layout(
        &self,
        provider: &Scene,
        namespace: u16,
        local_id: u64,
        shared_id: &str,
    ) -> Option<LayoutSnapshot> {
        let (id, endpoint) = shared_layout::resolve(
            &self.runtime.state.scene,
            provider,
            namespace,
            local_id,
            shared_id,
        )?;
        shared_layout::snapshot(endpoint, self.rect(id)?)
    }

    /// Text exposed by the rendered element. Secret editor contents remain hidden.
    pub fn text(&self, id: u64) -> Option<String> {
        let key = node_key(self.generation(), id);
        self.runtime
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(&key) && !e.exiting)
            .and_then(|e| e.text)
    }

    /// Current half-open range measured by the virtual list.
    pub fn visible_rows(&self, id: u64) -> Option<Range<usize>> {
        self.runtime.state.lists.visible(id)
    }

    /// Drive a pointer action through hit-testing and release.
    pub fn click(&mut self, x: f32, y: f32) {
        self.runtime.pointer_down(x, y);
        self.runtime.pointer_up(x, y);
        self.runtime.frame(0.);
    }

    /// Apply wheel deltas in logical points.
    pub fn wheel(&mut self, x: f32, y: f32, dy: f32) {
        self.runtime.wheel(x, y, dy);
        self.runtime.frame(0.);
    }

    /// Ask the focus manager to restore or clear focus.
    pub fn focus(&mut self, id: Option<u64>) {
        let generation = self.generation();
        self.runtime.update(|_, tx| {
            if let Some(id) = id {
                tx.focus(node_key(generation, id), true);
            } else {
                tx.blur();
            }
        });
        self.runtime.frame(0.);
    }

    /// Whether a retained element actually holds focus.
    pub fn focused(&self, id: u64) -> bool {
        let key = node_key(self.generation(), id);
        self.runtime
            .elements()
            .iter()
            .any(|e| e.key.as_deref() == Some(&key) && !e.exiting && e.focused)
    }

    fn keystroke(&mut self, key: Key) {
        let event = KeyEvent {
            key,
            mods: Mods::default(),
        };
        self.runtime.key(event.clone());
        self.runtime.frame(0.);
        self.runtime.key_up(event);
        self.runtime.frame(0.);
    }

    /// Send text to the active editor using the keyboard path.
    pub fn type_text(&mut self, text: &str) {
        self.keystroke(Key::Text(text.into()));
    }

    /// Activate the focused element through the keyboard.
    pub fn enter(&mut self) {
        self.keystroke(Key::Enter);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_scene_mutation::{contract::HostEvent, ui_backend::UiHostState};
    use parking_lot::Condvar;
    use serde_json::json;
    use std::sync::mpsc::Sender;

    #[derive(Default)]
    struct Inputs(Mutex<Vec<HostEvent>>);
    impl UiEventSink for Inputs {
        fn dispatch_native_events(
            &self,
            _: u64,
            _: &Scene,
            _: Vec<HostEvent>,
        ) -> Result<(), String> {
            panic!("test input must not claim user origin")
        }

        fn dispatch_events(
            &self,
            _: u64,
            events: Vec<HostEvent>,
            _: Option<Sender<Result<(), String>>>,
        ) -> Result<(), String> {
            self.0.lock().extend(events);
            Ok(())
        }
    }

    #[test]
    fn offscreen_feedback_is_independent_of_live_frame_counters() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "input", ""]),
                json!(["attr", 2, "width", 120]),
                json!(["attr", 2, "height", 32]),
                json!(["event", 2, "input", true]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "button", ""]),
                json!(["attr", 3, "width", 120]),
                json!(["attr", 3, "height", 32]),
                json!(["attr", 3, "background", "#347099"]),
                json!(["event", 3, "click", true]),
                json!(["insert", 1, 3, null]),
            ])
            .unwrap();
        let shared = Arc::new((
            Mutex::new(UiHostState {
                scene,
                generation: 7,
                ..Default::default()
            }),
            Condvar::new(),
        ));
        let sink = Arc::new(Inputs::default());
        let mut rt = OffscreenSurface::new(shared.clone(), sink.clone(), (180., 120.));
        let initial = rt.rgba().unwrap();
        assert!(initial.chunks_exact(4).any(|p| p[3] > 0));
        rt.click(20., 14.);
        assert!(rt.focused(2));
        rt.type_text("a");
        assert_eq!(rt.text(2).as_deref(), Some("a"));
        assert!(rt.rgba().unwrap() != initial);
        rt.focus(Some(3));
        assert!(rt.focused(3));
        rt.enter();
        let log = sink.0.lock();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].text.as_deref(), Some("a"));
        assert_eq!(log[1].target_node_id, 3);
        drop(log);
        rt.focus(None);
        assert!(!rt.focused(3));
        shared.0.lock().generation = 8;
        rt.refresh();
        assert_eq!(rt.generation(), 8);
        assert_eq!(rt.text(2).as_deref(), Some(""));
        let host = shared.0.lock();
        assert_eq!(host.frame_seq, 0);
        assert_eq!(host.painted_generation, 0);
        assert!(host.painted_scene.is_none());
    }
}
