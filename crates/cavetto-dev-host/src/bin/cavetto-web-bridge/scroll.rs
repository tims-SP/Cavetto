//! A command acknowledgement alone cannot prove a viewport moved.
//! Match it against two measured frames from the authenticated page.

use super::{BoundsRect, HostInputRequest, SharedWebState};
use cavetto_scene_mutation::contract::extract_public_id;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

const UNAVAILABLE: &str =
    "UNSUPPORTED_CAPABILITY: rebuild and reload Web Preview to measure scrolling";
const UNCONFIRMED: &str = "Web Preview did not confirm the requested scroll";

#[derive(Deserialize)]
struct Measurement {
    version: u32,
    frame: u64,
    offsets: BTreeMap<u64, [f64; 2]>,
}

impl Measurement {
    fn read(state: &SharedWebState) -> Result<Self, String> {
        let value = &state.browser_reports["scrollMeasurement"];
        if value["version"].as_u64() != Some(1) {
            return Err(UNAVAILABLE.into());
        }
        let report: Self = serde_json::from_value(value.clone()).map_err(|_| UNCONFIRMED)?;
        if report.frame == 0 || report.frame != state.page_frame() {
            return Err(UNCONFIRMED.into());
        }
        Ok(report)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    version: u32,
    before_frame: u64,
    before: [f64; 2],
    after: [f64; 2],
}

pub(super) struct Wheel {
    before: Measurement,
    page: String,
    generation: u64,
    delta: [f64; 2],
}

impl Wheel {
    pub(super) fn prepare(
        state: &SharedWebState,
        req: &HostInputRequest,
    ) -> Result<Option<Self>, String> {
        if req.action != "scroll" {
            return Ok(None);
        }
        // Reject stale page bindings before any wheel can have side effects.
        let before = Measurement::read(state)?;
        let invalid = "INVALID_ARGUMENT: expected a nonzero finite scroll delta";
        let delta: [f64; 2] = match (req.scroll_delta, &req.value) {
            (Some([x, y]), None) => [x.into(), y.into()],
            (None, Some(Value::Number(n))) => [0., n.as_f64().ok_or(invalid)?],
            (None, Some(value)) => serde_json::from_value(value.clone()).map_err(|_| invalid)?,
            (None, None) => [0., -40.],
            _ => return Err(invalid.into()),
        };
        if delta == [0., 0.] || !delta.iter().all(|n| n.is_finite()) {
            return Err(invalid.into());
        }
        Ok(Some(Self {
            before,
            page: state.browser_reports["pageBootId"]
                .as_str()
                .ok_or(UNCONFIRMED)?
                .into(),
            generation: state.generation,
            delta,
        }))
    }

    pub(super) fn confirm(
        self,
        state: &SharedWebState,
        data: &Value,
        bounds: &BTreeMap<u64, BoundsRect>,
        target: Option<u64>,
        point: Option<[f32; 2]>,
    ) -> Result<(), String> {
        let after = Measurement::read(state)?;
        let receipt: Receipt =
            serde_json::from_value(data["scrollReceipt"].clone()).map_err(|_| UNCONFIRMED)?;
        let frame = data["frameSeq"].as_u64().ok_or(UNCONFIRMED)?;
        let id = data["routedNodeId"].as_u64().ok_or(UNCONFIRMED)?;
        let [x, y] = point.ok_or(UNCONFIRMED)?;
        let rect = bounds.get(&id).ok_or(UNCONFIRMED)?;
        let node = state.scene.node(id).ok_or(UNCONFIRMED)?;
        let public_id = extract_public_id(&node.attrs);
        if self.generation != state.generation
            || state.browser_reports["pageBootId"].as_str() != Some(self.page.as_str())
            || receipt.version != self.before.version
            || receipt.before_frame < self.before.frame
            || receipt.before_frame >= frame
            || frame > after.frame
            || target.is_some_and(|target| target != id)
            || data.get("routedPublicId") != Some(&serde_json::json!(public_id))
            || !state.scene.input_path(id, id)
            || !state.bounds_by_node.contains_key(&id)
            || !(x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height)
            || self.before.offsets.get(&id) != Some(&receipt.before)
            || after.offsets.get(&id) != Some(&receipt.after)
            || !(0..2).any(|i| (receipt.before[i] - receipt.after[i]) * self.delta[i] > 0.)
        {
            return Err(UNCONFIRMED.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(frame: u64, offset: f64) -> SharedWebState {
        let mut state = SharedWebState::default();
        let ops = json!([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "element", "scroll", ""],
            ["attr", 2, "id", "feed"],
            ["insert", 1, 2, null]
        ]);
        state.scene.apply_batch(ops.as_array().unwrap()).unwrap();
        state.bounds_by_node.insert(
            2,
            BoundsRect {
                x: 10.,
                y: 20.,
                width: 50.,
                height: 60.,
                coordinate_space: "window-logical".into(),
                scale_factor: Some(1.),
            },
        );
        state.frame_seq = frame;
        state.browser_reports = json!({"pageBootId":"one","scrollMeasurement":{"version":1,"frame":frame,"offsets":{"2":[0.,offset]}}});
        state
    }

    fn request() -> HostInputRequest {
        serde_json::from_value(json!({"action":"scroll","targetId":"feed","value":-120})).unwrap()
    }

    fn receipt() -> Value {
        json!({"routedNodeId":2,"routedPublicId":"feed","frameSeq":9,
            "scrollReceipt":{"version":1,"beforeFrame":8,"before":[0.,10.],"after":[0.,60.]}})
    }

    #[test]
    fn older_page_can_still_click_but_cannot_claim_scroll_support() {
        let mut state = page(7, 10.);
        for version in [Value::Null, json!(0), json!(2)] {
            state.browser_reports["scrollMeasurement"]["version"] = version;
            assert_eq!(
                Wheel::prepare(&state, &request()).err().as_deref(),
                Some(UNAVAILABLE)
            );
        }
        state.browser_reports = Value::Null;
        assert_eq!(
            Wheel::prepare(&state, &request()).err().as_deref(),
            Some(UNAVAILABLE)
        );
        let mut click = request();
        click.action = "click".into();
        assert!(Wheel::prepare(&state, &click).unwrap().is_none());
    }

    #[test]
    fn incompatible_and_ambiguous_wheel_requests_are_rejected() {
        let state = page(7, 10.);
        for value in [json!(0), json!([0, 0]), json!([1]), json!("10")] {
            let mut req = request();
            req.value = Some(value);
            assert!(Wheel::prepare(&state, &req).is_err());
        }
        let mut req = request();
        req.scroll_delta = Some([0., -5.]);
        assert!(Wheel::prepare(&state, &req).is_err());
        req.value = None;
        assert!(Wheel::prepare(&state, &req).unwrap().is_some());
    }

    #[test]
    fn wheel_requires_the_drawn_viewport_in_both_reports_and_the_receipt() {
        let initial = page(7, 10.);
        let confirm =
            |after: &SharedWebState, result: &Value, target: Option<u64>, point: [f32; 2]| {
                Wheel::prepare(&initial, &request())
                    .unwrap()
                    .unwrap()
                    .confirm(after, result, &initial.bounds_by_node, target, Some(point))
            };
        let after = page(10, 60.);
        let check =
            |state: &SharedWebState, result: &Value| confirm(state, result, Some(2), [11., 31.]);
        assert_eq!(check(&after, &receipt()), Ok(()));
        assert!(confirm(&after, &receipt(), Some(3), [11., 31.]).is_err());
        assert!(confirm(&after, &receipt(), None, [0., 31.]).is_err());
        for (key, value) in [
            ("scrollReceipt", Value::Null),
            ("frameSeq", json!(11)),
            ("routedNodeId", json!(9)),
            ("routedPublicId", json!("other")),
        ] {
            let mut result = receipt();
            result[key] = value;
            assert!(check(&after, &result).is_err());
        }
        for (key, value) in [
            ("version", json!(2)),
            ("beforeFrame", json!(6)),
            ("beforeFrame", json!(9)),
            ("before", json!([0., 4.])),
            ("after", json!([0., 64.])),
        ] {
            let mut result = receipt();
            result["scrollReceipt"][key] = value;
            assert!(check(&after, &result).is_err());
        }
        for offset in [0., 10.] {
            let mut result = receipt();
            result["scrollReceipt"]["after"][1] = json!(offset);
            assert!(check(&page(10, offset), &result).is_err());
        }
        let mut replaced = page(10, 60.);
        replaced.generation += 1;
        assert!(check(&replaced, &receipt()).is_err());
        let mut replaced = page(10, 60.);
        replaced.browser_reports["pageBootId"] = "two".into();
        assert!(check(&replaced, &receipt()).is_err());
    }
}
