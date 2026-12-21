//! One browser delivery can contain several Rune commits. Mirror the full
//! delivery atomically, including a scene reset, and acknowledge retries once.
//! A browser refresh starts a fresh page sequence but keeps the session frame
//! number monotonic for Dev CLI waiters.

use super::SharedWebState;
use cavetto_scene_mutation::{Scene, WebSurfaces};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Delivery {
    page: String,
    sequence: u64,
    frame_offset: u64,
}

impl SharedWebState {
    pub(super) fn observation_bounds(&self) -> std::collections::BTreeMap<u64, super::BoundsRect> {
        let mut bounds = self.painted_bounds.clone();
        if self
            .painted_scene
            .as_ref()
            .is_some_and(|s| s.same_snapshot(&self.scene))
        {
            for (&id, rect) in &self.collapsed_bounds {
                if self.scene.node(id).is_some() {
                    bounds.entry(id).or_insert_with(|| rect.clone());
                }
            }
        }
        bounds
    }

    pub(super) fn page_frame(&self) -> u64 {
        self.frame_seq.saturating_sub(self.delivery.frame_offset)
    }

    /// A page reload or a VM replacement can reuse both a public id and
    /// a scene revision. A queued command belongs to exactly one of each.
    pub(super) fn input_origin(&self, require_paint: bool) -> Result<Value, String> {
        if self.delivery.page.is_empty() || self.scene.root_id().is_none() || self.reload.is_some()
        {
            return Err("Web application is not ready for input".into());
        }
        if require_paint
            && !self
                .painted_scene
                .as_ref()
                .is_some_and(|scene| scene.same_snapshot(&self.scene))
        {
            return Err("Web layout is not current".into());
        }
        Ok(serde_json::json!({
            "pageBootId":self.delivery.page,
            "generation":self.generation,
            "sceneRevision":self.scene.revision(),
        }))
    }

    pub(super) fn apply_telemetry(
        &mut self,
        parsed: &Value,
        registry: &cavetto_runtime::InspectorRegistry,
    ) -> Result<Option<(u64, u64)>, String> {
        // Decode all fallible fields before publishing any state.
        let bounds: std::collections::BTreeMap<u64, super::BoundsRect> =
            serde_json::from_value(parsed["boundsByNode"].clone())
                .map_err(|_| "invalid browser bounds")?;
        let collapsed: std::collections::BTreeMap<u64, super::BoundsRect> =
            match parsed.get("collapsedBounds") {
                Some(value) => {
                    serde_json::from_value(value.clone()).map_err(|_| "invalid collapsed bounds")?
                }
                None => Default::default(),
            };
        if collapsed
            .values()
            .any(|r| r.width < 0. || r.height < 0. || (r.width != 0. && r.height != 0.))
        {
            return Err("invalid collapsed bounds".into());
        }
        let focused: Option<u64> = serde_json::from_value(parsed["focusedNode"].clone())
            .map_err(|_| "invalid browser focus")?;
        if !self.accept_scene(parsed)? {
            return Ok(None);
        }
        self.bounds_by_node = bounds;
        self.focused_node = focused;
        let logical_rev = self.scene.revision();
        let painted_rev = parsed
            .get("paintedRev")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if self.frame_seq > 0 && logical_rev > 0 && painted_rev == logical_rev {
            self.painted_scene = Some(self.scene.clone());
            self.painted_bounds = self.bounds_by_node.clone();
            self.collapsed_bounds = collapsed;
            self.painted_focused = self.focused_node;
            self.painted_scene_rev = painted_rev;
        }
        if let Some(rep) = parsed.get("browserReports") {
            if !rep.is_null() {
                self.browser_reports = rep.clone();
            }
        }
        if let Some(mot) = parsed.get("motion") {
            if !mot.is_null() {
                self.latest_motion_snapshot = mot.clone();
            }
        }
        if parsed
            .get("debuggerCleared")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            self.active_pause = None;
        }
        if let Some(pause_val) = parsed.get("debuggerPause").filter(|v| v.is_object()) {
            let reason = pause_val
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("breakpoint")
                .to_string();
            let frames = pause_val
                .get("frames")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            self.active_pause = Some(pause_val.clone());
            if !frames.is_empty() {
                self.pending_pause_for_runtime = Some((reason, frames));
            }
        }
        if let Some(err_val) = parsed.get("hostError").filter(|v| !v.is_null()) {
            self.host_errors.push_back(err_val.clone());
            while self.host_errors.len() > 50 {
                self.host_errors.pop_front();
            }
        }
        if let Some(errs) = parsed.get("hostErrors").and_then(Value::as_array) {
            for ev in errs {
                self.host_errors.push_back(ev.clone());
                while self.host_errors.len() > 50 {
                    self.host_errors.pop_front();
                }
            }
        }
        if let Some(recs) = parsed.get("recordingEvents").and_then(Value::as_array) {
            for rev_ev in recs {
                self.recording_events.push_back(rev_ev.clone());
                while self.recording_events.len() > 2000 {
                    self.recording_events.pop_front();
                }
            }
        }
        self.telemetry_count += 1;
        self.observe_modules(registry, &parsed["inspectorUpdates"]);
        Ok(Some((logical_rev, self.frame_seq)))
    }

    /// A false result acknowledges an already accepted retry without replaying
    /// input evidence, inspector updates or mutations.
    pub(super) fn accept_scene(&mut self, packet: &Value) -> Result<bool, String> {
        let page = packet["browserReports"]["pageBootId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 96)
            .ok_or("missing browser instance")?;
        let sequence = packet["telemetrySeq"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("missing telemetry sequence")?;
        let reset = packet["resetScene"]
            .as_bool()
            .ok_or("missing reset marker")?;
        let new_page = self.delivery.page != page;
        if new_page {
            if sequence != 1 || !reset {
                return Err("expected the first delivery from a fresh page".into());
            }
        } else if sequence == self.delivery.sequence {
            return Ok(false);
        } else if self.delivery.sequence.checked_add(1) != Some(sequence) {
            return Err("out-of-order browser telemetry".into());
        }
        let frame_offset = if new_page {
            self.frame_seq
        } else {
            self.delivery.frame_offset
        };
        let frame_seq = packet["frameSeq"]
            .as_u64()
            .and_then(|value| value.checked_add(frame_offset))
            .filter(|value| *value >= self.frame_seq)
            .ok_or("invalid browser frame")?;
        let batches = packet["batchOps"]
            .as_array()
            .ok_or("invalid browser mutations")?;
        let (mut scene, mut surfaces) = if reset {
            (Scene::default(), WebSurfaces::default())
        } else {
            (self.scene.clone(), self.surfaces.clone())
        };
        for batch in batches {
            surfaces.commit(&mut scene, batch)?;
        }
        if packet["sceneRev"].as_u64() != Some(scene.revision()) {
            return Err("browser scene does not match the delivered mutations".into());
        }

        if reset {
            if let Some(reload) = &mut self.reload {
                reload.modules = Some(Default::default());
            }
            self.painted_scene = None;
            self.painted_bounds.clear();
            self.collapsed_bounds.clear();
            self.painted_focused = None;
            self.painted_scene_rev = 0;
            self.focused_node = None;
            self.bounds_by_node.clear();
        }
        self.frame_seq = frame_seq;
        self.scene = scene;
        self.surfaces = surfaces;
        self.delivery = Delivery {
            page: page.into(),
            sequence,
            frame_offset,
        };
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn observation_geometry_never_becomes_a_click_target() {
        let mut state = SharedWebState::default();
        let registry = cavetto_runtime::InspectorRegistry::new();
        let mut packet = json!({
            "browserReports":{"pageBootId":"first"},
            "telemetrySeq":1,"resetScene":true,"frameSeq":1,"sceneRev":1,"paintedRev":1,
            "batchOps":[[["create",1,"fragment","",""]]],
            "boundsByNode":{}, "focusedNode":null,
            "collapsedBounds":{"1":{"x":4,"y":3,"width":0,"height":3,"coordinateSpace":"window"}}
        });
        state.apply_telemetry(&packet, &registry).unwrap();
        assert_eq!(state.observation_bounds()[&1].width, 0.);
        assert!(state.bounds_by_node.is_empty() && state.painted_bounds.is_empty());
        // A retry is acknowledged without reapplying even the diagnostic map.
        let first = packet.clone();
        packet["collapsedBounds"] = json!({});
        assert_eq!(state.apply_telemetry(&packet, &registry), Ok(None));
        assert_eq!(state.observation_bounds()[&1].width, 0.);
        packet = first.clone();
        packet["telemetrySeq"] = 2.into();
        packet["resetScene"] = false.into();
        packet["batchOps"] = json!([]);
        packet["collapsedBounds"]["1"]["width"] = 42.into();
        assert!(state.apply_telemetry(&packet, &registry).is_err());
        // A reload may reuse both the node id and logical revision before the
        // replacement is drawn. It must not inherit any previous geometry.
        packet["resetScene"] = true.into();
        packet["batchOps"] = first["batchOps"].clone();
        packet["paintedRev"] = 0.into();
        packet["collapsedBounds"] = json!({});
        state.apply_telemetry(&packet, &registry).unwrap();
        assert!(state.apply_telemetry(&first, &registry).is_err());
        assert!(state.observation_bounds().is_empty());
    }

    #[test]
    fn deliveries_are_ordered_atomic_and_idempotent() {
        let mut state = SharedWebState::default();
        assert!(state.input_origin(false).is_err());
        let mut packet = json!({
            "browserReports":{"pageBootId":"first"},
            "telemetrySeq":1,"resetScene":true,"frameSeq":4,"sceneRev":1,
            "batchOps":[[["create",1,"fragment","",""]]]
        });
        assert_eq!(state.accept_scene(&packet), Ok(true));
        assert_eq!(state.accept_scene(&packet), Ok(false));
        let origin = state.input_origin(false).unwrap();
        assert!(state.input_origin(true).is_err());
        state.painted_scene = Some(state.scene.clone());
        assert_eq!(state.input_origin(true).unwrap(), origin);
        packet["telemetrySeq"] = 2.into();
        packet["resetScene"] = false.into();
        packet["batchOps"] = json!([[["create", 2, "element", "column", ""]], [["invalid"]]]);
        assert!(state.accept_scene(&packet).is_err());
        assert_eq!(state.scene.node_count(), 1);
        packet["batchOps"] = json!([[["create", 2, "element", "column", ""]]]);
        assert!(state.accept_scene(&packet).is_err());
        assert_eq!(state.scene.node_count(), 1);
        packet["sceneRev"] = 2.into();
        assert_eq!(state.accept_scene(&packet), Ok(true));
        packet["telemetrySeq"] = 4.into();
        assert!(state.accept_scene(&packet).is_err());
        packet["browserReports"]["pageBootId"] = "refresh".into();
        packet["telemetrySeq"] = 1.into();
        packet["frameSeq"] = 1.into();
        assert!(state.accept_scene(&packet).is_err());
        packet["resetScene"] = true.into();
        assert!(state.accept_scene(&packet).is_err());
        assert_eq!(state.scene.node_count(), 2);
        assert_eq!(state.frame_seq, 4);
        packet["batchOps"] = json!([[["create", 1, "fragment", "", ""]]]);
        packet["sceneRev"] = 1.into();
        assert_eq!(state.accept_scene(&packet), Ok(true));
        assert_eq!(state.scene.node_count(), 1);
        assert_eq!(state.frame_seq, 5);
        assert!(state.input_origin(true).is_err());
        assert_ne!(state.input_origin(false).unwrap(), origin);
    }
}
