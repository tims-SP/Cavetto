//! Spec: docs/specs/scene-and-host.md (FTR-ECO-002)
//! The player may publish its clock while the UI thread is still showing
//! the previous frame. Only the original transport button may be activated.
//! Never grant a gesture, route a command from RPC, or replay an event twice.
use super::{EventPhase, HostEvent, Scene, SharedHostState};
use cavetto_scene_mutation::ui_backend::UiMediaBinding;

pub(super) struct PaintedVideo {
    scene: Scene,
    display: UiMediaBinding,
}

impl PaintedVideo {
    pub(super) fn capture(host: &SharedHostState, origin: &Scene) -> Option<Self> {
        let display = host.media_binding()?;
        let painted = host.painted_input_scene(host.generation, true).ok()?;
        painted.same_snapshot(origin).then(|| Self {
            scene: painted,
            display: display.clone(),
        })
    }

    pub(super) fn transport(
        &self,
        host: &SharedHostState,
        current: &Scene,
        events: &[HostEvent],
    ) -> Option<HostEvent> {
        let [event] = events else { return None };
        let target = event.target_node_id;
        let id = event.public_id.as_deref()?;
        let old = &self.scene;
        if !matches!(id, "video-pause" | "video-back" | "video-forward")
            || event.event_type != "click"
            || event.phase != EventPhase::Target
            || event.origin_node_id.is_some()
            || event.scene_revision.checked_add(1)? != current.revision()
            || !host.scene.same_snapshot(current)
            || !host
                .painted_input_scene(host.generation, false)
                .ok()?
                .same_snapshot(old)
            || !self.display.same_display(host.media_binding()?)
            || !old.same_surface(self.display.node(), target)
            || !old.accepts_host_event(event)
            || !old.matches_surface_control(target, id, event.scene_revision)
            || !current.matches_surface_control(target, id, current.revision())
        {
            return None;
        }
        let frame = event
            .frame_id
            .as_deref()?
            .strip_prefix("frame-")?
            .parse::<u64>()
            .ok()?;
        if frame == 0 || frame > host.frame_seq {
            return None;
        }
        let rect = host.painted_bounds.get(&target)?;
        let hit = match event.point {
            Some([x, y]) => {
                x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
            }
            None => host.painted_focused == Some(target),
        };
        if !hit || rect.width <= 0. || rect.height <= 0. {
            return None;
        }

        // Reject a different mount, menu, subtitle, selected file, disabled
        // control or listener even if it happens to reuse the public id.
        let label = old.resolve_surface_target(target, None, Some("video-position"))?;
        if current.resolve_surface_target(target, None, Some("video-position"))? != label
            || old.text_content(label) == current.text_content(label)
            || old.root_id() != current.root_id()
        {
            return None;
        }
        for name in [
            "video-current",
            "video-caption-text",
            "video-audio-unavailable",
        ] {
            let content = |s: &Scene| {
                s.resolve_surface_target(target, None, Some(name))
                    .map(|node| (node, s.text_content(node)))
            };
            if content(old) != content(current) {
                return None;
            }
        }
        let mut cursor = Some(target);
        while let Some(node) = cursor {
            let (a, b) = (old.node(node)?, current.node(node)?);
            if a.kind != b.kind
                || a.name != b.name
                || a.parent != b.parent
                || a.attrs != b.attrs
                || a.listeners != b.listeners
                || a.children != b.children
            {
                return None;
            }
            cursor = a.parent;
        }
        let mut next = event.clone();
        next.scene_revision = current.revision();
        current.accepts_host_event(&next).then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_scene_mutation::{
        contract::BoundsRect,
        ui_backend::{build_dispatch_chain, UiMediaStream},
    };
    use serde_json::json;

    fn fixture() -> (SharedHostState, UiMediaStream, HostEvent, PaintedVideo) {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "media_surface", ""]),
                json!(["attr", 2, "id", "video-output"]),
                json!(["attr", 2, "surfaceId", "video-output"]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "button", ""]),
                json!(["attr", 3, "id", "video-pause"]),
                json!(["event", 3, "click", true]),
                json!(["insert", 1, 3, null]),
                json!(["create", 4, "element", "label", ""]),
                json!(["attr", 4, "id", "video-position"]),
                json!(["create", 5, "text", "", "1s"]),
                json!(["insert", 4, 5, null]),
                json!(["insert", 1, 4, null]),
            ])
            .unwrap();
        let mut host = SharedHostState {
            generation: 1,
            painted_generation: 1,
            scene: scene.clone(),
            painted_scene: Some(scene.clone()),
            painted_scene_rev: scene.revision(),
            frame_seq: 3,
            ..Default::default()
        };
        let stream = UiMediaStream::new();
        assert!(host.bind_media(0, "video-output", Some(&stream)));
        host.painted_bounds.insert(
            3,
            BoundsRect {
                x: 20.,
                y: 30.,
                width: 100.,
                height: 30.,
                coordinate_space: "window-logical".into(),
                scale_factor: None,
            },
        );
        let tick = PaintedVideo::capture(&host, &scene).unwrap();
        let mut seq = 0;
        let click = build_dispatch_chain(
            &scene,
            3,
            "click",
            "main",
            Some([25., 40.]),
            None,
            None,
            None,
            None,
            3,
            &mut seq,
            None,
            false,
            1,
        )
        .remove(0);
        host.scene.apply_batch(&[json!(["text", 5, "2s"])]).unwrap();
        assert!(host.bind_media(0, "video-output", Some(&stream)));
        (host, stream, click, tick)
    }

    #[test]
    fn a_clock_tick_can_route_only_the_same_visible_control() {
        let (mut host, stream, event, tick) = fixture();
        let route = |h: &SharedHostState, e: &HostEvent| {
            tick.transport(h, &h.scene, std::slice::from_ref(e))
        };
        let mapped = route(&host, &event).unwrap();
        assert_eq!(mapped.scene_revision, event.scene_revision + 1);
        assert!(host.scene.accepts_host_event(&mapped));
        assert!(!crate::desktop::matches_visible_click(
            &host,
            &host.scene,
            1,
            &[mapped]
        ));
        assert!(tick.transport(&host, &host.scene, &[]).is_none());
        assert!(tick
            .transport(&host, &host.scene, &[event.clone(), event.clone()])
            .is_none());
        for mutate in [
            (|e: &mut HostEvent| e.phase = EventPhase::Bubble) as fn(&mut HostEvent),
            |e| e.public_id = Some("install".into()),
            |e| e.event_type = "keydown".into(),
            |e| e.origin_node_id = Some(99),
            |e| e.point = Some([120., 42.]),
            |e| e.point = None,
            |e| e.frame_id = Some("frame-4".into()),
            |e| e.frame_id = None,
            |e| e.scene_revision += 1,
        ] {
            let mut bad = event.clone();
            mutate(&mut bad);
            assert!(route(&host, &bad).is_none(), "{bad:?}");
        }
        host.painted_generation += 1;
        assert!(route(&host, &event).is_none());
        host.painted_generation -= 1;
        drop(stream.revoke_on_drop());
        assert!(route(&host, &event).is_none());
    }

    #[test]
    fn replacement_session_and_listener_and_newer_publications_are_distinct() {
        let (mut host, stream, event, tick) = fixture();
        let other = UiMediaStream::new();
        assert!(host.bind_media(0, "video-output", Some(&other)));
        assert!(tick
            .transport(&host, &host.scene, std::slice::from_ref(&event))
            .is_none());
        for change in [
            json!(["attr", 3, "width", 180]),
            json!(["event",3,"click",true,{"listenerId":"new","generation":4}]),
            json!(["text", 5, "2s"]),
        ] {
            host.scene = tick.scene.clone();
            host.scene
                .apply_batch(&[json!(["text", 5, "3s"]), change])
                .unwrap();
            assert!(host.bind_media(0, "video-output", Some(&stream)));
            if host.scene.text_content(4) == "2s" {
                host.scene.apply_batch(&[json!(["text", 5, "4s"])]).unwrap();
                assert!(host.bind_media(0, "video-output", Some(&stream)));
            }
            assert!(tick
                .transport(&host, &host.scene, std::slice::from_ref(&event))
                .is_none());
        }
    }
}
