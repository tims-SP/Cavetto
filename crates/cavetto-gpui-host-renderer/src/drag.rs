//! Single-pointer direct manipulation for absolute, pixel-positioned draggables.
//! A provider opts in with an inputEpoch and a drag listener. Only a reply
//! carrying the terminal epoch can commit or reject the proposed position.
use crate::{EventDispatcherFn, HostStateTable};
use cavetto_scene_mutation::contract::{
    extract_public_id, HostEvent, LayoutProps, LengthValue, ListenerRegistration, PositionProp,
};
use cavetto_scene_mutation::{Scene, SceneNode};
use gpui::{
    canvas, prelude::*, AnyElement, App, DispatchPhase, MouseButton, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Window,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

pub(crate) struct Drag {
    listener: ListenerRegistration,
    public_id: Option<String>,
    epoch: u64,
    origin: [f32; 2],
    pointer: [f32; 2],
    position: [f32; 2],
}

fn valid(scene: &Scene, id: u64, drag: &Drag) -> bool {
    let Some(node) = scene.node(id) else {
        return false;
    };
    if node.listeners.get("drag") != Some(&drag.listener)
        || extract_public_id(&node.attrs) != drag.public_id
        || node.attrs.get("disabled").and_then(Value::as_bool) == Some(true)
        || node
            .attrs
            .get("inputEpoch")
            .and_then(Value::as_u64)
            .is_none()
    {
        return false;
    }
    let mut next = Some(node);
    while let Some(node) = next {
        if node.attrs.get("hidden").and_then(Value::as_bool) == Some(true)
            || node.attrs.get("display").and_then(Value::as_str) == Some("none")
        {
            return false;
        }
        next = node.parent.and_then(|id| scene.node(id));
    }
    true
}

impl HostStateTable {
    pub(crate) fn reconcile_drags(&mut self, scene: &Scene) {
        let captured = self
            .pointer_capture_node
            .filter(|id| self.drags.contains_key(id));
        self.drags.retain(|id, drag| valid(scene, *id, drag));
        if captured.is_some_and(|id| !self.drags.contains_key(&id)) {
            self.pointer_capture_node = None;
            self.motion_domain.pointer_arbitrator = Default::default();
        }
    }

    pub(crate) fn drag_position(
        &mut self,
        node: &SceneNode,
        layout: &mut LayoutProps,
    ) -> Option<[f32; 2]> {
        let reply = node.attrs.get("inputEpoch")?.as_u64()?;
        if layout.position != Some(PositionProp::Absolute) || !node.listeners.get("drag")?.enabled {
            return None;
        }
        let (Some(LengthValue::Px(x)), Some(LengthValue::Px(y))) = (layout.left, layout.top) else {
            return None;
        };
        if let Some(drag) = self.drags.get_mut(&node.id) {
            if self.pointer_capture_node != Some(node.id) && reply == drag.epoch {
                drag.position = [x, y];
            } else {
                layout.left = Some(LengthValue::Px(drag.position[0]));
                layout.top = Some(LengthValue::Px(drag.position[1]));
            }
            return Some(drag.position);
        }
        Some([x, y])
    }
}

#[derive(Clone)]
pub(crate) struct DragHandler {
    pub host: Rc<RefCell<HostStateTable>>,
    pub scene: Scene,
    pub window_id: String,
    pub dispatch: EventDispatcherFn,
}

impl DragHandler {
    pub fn begin(
        &self,
        id: u64,
        origin: [f32; 2],
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut host = self.host.borrow_mut();
        if host.pointer_capture_node.is_some() {
            return;
        }
        let node = self.scene.node(id).unwrap();
        let pointer = [point.x.into(), point.y.into()];
        let epoch = host
            .drags
            .get(&id)
            .map_or_else(|| node.attrs["inputEpoch"].as_u64().unwrap(), |d| d.epoch);
        let drag = Drag {
            listener: node.listeners["drag"].clone(),
            public_id: extract_public_id(&node.attrs),
            epoch,
            origin,
            pointer,
            position: origin,
        };
        if !valid(&self.scene, id, &drag) || !host.is_layout_current(&self.scene) {
            return;
        }
        let now = host.epoch_start.elapsed().as_micros() as u64;
        host.motion_domain
            .pointer_arbitrator
            .begin_drag(&id.to_string(), "drag", pointer, now);
        host.drags.insert(id, drag);
        host.pointer_capture_node = Some(id);
        drop(host);
        self.sample("start", point, window, cx);
    }

    fn sample(&self, phase: &str, point: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let mut host = self.host.borrow_mut();
        let Some(id) = host.pointer_capture_node else {
            return;
        };
        let Some(drag) = host.drags.get(&id) else {
            return;
        };
        if !host.is_layout_current(&self.scene) {
            return;
        }
        if !valid(&self.scene, id, drag)
            || !host.bounds_by_node.contains_key(&id)
            || drag.epoch == u64::MAX
        {
            host.drags.remove(&id);
            host.pointer_capture_node = None;
            host.motion_domain.pointer_arbitrator = Default::default();
            return;
        }
        let now = host.epoch_start.elapsed().as_micros() as u64;
        let pos = [f32::from(point.x), f32::from(point.y)];
        let terminal = matches!(phase, "end" | "cancel");
        let pointer = &mut host.motion_domain.pointer_arbitrator;
        if pos != pointer.last_pos || now.saturating_sub(pointer.last_event_us) > 80_000 {
            pointer.move_drag(pos, now);
        }
        if terminal {
            pointer.end_drag(now);
        }
        let velocity = if phase == "cancel" {
            [0.; 2]
        } else {
            pointer.velocity
        };
        let drag = host.drags.get_mut(&id).unwrap();
        drag.epoch += 1;
        drag.position = if phase == "cancel" {
            drag.origin
        } else {
            [
                drag.origin[0] + pos[0] - drag.pointer[0],
                drag.origin[1] + pos[1] - drag.pointer[1],
            ]
        };
        let (epoch, position) = (drag.epoch, drag.position);
        let mut events: Vec<HostEvent> = host.build_dispatch_chain(
            &self.scene,
            id,
            "drag",
            &self.window_id,
            Some(pos),
            None,
            None,
            Some(json!({"phase":phase, "position":position, "velocity":velocity})),
            None,
        );
        for event in &mut events {
            event.input_epoch = Some(epoch);
        }
        if terminal {
            host.pointer_capture_node = None;
        }
        drop(host);
        window.refresh();
        cx.stop_propagation();
        (self.dispatch)(events);
    }

    // Install capture once per root. Each pointer down still has to pass GPUI
    // hit testing. Moves and release can leave the original bounding box.
    pub fn capture(self) -> AnyElement {
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let handler = self.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let action = if ev.pressed_button == Some(MouseButton::Left) {
                            "move"
                        } else {
                            "cancel"
                        };
                        handler.sample(action, ev.position, window, cx);
                    }
                });
                let handler = self.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                        handler.sample("end", ev.position, window, cx);
                    }
                });
                window.on_mouse_event(move |ev: &MouseExitEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        self.sample("cancel", ev.position, window, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui::{point, px, Context, Modifiers, Render, TestAppContext, TestDispatcher};

    struct Card {
        scene: Scene,
        host: Rc<RefCell<HostStateTable>>,
        events: Rc<RefCell<Vec<HostEvent>>>,
    }
    impl Render for Card {
        fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let events = self.events.clone();
            crate::render_scene_tree(
                &self.scene,
                self.host.clone(),
                "window".into(),
                Rc::new(move |chain| events.borrow_mut().extend(chain)),
                win,
                cx,
            )
        }
    }

    #[test]
    fn drag_keeps_local_position_until_terminal_reply_and_rejects_late_moves() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["attr", 2, "position", "absolute"]),
                json!(["attr", 2, "left", 10]),
                json!(["attr", 2, "top", 10]),
                json!(["attr", 2, "width", 60]),
                json!(["attr", 2, "height", 40]),
                json!(["attr", 2, "inputEpoch", 0]),
                json!(["event", 2, "drag", true]),
                json!(["event", 2, "click", true]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let host = Rc::new(RefCell::new(HostStateTable::new()));
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let (view, win) = app.add_window_view(|_, _| Card {
            host: host.clone(),
            events: events.clone(),
            scene,
        });
        let left = || host.borrow().bounds_by_node[&2].x;
        let pos = |x| point(px(x), px(20.));
        let reply = |epoch, left| {
            [
                json!(["attr", 2, "inputEpoch", epoch]),
                json!(["attr", 2, "left", left]),
            ]
        };
        win.simulate_mouse_down(pos(20.), MouseButton::Left, Modifiers::none());
        for i in 1..=8 {
            win.simulate_mouse_move(
                pos(20. + 10. * i as f32),
                MouseButton::Left,
                Modifiers::none(),
            );
        }
        win.run_until_parked();
        assert_eq!(host.borrow().pointer_capture_node, Some(2));
        assert_eq!(left(), 90.);
        win.update(|w, cx| {
            view.update(cx, |v, _| v.scene.apply_batch(&reply(3, 30)).unwrap());
            w.refresh();
        });
        win.run_until_parked();
        assert_eq!(left(), 90.);
        win.simulate_mouse_up(pos(100.), MouseButton::Left, Modifiers::none());
        win.simulate_mouse_move(pos(90.), None, Modifiers::none());
        assert_eq!(host.borrow().pointer_capture_node, None);
        let delivered = events.borrow();
        assert_eq!(delivered.len(), 10);
        assert!(delivered
            .iter()
            .all(|e| e.event_type == "drag" && e.pointer_capture));
        let terminal = delivered.last().unwrap();
        assert_eq!(terminal.input_epoch, Some(10));
        assert_eq!(terminal.value.as_ref().unwrap()["phase"], "end");
        assert_eq!(
            terminal.value.as_ref().unwrap()["position"],
            json!([90., 10.])
        );
        drop(delivered);
        // Reject the drop and restore the old position. A late move ack
        // arriving after the rejection cannot revive the gesture.
        for (epoch, x, expected) in [(9, 70, 90.), (10, 10, 10.), (8, 80, 10.)] {
            win.update(|w, cx| {
                view.update(cx, |v, _| v.scene.apply_batch(&reply(epoch, x)).unwrap());
                w.refresh();
            });
            win.run_until_parked();
            assert_eq!(left(), expected);
        }
    }
}
