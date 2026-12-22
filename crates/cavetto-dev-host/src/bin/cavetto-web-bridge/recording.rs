//! Private executable input from a completed Web control command, never telemetry.
use cavetto_scene_mutation::contract::HostEvent;
use serde_json::{Value, json};

pub(super) fn captured_events(response: &Value) -> Option<Vec<HostEvent>> {
    let raw = response.get("capturedEvents")?;
    let batch = raw.as_array()?;
    if batch.is_empty() || batch.len() > 2048 || raw.to_string().len() > 1024 * 1024 {
        return None;
    }
    // Decode all events before retaining any. A valid prefix followed by a
    // malformed event must not become a partially executable recording.
    let events: Vec<HostEvent> = serde_json::from_value(raw.clone()).ok()?;
    events
        .iter()
        .all(|event| {
            event.target_node_id != 0 && !event.event_type.is_empty() && !event.window_id.is_empty()
        })
        .then_some(events)
}

pub(super) fn take_input(slot: &mut Option<(u64, Vec<HostEvent>)>, sequence: u64) -> Option<Value> {
    let (actual, events) = slot.take()?;
    (actual == sequence).then(|| json!({"events":events}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn response() -> Value {
        json!({"capturedEvents":[{"event_id":1,"event_type":"click","target_node_id":2,
            "public_id":"increment","window_id":"web-main","scene_revision":1,"phase":"target",
            "pointer_capture":false,"sequence":1,"timestamp_monotonic_ns":1}]})
    }

    #[test]
    fn completed_capture_is_sequence_bound_and_consumed_once() {
        let events = captured_events(&response()).unwrap();
        let mut slot = Some((8, events.clone()));
        assert_eq!(
            take_input(&mut slot, 8).unwrap()["events"][0]["event_type"],
            "click"
        );
        assert!(take_input(&mut slot, 8).is_none());
        slot = Some((9, events));
        assert!(take_input(&mut slot, 8).is_none());
        assert!(
            take_input(&mut slot, 9).is_none(),
            "mismatched capture is retired"
        );
    }

    #[test]
    fn summaries_missing_empty_and_malformed_tail_are_not_executable() {
        for invalid in [
            json!({"listenerInvoked":true}),
            json!({"capturedEvents":null}),
            json!({"capturedEvents":[]}),
            json!({"capturedEvents":[{"action":"click"}]}),
        ] {
            assert!(captured_events(&invalid).is_none());
        }
        let mut mixed = response();
        mixed["capturedEvents"]
            .as_array_mut()
            .unwrap()
            .push(json!({}));
        assert!(captured_events(&mixed).is_none());
    }

    #[test]
    fn capture_is_bounded_before_it_can_enter_private_recording_storage() {
        let mut response = response();
        let event = response["capturedEvents"][0].clone();
        response["capturedEvents"] = json!(vec![event; 2049]);
        assert!(captured_events(&response).is_none());
        response["capturedEvents"] = json!([{"text":"x".repeat(1024*1024)}]);
        assert!(captured_events(&response).is_none());
    }
}
