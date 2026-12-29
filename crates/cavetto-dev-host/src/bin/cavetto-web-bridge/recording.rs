//! Private executable input from a completed Web control command, never telemetry.
use cavetto_scene_mutation::contract::HostEvent;
use serde_json::{Value, json};

#[derive(Clone)]
pub(super) struct CaptureEpoch {
    pub(super) id: String,
    pub(super) artifact_digest: String,
    pub(super) generation: u64,
    pub(super) page_boot_id: String,
}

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

/// Validate the complete ordered private stream before admitting any prefix.
pub(super) fn managed_entries(response: &Value, recording_id: &str, artifact_digest: &str) -> Result<Vec<Value>, String> {
    if response["recordingId"].as_str() != Some(recording_id)
        || response["artifactDigest"].as_str() != Some(artifact_digest) || !response["failure"].is_null() {
        return Err("managed recording fence failed".into());
    }
    let batches = response["batches"].as_array().ok_or("missing recording batches")?;
    if batches.len() > 1024 || response.to_string().len() > 4 * 1024 * 1024 {
        return Err("managed recording exceeded its private buffer budget".into());
    }
    let mut total = 0;
    batches.iter().map(|batch| {
        let actor = batch["actor"].as_str().filter(|actor|matches!(*actor,"user"|"agent"))
            .ok_or("invalid recording input actor")?;
        let events = captured_events(&json!({"capturedEvents":batch["events"]}))
            .ok_or("invalid managed input event batch")?;
        let after_revision = batch["expectedSceneRevision"].as_u64()
            .filter(|revision| *revision > 0 && *revision <= 9_007_199_254_740_991)
            .ok_or("missing trustworthy VM after-revision")?;
        if events.iter().any(|event| event.scene_revision > after_revision) {
            return Err("VM after-revision precedes its delivered input".into());
        }
        total += events.len();
        if total > 4096 { return Err("managed recording event budget exceeded".into()); }
        Ok(json!({"family":"host_input","replay_policy":"deterministic",
            "origin_actor":actor,"expected_scene_rev":after_revision,"payload":{"events":events}}))
    }).collect()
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
    fn managed_stream_keeps_mixed_actor_order_and_rejects_any_invalid_tail() {
        let events = response()["capturedEvents"].clone();
        let mut stream = json!({"recordingId":"rec-a","artifactDigest":"digest-a","failure":null,"batches":[
            {"actor":"user","events":events,"expectedSceneRevision":2},
            {"actor":"agent","events":events,"expectedSceneRevision":3},
            {"actor":"user","events":events,"expectedSceneRevision":4}]});
        let entries = managed_entries(&stream,"rec-a","digest-a").unwrap();
        assert_eq!(entries.iter().map(|entry|entry["origin_actor"].as_str().unwrap()).collect::<Vec<_>>(),
            ["user","agent","user"]);
        assert!(managed_entries(&stream,"retired","digest-a").is_err());
        assert!(managed_entries(&stream,"rec-a","retired-digest").is_err());
        assert_eq!(entries[0]["expected_scene_rev"],2);
        let mut missing = stream.clone();
        missing["batches"][0].as_object_mut().unwrap().remove("expectedSceneRevision");
        assert!(managed_entries(&missing,"rec-a","digest-a").is_err());
        missing["batches"][0]["expectedSceneRevision"] = json!(0);
        assert!(managed_entries(&missing,"rec-a","digest-a").is_err());

        stream["batches"][2]["events"] = json!([{}]);
        assert!(managed_entries(&stream,"rec-a","digest-a").is_err());
        stream["failure"] = json!("overflow");
        assert!(managed_entries(&stream,"rec-a","digest-a").is_err());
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
