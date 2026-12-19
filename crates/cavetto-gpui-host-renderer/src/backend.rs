//! GPUI Backend Implementation of `cavetto_scene_mutation::ui_backend::UiBackendHost`.
//! Encapsulates `RootHostView`, `gpui`, `gpui_platform`, and `gpui_ios`
//! so Core and `cavetto-dev-host` stay free of any direct GPUI coupling.

use crate::host_state::{FrameCaptureBackend, HostStateTable, NativeFrameCapture};
use crate::renderer::{render_scene_tree, EventDispatcherFn};
use cavetto_scene_mutation::contract::HostEvent;
use cavetto_scene_mutation::ui_backend::{
    UiBackendHost, UiBackendIdentity, UiDispatchResult, UiEventSink, UiHostState, UiInputAnchor,
    UiInputJob, UiMotionCommand, UiWindowSpec,
};
use cavetto_scene_mutation::Scene;
use gpui::{
    canvas, div, point, prelude::*, px, App, Bounds, Context, KeyDownEvent, KeyUpEvent,
    Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, Window, WindowOptions,
};
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use gpui::{size, WindowBounds};
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::Arc;
use web_time::Instant;

#[derive(Default)]
struct ActiveDispatchCapture {
    routed_node_id: Option<u64>,
    routed_public_id: Option<String>,
    listener_invoked: bool,
    // One host action can synchronously deliver many keys from the same
    // painted tree. Admit that input together before the next Scene commit.
    batch: Option<(Arc<dyn UiEventSink>, u64, Vec<HostEvent>)>,
}

pub struct RootHostView {
    pub host_state: Rc<RefCell<HostStateTable>>,
    pub shared: Arc<(Mutex<UiHostState>, Condvar)>,
    pub event_sink: Arc<dyn UiEventSink>,
    active_capture: Rc<RefCell<Option<ActiveDispatchCapture>>>,
    active_generation: u64,
}

fn parse_gpui_modifiers(val: Option<&Value>) -> Modifiers {
    let mut mods = Modifiers::default();
    if let Some(obj) = val.and_then(Value::as_object) {
        mods.shift = obj.get("shift").and_then(Value::as_bool).unwrap_or(false);
        mods.control = obj
            .get("control")
            .or_else(|| obj.get("ctrl"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        mods.alt = obj
            .get("alt")
            .or_else(|| obj.get("option"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        mods.platform = obj
            .get("platform")
            .or_else(|| obj.get("meta"))
            .or_else(|| obj.get("cmd"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }
    mods
}

impl RootHostView {
    pub fn new(
        shared: Arc<(Mutex<UiHostState>, Condvar)>,
        event_sink: Arc<dyn UiEventSink>,
        wake_rx: async_channel::Receiver<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (motion_rx_opt, host_input_rx_opt) = {
            let mut g = shared.0.lock();
            (g.motion_rx.take(), g.host_input_rx.take())
        };
        let view = Self {
            host_state: Rc::new(RefCell::new(HostStateTable::new())),
            shared,
            event_sink,
            active_capture: Rc::new(RefCell::new(None)),
            active_generation: 0,
        };
        cx.spawn(async move |this, cx| {
            while let Ok(()) = wake_rx.recv().await {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        if let Some(host_input_rx) = host_input_rx_opt {
            let shared_hi = view.shared.clone();
            let hs_hi = view.host_state.clone();
            let cap_hi = view.active_capture.clone();
            cx.spawn_in(window, async move |_this, cx| {
                while let Ok(job) = host_input_rx.recv().await {
                    let shared_c = shared_hi.clone();
                    let hs_c = hs_hi.clone();
                    let cap_c = cap_hi.clone();
                    let updated = cx.update(|window, cx| {
                        execute_host_input_on_window(&shared_c, &hs_c, &cap_c, job, window, cx);
                    });
                    if updated.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        if let Some(motion_rx) = motion_rx_opt {
            cx.spawn(async move |this, cx| {
                while let Ok(cmd) = motion_rx.recv().await {
                    let ok = this.update(cx, |view, cx| {
                        let scene = view.shared.0.lock().scene.clone();
                        let mut hs = view.host_state.borrow_mut();
                        hs.sync_with_scene(&scene, cx);
                        match cmd {
                            UiMotionCommand::Snapshot { reply } => {
                                let _ = reply.send(Ok(json!({
                                    "snapshot": hs.motion_domain.snapshot(),
                                    "presentation": hs.motion_domain.presentation_snapshot(),
                                })));
                            }
                            UiMotionCommand::Graph { reply } => {
                                let _ = reply
                                    .send(Ok(json!({ "graph": hs.motion_domain.graph_view() })));
                            }
                            UiMotionCommand::Trace { limit, reply } => {
                                let lim = if limit == 0 { None } else { Some(limit) };
                                let _ = reply.send(Ok(json!({
                                    "events": hs.motion_domain.trace_events(lim),
                                    "stats": hs.motion_domain.trace_stats(),
                                })));
                            }
                            UiMotionCommand::SetMode { mode, reply } => {
                                let parsed = match mode.trim().to_ascii_lowercase().as_str() {
                                    "live" | "live_debug" => Ok(cavetto_motion::ClockMode::LiveDebug),
                                    "deterministic" | "deterministic_test" | "virtual" => {
                                        Ok(cavetto_motion::ClockMode::DeterministicTest)
                                    }
                                    "profile" | "performance_profiling" | "perf" => {
                                        Ok(cavetto_motion::ClockMode::PerformanceProfiling)
                                    }
                                    _ => Err(format!("unknown clock mode '{mode}'")),
                                };
                                match parsed {
                                    Ok(m) => {
                                        hs.motion_domain.clock.set_mode(m);
                                        cx.notify();
                                        let _ =
                                            reply.send(Ok(json!({ "clock": hs.motion_domain.clock })));
                                    }
                                    Err(e) => {
                                        let _ = reply.send(Err(e));
                                    }
                                }
                            }
                            UiMotionCommand::ResetClock {
                                start_us,
                                mode,
                                reply,
                            } => {
                                let parsed = if mode.trim().is_empty() {
                                    None
                                } else {
                                    match mode.trim().to_ascii_lowercase().as_str() {
                                        "live" | "live_debug" => {
                                            Some(cavetto_motion::ClockMode::LiveDebug)
                                        }
                                        "deterministic" | "deterministic_test" | "virtual" => {
                                            Some(cavetto_motion::ClockMode::DeterministicTest)
                                        }
                                        "profile" | "performance_profiling" | "perf" => {
                                            Some(cavetto_motion::ClockMode::PerformanceProfiling)
                                        }
                                        _ => None,
                                    }
                                };
                                hs.motion_domain.clock.reset(start_us, parsed);
                                cx.notify();
                                let _ = reply.send(Ok(json!({ "clock": hs.motion_domain.clock })));
                            }
                            UiMotionCommand::Advance { delta_ms, reply } => {
                                if hs.motion_domain.clock.mode
                                    != cavetto_motion::ClockMode::DeterministicTest
                                {
                                    let _ = reply.send(Err(
                                        "clock.advance requires DeterministicTest mode".into(),
                                    ));
                                } else {
                                    let pres = hs.motion_domain.advance_ms(delta_ms);
                                    cx.notify();
                                    let _ = reply.send(Ok(json!({
                                        "clock": hs.motion_domain.clock,
                                        "snapshot": hs.motion_domain.snapshot(),
                                        "presentation": pres,
                                    })));
                                }
                            }
                            UiMotionCommand::StepFrame { dt_ms, reply } => {
                                if hs.motion_domain.clock.mode
                                    != cavetto_motion::ClockMode::DeterministicTest
                                {
                                    let _ = reply.send(Err(
                                        "clock.step_frame requires DeterministicTest mode".into(),
                                    ));
                                } else {
                                    let pres = hs.motion_domain.step_frame(dt_ms);
                                    cx.notify();
                                    let _ = reply.send(Ok(json!({
                                        "clock": hs.motion_domain.clock,
                                        "snapshot": hs.motion_domain.snapshot(),
                                        "presentation": pres,
                                    })));
                                }
                            }
                            UiMotionCommand::Evaluate { spec, reply } => {
                                match serde_json::from_value::<cavetto_motion::MotionSpec>(spec) {
                                    Ok(parsed) => {
                                        let report = cavetto_motion::MotionEvaluator::evaluate(
                                            &parsed,
                                            &hs.motion_domain.snapshot(),
                                            &hs.motion_domain.presentation_snapshot(),
                                            &hs.motion_domain.trace_events(None),
                                        );
                                        let _ = reply.send(Ok(json!({ "report": report })));
                                    }
                                    Err(e) => {
                                        let _ = reply.send(Err(format!("invalid MotionSpec: {e}")));
                                    }
                                }
                            }
                            UiMotionCommand::ReplayTrajectory { steps, reply } => {
                                if let Some(arr) = steps.as_array() {
                                    for step in arr {
                                        let kind =
                                            step.get("kind").and_then(Value::as_str).unwrap_or("");
                                        match kind {
                                            "scroll_register" => {
                                                let id = step
                                                    .get("scrollId")
                                                    .and_then(Value::as_str)
                                                    .unwrap_or("main-scroll");
                                                let vw = step
                                                    .get("viewportWidth")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(400.0)
                                                    as f32;
                                                let vh = step
                                                    .get("viewportHeight")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(600.0)
                                                    as f32;
                                                let cw = step
                                                    .get("contentWidth")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(400.0)
                                                    as f32;
                                                let ch = step
                                                    .get("contentHeight")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(1200.0)
                                                    as f32;
                                                let mut st = cavetto_motion::ScrollState::new(
                                                    id,
                                                    cavetto_motion::ScrollAxis::Vertical,
                                                    [vw, vh],
                                                    [cw, ch],
                                                );
                                                if let Some(pid) = step
                                                    .get("parentScrollId")
                                                    .and_then(Value::as_str)
                                                {
                                                    st.parent_scroll_id = Some(pid.to_string());
                                                }
                                                hs.motion_domain.scroll_coordinator.register(st);
                                            }
                                            "pointer_down" => {
                                                let owner = step
                                                    .get("targetId")
                                                    .and_then(Value::as_str)
                                                    .unwrap_or("main-scroll");
                                                let x = step
                                                    .get("x")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(0.0)
                                                    as f32;
                                                let y = step
                                                    .get("y")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(0.0)
                                                    as f32;
                                                let now_us = hs.motion_domain.clock.now_us;
                                                hs.motion_domain.pointer_arbitrator.begin_drag(
                                                    owner,
                                                    "scroll_drag",
                                                    [x, y],
                                                    now_us,
                                                );
                                            }
                                            "pointer_move" => {
                                                let owner = step
                                                    .get("targetId")
                                                    .and_then(Value::as_str)
                                                    .unwrap_or("main-scroll");
                                                let x = step
                                                    .get("x")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(0.0)
                                                    as f32;
                                                let y = step
                                                    .get("y")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(0.0)
                                                    as f32;
                                                let dt_ms = step
                                                    .get("dtMs")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(16.667);
                                                hs.motion_domain.advance_ms(dt_ms);
                                                let now_us = hs.motion_domain.clock.now_us;
                                                let delta = hs
                                                    .motion_domain
                                                    .pointer_arbitrator
                                                    .move_drag([x, y], now_us);
                                                let vel = hs.motion_domain.pointer_arbitrator.velocity;
                                                hs.motion_domain
                                                    .scroll_coordinator
                                                    .apply_drag(owner, delta, vel);
                                            }
                                            "pointer_up" => {
                                                let owner = step
                                                    .get("targetId")
                                                    .and_then(Value::as_str)
                                                    .unwrap_or("main-scroll");
                                                let dt_ms = step
                                                    .get("dtMs")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(16.667);
                                                hs.motion_domain.advance_ms(dt_ms);
                                                let now_us = hs.motion_domain.clock.now_us;
                                                let vel = hs
                                                    .motion_domain
                                                    .pointer_arbitrator
                                                    .end_drag(now_us);
                                                hs.motion_domain
                                                    .scroll_coordinator
                                                    .release(owner, vel);
                                            }
                                            "step_ms" => {
                                                let dt_ms = step
                                                    .get("dtMs")
                                                    .and_then(Value::as_f64)
                                                    .unwrap_or(16.667);
                                                hs.motion_domain.advance_ms(dt_ms);
                                            }
                                            _ => {}
                                        }
                                    }
                                    cx.notify();
                                    let _ = reply.send(Ok(json!({
                                        "snapshot": hs.motion_domain.snapshot(),
                                        "presentation": hs.motion_domain.presentation_snapshot(),
                                    })));
                                } else {
                                    let _ = reply
                                        .send(Err("trajectory requires array of steps".into()));
                                }
                            }
                            UiMotionCommand::RenderStats { reply } => {
                                let _ = reply.send(Ok(hs.compositor_telemetry_snapshot()));
                            }
                            UiMotionCommand::SetBlurOverride { algorithm, reply } => {
                                match hs.set_blur_algorithm_override(&algorithm) {
                                    Ok(active) => {
                                        cx.notify();
                                        let _ = reply.send(Ok(json!({
                                            "active_blur_override": active,
                                            "telemetry": hs.compositor_telemetry_snapshot(),
                                        })));
                                    }
                                    Err(e) => {
                                        let _ = reply.send(Err(e));
                                    }
                                }
                            }
                        }
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        view
    }
}

fn execute_host_input_on_window(
    shared: &Arc<(Mutex<UiHostState>, Condvar)>,
    host_state: &Rc<RefCell<HostStateTable>>,
    active_capture: &Rc<RefCell<Option<ActiveDispatchCapture>>>,
    job: UiInputJob,
    window: &mut Window,
    cx: &mut App,
) {
    let req = &job.req;
    let result = (|| -> Result<UiDispatchResult, String> {
        let scene = shared
            .0
            .lock()
            .painted_input_scene(job.generation, req.target_id.is_some())?;

        let resolved_point: Option<[f32; 2]> = if let Some(ref tid) = req.target_id {
            let matches: Vec<u64> = scene
                .nodes()
                .iter()
                .filter_map(|(&id, node)| {
                    let pub_id = cavetto_scene_mutation::contract::extract_public_id(&node.attrs);
                    if pub_id.as_deref() == Some(tid.as_str()) {
                        Some(id)
                    } else {
                        None
                    }
                })
                .collect();
            if matches.is_empty() {
                return Err(format!("NODE_NOT_FOUND: id='{tid}'"));
            }
            if matches.len() > 1 && !req.allow_ambiguous {
                return Err(format!(
                    "AMBIGUOUS_LOCATOR: {} nodes match public id '{tid}'",
                    matches.len()
                ));
            }
            let nid = matches[0];
            let hs = host_state.borrow();
            let b = hs.bounds_by_node.get(&nid).ok_or_else(|| {
                format!("ELEMENT_NOT_LAID_OUT: id='{tid}' has no layout bounds")
            })?;
            if b.width <= 0.0 || b.height <= 0.0 {
                return Err(format!(
                    "ELEMENT_NOT_LAID_OUT: id='{tid}' has non-positive bounds ({}x{})",
                    b.width, b.height
                ));
            }
            let (ax, ay) = match req.anchor {
                UiInputAnchor::Center => (b.x + b.width * 0.5, b.y + b.height * 0.5),
                UiInputAnchor::TopLeft => (b.x + 1.0, b.y + 1.0),
                UiInputAnchor::Top => (b.x + b.width * 0.5, b.y + 1.0),
                UiInputAnchor::TopRight => (b.x + b.width - 1.0, b.y + 1.0),
                UiInputAnchor::Left => (b.x + 1.0, b.y + b.height * 0.5),
                UiInputAnchor::Right => (b.x + b.width - 1.0, b.y + b.height * 0.5),
                UiInputAnchor::BottomLeft => (b.x + 1.0, b.y + b.height - 1.0),
                UiInputAnchor::Bottom => (b.x + b.width * 0.5, b.y + b.height - 1.0),
                UiInputAnchor::BottomRight => (b.x + b.width - 1.0, b.y + b.height - 1.0),
            };
            let [ox, oy] = req.offset.unwrap_or([0.0, 0.0]);
            Some([ax + ox, ay + oy])
        } else {
            req.point
        };

        let modifiers = parse_gpui_modifiers(req.modifiers.as_ref());
        *active_capture.borrow_mut() = Some(ActiveDispatchCapture::default());

        let dispatch_click = |window: &mut Window, cx: &mut App, pt: [f32; 2], count: usize| {
            let pos = point(px(pt[0]), px(pt[1]));
            let _ = window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: pos,
                    pressed_button: None,
                    modifiers,
                }),
                cx,
            );
            let _ = window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: pos,
                    modifiers,
                    click_count: count,
                    first_mouse: false,
                }),
                cx,
            );
            let _ = window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: pos,
                    modifiers,
                    click_count: count,
                }),
                cx,
            );
        };

        let dispatch_key = |window: &mut Window, cx: &mut App, ks: Keystroke| {
            let _ = window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: ks.clone(),
                    is_held: false,
                    prefer_character_input: ks.key_char.is_some(),
                }),
                cx,
            );
            let _ = window.dispatch_event(
                PlatformInput::KeyUp(KeyUpEvent { keystroke: ks }),
                cx,
            );
        };

        let dispatch_res: Result<(), String> = (|| {
            match req.action.as_str() {
                "click" | "toggle" | "change" => {
                    let pt = resolved_point
                        .ok_or_else(|| "host.input requires targetId or point".to_string())?;
                    let count = req.click_count.unwrap_or(1).max(1);
                    dispatch_click(window, cx, pt, count);
                }
                "double_click" => {
                    let pt = resolved_point
                        .ok_or_else(|| "host.input requires targetId or point".to_string())?;
                    dispatch_click(window, cx, pt, 1);
                    dispatch_click(window, cx, pt, 2);
                }
                "pointer_down" => {
                    let pt = resolved_point
                        .ok_or_else(|| "pointer_down requires targetId or point".to_string())?;
                    let pos = point(px(pt[0]), px(pt[1]));
                    let _ = window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: pos,
                            pressed_button: None,
                            modifiers,
                        }),
                        cx,
                    );
                    let _ = window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position: pos,
                            modifiers,
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                }
                "pointer_move" => {
                    let pt = resolved_point
                        .ok_or_else(|| "pointer_move requires targetId or point".to_string())?;
                    let _ = window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: point(px(pt[0]), px(pt[1])),
                            pressed_button: None,
                            modifiers,
                        }),
                        cx,
                    );
                }
                "pointer_up" => {
                    let pt = resolved_point
                        .ok_or_else(|| "pointer_up requires targetId or point".to_string())?;
                    let _ = window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position: point(px(pt[0]), px(pt[1])),
                            modifiers,
                            click_count: 1,
                        }),
                        cx,
                    );
                }
                "type" | "input" => {
                    if let Some(pt) = resolved_point {
                        dispatch_click(window, cx, pt, 1);
                    }
                    if let Some(txt) = req.value.as_ref().and_then(Value::as_str) {
                        for ch in txt.chars() {
                            let ks = if ch == '\n' || ch == '\r' {
                                Keystroke {
                                    modifiers,
                                    key: "enter".to_string(),
                                    key_char: None,
                                }
                            } else {
                                let s = ch.to_string();
                                Keystroke {
                                    modifiers,
                                    key: s.clone(),
                                    key_char: Some(s),
                                }
                            };
                            dispatch_key(window, cx, ks);
                        }
                    }
                }
                "key_down" => {
                    let key_name = req
                        .value
                        .as_ref()
                        .and_then(Value::as_str)
                        .unwrap_or("enter")
                        .to_string();
                    let key_char = if key_name.chars().count() == 1
                        && !modifiers.control
                        && !modifiers.platform
                    {
                        Some(key_name.clone())
                    } else {
                        None
                    };
                    dispatch_key(
                        window,
                        cx,
                        Keystroke {
                            modifiers,
                            key: key_name,
                            key_char,
                        },
                    );
                }
                "dismiss" => {
                    if let Some(pt) = resolved_point {
                        dispatch_click(window, cx, pt, 1);
                    } else {
                        dispatch_key(
                            window,
                            cx,
                            Keystroke {
                                modifiers,
                                key: "escape".to_string(),
                                key_char: None,
                            },
                        );
                    }
                }
                "scroll" => {
                    let pt = resolved_point
                        .ok_or_else(|| "scroll requires targetId or point".to_string())?;
                    let [dx, dy] = req.scroll_delta.unwrap_or([0.0, -40.0]);
                    let _ = window.dispatch_event(
                        PlatformInput::Scroll(ScrollEvent {
                            position: point(px(pt[0]), px(pt[1])),
                            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                            modifiers,
                            touch_phase: TouchPhase::Moved,
                            source: ScrollSource::Pointer,
                        }),
                        cx,
                    );
                }
                other => {
                    return Err(format!(
                        "INVALID_ARGUMENT: unsupported host.input action '{other}'"
                    ));
                }
            }
            Ok(())
        })();

        let cap = active_capture.borrow_mut().take().unwrap_or_default();
        dispatch_res?;

        let mut js_replies = Vec::new();
        if let Some((sink, generation, events)) = cap.batch {
            let (reply, rx) = mpsc::channel();
            sink.dispatch_events(generation, events, Some(reply))?;
            js_replies.push(rx);
        }
        let focus_node_id = host_state.borrow().focused_node;
        Ok(UiDispatchResult {
            resolved_point,
            routed_node_id: cap.routed_node_id,
            routed_public_id: cap.routed_public_id,
            listener_invoked: cap.listener_invoked,
            focus_node_id,
            js_replies,
        })
    })();
    let _ = job.reply.send(result);
}

impl gpui::Render for RootHostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_entry = Instant::now();
        let (scene, render_gen, pending_timing) = {
            let mut g = self.shared.0.lock();
            let sc = g.scene.clone();
            let pt = g.take_render_timing();
            (sc, g.generation.max(1), pt)
        };
        if self.active_generation != render_gen {
            // A reloaded app can reuse all the previous local ids.
            if self.active_generation != 0 {
                let mut hs = self.host_state.borrow_mut();
                let mut next = HostStateTable::with_environment(hs.environment.clone());
                next.frame_seq = hs.frame_seq;
                *hs = next;
            }
            self.active_generation = render_gen;
        }
        let render_rev = scene.revision();
        let scene_painted = scene.clone();
        let sink = self.event_sink.clone();
        let input_scene = scene.clone();
        let input_shared = self.shared.clone();
        let capture = self.active_capture.clone();
        let dispatcher: EventDispatcherFn = Rc::new(move |chain| {
            let mut cap_guard = capture.borrow_mut();
            if let Some(ref mut cap) = *cap_guard {
                if let Some(first) = chain.first() {
                    if cap.routed_node_id.is_none() {
                        cap.routed_node_id = Some(first.target_node_id);
                        cap.routed_public_id = first.public_id.clone();
                    }
                }
                cap.listener_invoked = true;
                let batch = cap
                    .batch
                    .get_or_insert_with(|| (sink.clone(), render_gen, Vec::new()));
                batch.2.extend(chain);
            } else {
                if sink.dispatch_native_events(render_gen, &input_scene, chain).is_err() {
                    input_shared.0.lock().failed_dispatches += 1;
                }
            }
        });

        let tree = render_scene_tree(
            &scene,
            self.host_state.clone(),
            "main".to_string(),
            dispatcher,
            window,
            cx,
        );
        let render_body_us = render_entry.elapsed().as_micros() as u64;

        let shared_paint = self.shared.clone();
        let hs_paint = self.host_state.clone();
        let frame_sync_overlay = canvas(
            |_, _, _| {},
            move |_bounds: Bounds<_>, _, _window, _cx| {
                let mut hs = hs_paint.borrow_mut();
                hs.frame_seq += 1;
                let bounds = hs.bounds_by_node.clone();
                let painted_bounds = bounds.clone();
                let local = hs.local_bounds_by_node.clone();
                let transforms = hs.transforms_2d();
                let (lock, cv) = &*shared_paint;
                let mut g = lock.lock();
                if render_gen != g.generation {
                    return;
                }
                let now = Instant::now();
                g.last_paint_gap_us = g
                    .last_paint_at
                    .replace(now)
                    .map(|prev| now.duration_since(prev).as_micros() as u64);
                let retired = (
                    std::mem::replace(&mut g.bounds_by_node, bounds),
                    std::mem::replace(&mut g.local_bounds_by_node, local),
                    std::mem::replace(&mut g.transforms_by_node, transforms),
                    std::mem::replace(&mut g.painted_bounds, painted_bounds),
                    g.painted_scene.replace(scene_painted.clone()),
                );
                g.focused_node = hs.focused_node;
                g.painted_focused = hs.focused_node;
                g.frame_seq = hs.frame_seq;
                g.painted_scene_rev = render_rev;
                g.painted_generation = render_gen;
                if g.first_frame_ms.is_none() {
                    if let Some(started) = g.started_at {
                        g.first_frame_ms =
                            Some((started.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0);
                    }
                }
                if let Some((t0, t0_t1, dispatch)) = pending_timing {
                    g.last_timing_dispatch = dispatch;
                    g.last_t2_to_t3_us = render_body_us;
                    let t0_t3 = t0.elapsed().as_micros() as u64;
                    let t1_t2 = render_entry
                        .duration_since(t0)
                        .as_micros()
                        .saturating_sub(t0_t1 as u128) as u64;
                    g.last_t0_to_t1_us = t0_t1;
                    g.last_t1_to_t2_us = t1_t2;
                    g.last_t0_to_t3_us = t0_t3;
                    g.last_timing_rev = render_rev;
                }
                drop(g);
                cv.notify_all();
                drop(retired);
            },
        )
        .absolute()
        .inset_0()
        .size_full();

        div()
            .size_full()
            .relative()
            .child(tree)
            .child(frame_sync_overlay)
    }
}

/// Official Zed GPUI (`v1.30.2`) UI backend implementation across Desktop, iOS, and Android.
#[derive(Debug, Default, Clone, Copy)]
pub struct GpuiUiBackend {
    application_id: Option<&'static str>,
}

impl GpuiUiBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Associate desktop windows with the host's installed application entry.
    /// An untrusted app cannot supply the desktop identity.
    pub fn for_application(application_id: &'static str) -> Self {
        Self { application_id: Some(application_id) }
    }
}

#[cfg(target_os = "linux")]
fn display_candidates(
    mut environment: gpui::GraphicalEnvironment,
    prefer_wayland: bool,
) -> Vec<gpui::GraphicalEnvironment> {
    let mut candidates = Vec::with_capacity(2);
    if let Some(display) = environment.wayland_display.take().filter(|s| !s.is_empty()) {
        let mut wayland = environment.clone();
        wayland.wayland_display = Some(display);
        candidates.push(wayland);
    }
    if environment.x11_display.as_ref().is_some_and(|s| !s.is_empty()) {
        environment.activation_token = None;
        candidates.push(environment);
    }
    if !prefer_wayland {
        candidates.reverse();
    }
    candidates
}

/// GPUI's initial windowed connection panics on an unreachable display.
/// Use the fallible switch API and create no window until a real connection
/// succeeds. Retain X11 preference for development captures and input tools.
#[cfg(target_os = "linux")]
fn run_on_display(
    prefer_wayland: bool,
    failure: Rc<RefCell<Option<String>>>,
    open: impl FnOnce(&mut App) + 'static,
) {
    use gpui::{GraphicalEnvironment, WindowingModes, WindowingRequest};
    let mut environment = GraphicalEnvironment::detect();
    environment.activation_token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
    let candidates = display_candidates(environment, prefer_wayland);
    if candidates.is_empty() {
        *failure.borrow_mut() = Some("A running Wayland or X11 desktop is required".into());
        return;
    }
    let modes = WindowingModes::HEADLESS | WindowingModes::WAYLAND | WindowingModes::X11;
    gpui_platform::linux(modes)
        .with_windowing(WindowingRequest::Headless)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                let mut errors = Vec::new();
                for environment in candidates {
                    let request = WindowingRequest::Windowed(environment);
                    match cx.update(|cx| cx.request_windowing(request)).await {
                        Ok(()) => {
                            cx.update(open);
                            return;
                        }
                        Err(error) => errors.push(format!("{error:#}")),
                    }
                }
                *failure.borrow_mut() = Some(format!(
                    "Cannot connect to the desktop. Check DISPLAY or WAYLAND_DISPLAY. {}",
                    errors.join(". ")
                ));
                cx.update(|cx| cx.quit());
            }).detach();
        });
}

impl UiBackendHost for GpuiUiBackend {
    fn identity(&self) -> UiBackendIdentity {
        let impl_name = if cfg!(target_os = "android") {
            "official-zed-v1.30.2-gpui_android"
        } else if cfg!(target_os = "ios") {
            "official-zed-v1.30.2-gpui_ios"
        } else {
            "official-zed-v1.30.2-gpui"
        };
        UiBackendIdentity {
            backend_id: "gpui".to_string(),
            implementation: impl_name.to_string(),
            backend_label: impl_name.to_string(),
            supports_offscreen_capture: cfg!(all(
                any(target_os = "linux", target_os = "macos", target_os = "windows"),
                feature = "headless-capture"
            )),
            supports_window_loop: true,
            platform_os: std::env::consts::OS.to_string(),
        }
    }

    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        NativeFrameCapture.capture_png()
    }

    fn capture_render_png(
        &self,
        scene: &Scene,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<Vec<u8>, String> {
        #[cfg(all(
            any(target_os = "linux", target_os = "macos", target_os = "windows"),
            feature = "headless-capture"
        ))]
        {
            crate::render_scene_to_png(scene, width, height, scale_factor)
        }
        #[cfg(not(all(
            any(target_os = "linux", target_os = "macos", target_os = "windows"),
            feature = "headless-capture"
        )))]
        {
            let _ = (scene, width, height, scale_factor);
            Err("UNSUPPORTED_CAPABILITY: headless offscreen render requires desktop headless-capture".into())
        }
    }

    fn gpu_renderer_name(&self) -> String {
        #[cfg(all(
            any(target_os = "linux", target_os = "macos", target_os = "windows"),
            feature = "headless-capture"
        ))]
        {
            crate::detect_gpu_renderer_name()
        }
        #[cfg(not(all(
            any(target_os = "linux", target_os = "macos", target_os = "windows"),
            feature = "headless-capture"
        )))]
        {
            format!("{}-host", std::env::consts::OS)
        }
    }

    fn run_window(
        &self,
        spec: UiWindowSpec,
        shared: Arc<(Mutex<UiHostState>, Condvar)>,
        event_sink: Arc<dyn UiEventSink>,
        wake_rx: async_channel::Receiver<()>,
    ) -> Result<(), String> {
        let identity = self.application_id;
        let _ = (&spec, identity);
        let failure = Rc::new(RefCell::new(None));
        let open_error = failure.clone();
        let open = move |cx: &mut App| {
            #[cfg(target_os = "ios")]
            if spec.status_bar_dark {
                gpui_ios::ios::set_status_bar_style(gpui_ios::StatusBarContentStyle::Dark);
            }

            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            let options = {
                let mut requested = size(px(spec.width_px), px(spec.height_px));
                let bounds = if identity.is_some() {
                    if let Some(display) = cx.primary_display() {
                        let screen = display.bounds().size;
                        requested.width = requested.width.min(screen.width);
                        requested.height = requested.height.min((screen.height - px(64.0)).max(px(1.0)));
                    }
                    WindowBounds::centered(None, requested, cx)
                } else {
                    WindowBounds::Windowed(gpui::Bounds {
                        origin: gpui::point(px(0.0), px(0.0)),
                        size: requested,
                    })
                };
                WindowOptions {
                    app_id: identity.map(str::to_owned),
                    window_bounds: Some(bounds),
                    show: true,
                    focus: true,
                    ..Default::default()
                }
            };
            #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
            let options = WindowOptions::default();

            let shared_w = shared.clone();
            let sink_w = event_sink.clone();
            let wake_rx_w = wake_rx.clone();
            let wh = match cx.open_window(options, move |window, cx| {
                cx.new(|cx| RootHostView::new(shared_w, sink_w, wake_rx_w, window, cx))
            }) {
                Ok(window) => window,
                Err(error) => {
                    *open_error.borrow_mut() = Some(format!("open GPUI window: {error:#}"));
                    cx.quit();
                    return;
                }
            };

            #[cfg(any(target_os = "macos", target_os = "ios"))]
            cx.activate(true);

            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            {
                let title = spec.title.clone();
                if let Err(error) = wh.update(cx, |_, window, _| {
                    window.set_window_title(&title);
                }) {
                    *open_error.borrow_mut() = Some(format!("set window title: {error:#}"));
                    cx.quit();
                }
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
            let _ = wh;
        };
        #[cfg(target_os = "linux")]
        run_on_display(identity.is_some(), failure.clone(), open);
        #[cfg(not(target_os = "linux"))]
        gpui_platform::application().run(open);
        let failure = failure.borrow_mut().take();
        failure.map_or(Ok(()), Err)
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn display_preferences_keep_an_independent_x11_fallback() {
    let mut env = gpui::GraphicalEnvironment::default();
    assert!(display_candidates(env.clone(), true).is_empty());
    env.x11_display = Some(":12".into());
    env.wayland_display = Some("wayland-1".into());
    env.activation_token = Some("open".into());
    for (prefer_wayland, index) in [(true, 0), (false, 1)] {
        let choices = display_candidates(env.clone(), prefer_wayland);
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[index].wayland_display, env.wayland_display);
        assert_eq!(choices[index].activation_token, env.activation_token);
        assert_eq!(choices[1 - index].x11_display, env.x11_display);
        assert!(choices[1 - index].wayland_display.is_none());
        assert!(choices[1 - index].activation_token.is_none());
    }
}

/// Headless GPUI `TestAppContext` window harness for testing input/scroll overlap inside
/// crates that do not depend on `gpui` directly.
#[cfg(feature = "headless-capture")]
pub struct HeadlessTestWindow {
    window: gpui::VisualTestContext,
    view: gpui::Entity<RootHostView>,
    host_state: Rc<RefCell<HostStateTable>>,
}

#[cfg(feature = "headless-capture")]
impl HeadlessTestWindow {
    pub fn open(
        shared: Arc<(Mutex<UiHostState>, Condvar)>,
        event_sink: Arc<dyn UiEventSink>,
        wake_rx: async_channel::Receiver<()>,
    ) -> Self {
        let mut app = gpui::TestAppContext::build(gpui::TestDispatcher::new(0), None);
        let (view, host_state, handle) = {
            let (view, cx_win) = app.add_window_view(|window, cx| {
                RootHostView::new(shared, event_sink, wake_rx, window, cx)
            });
            cx_win.refresh().unwrap();
            let host_state = cx_win.update(|_, cx| view.read(cx).host_state.clone());
            let handle = cx_win.update(|window, _| window.window_handle());
            (view, host_state, handle)
        };
        let window = gpui::VisualTestContext::from_window(handle, &app);
        Self {
            window,
            view,
            host_state,
        }
    }

    fn node_center(&self, id: u64) -> gpui::Point<gpui::Pixels> {
        let b = self.host_state.borrow().bounds_by_node[&id].clone();
        point(px(b.x + b.width / 2.0), px(b.y + b.height / 2.0))
    }

    pub fn click_node(&mut self, id: u64) {
        let pos = self.node_center(id);
        self.window.simulate_click(pos, Modifiers::none());
    }

    pub fn keystrokes(&mut self, text: &str) {
        self.window.simulate_keystrokes(text);
    }

    pub fn scroll_node_pixels(&mut self, id: u64, dx: f32, dy: f32) {
        let pos = self.node_center(id);
        self.window.simulate_event(ScrollEvent {
            position: pos,
            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
    }

    pub fn refresh(&mut self) {
        self.window.refresh().unwrap();
    }

    pub fn run_until_parked(&mut self) {
        let _ = &self.view;
        self.window.run_until_parked();
    }

    pub fn input_value(&self, node_id: u64) -> String {
        self.host_state.borrow().entries[&node_id]
            .input
            .value
            .clone()
    }

    pub fn virtual_list_visible_start(&self, index: usize) -> u64 {
        self.host_state.borrow().compositor_telemetry_snapshot()["virtual_lists"][index]
            ["visible"]["start"]
            .as_u64()
            .unwrap()
    }
}
