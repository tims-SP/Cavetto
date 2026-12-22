//! Strict track comparison for captured Motion snapshots.
use cavetto_motion::TrackSnapshotView;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn snapshot_data(value: &Value) -> Result<&Value, String> {
    match value.get("ok") {
        Some(Value::Bool(true)) => value.get("data").ok_or("missing successful snapshot data".into()),
        Some(_) => Err("snapshot response was not successful".into()),
        None => Ok(value),
    }
}

pub(super) fn tracks(value: &Value) -> Result<BTreeMap<&str, &Value>, String> {
    let snapshot = snapshot_data(value)?;
    snapshot_tracks(snapshot.get("snapshot").unwrap_or(snapshot))
}

fn comparison_tracks(value: &Value) -> Result<BTreeMap<&str, &Value>, String> {
    let snapshot = snapshot_data(value)?;
    // Filtered observation responses carry selected tracks beside the full host snapshot.
    if snapshot.get("tracks").is_some() {
        if let Some(full) = snapshot.get("snapshot") {
            snapshot_tracks(full)?;
        }
        snapshot_tracks(snapshot)
    } else {
        snapshot_tracks(snapshot.get("snapshot").unwrap_or(snapshot))
    }
}

fn snapshot_tracks(snapshot: &Value) -> Result<BTreeMap<&str, &Value>, String> {
    let values = snapshot.get("tracks").and_then(Value::as_array)
        .ok_or("snapshot requires a tracks array")?;
    let mut tracks = BTreeMap::new();
    for value in values {
        let track: TrackSnapshotView = serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid motion track: {error}"))?;
        let id = value
            .get("track_id")
            .and_then(Value::as_str)
            .ok_or("motion track requires an ID")?;
        if id.is_empty() || track.element_id.is_empty() {
            return Err("motion track identity must not be empty".into());
        }
        if tracks.insert(id, value).is_some() {
            return Err("duplicate motion track ID".into());
        }
    }
    Ok(tracks)
}

pub(super) fn compare(baseline: &Value, current: &Value, track_id: Option<&str>) -> Result<Value, String> {
    // Validate both entire inputs before restricting comparison to the requested identity.
    let mut baseline = comparison_tracks(baseline)?;
    let mut current = comparison_tracks(current)?;
    if let Some(id) = track_id {
        if id.is_empty() {
            return Err("motion compare trackId must not be empty".into());
        }
        baseline.retain(|key, _| *key == id);
        current.retain(|key, _| *key == id);
    }
    let mut diffs = Vec::new();
    for (id, before) in &baseline {
        match current.get(id) {
            Some(after) if before != after => {
                diffs.push(json!({"track_id":id, "before":before, "after":after}));
            }
            None => diffs.push(json!({"track_id":id, "removed":before})),
            _ => {}
        }
    }
    for (id, after) in &current {
        if !baseline.contains_key(id) {
            diffs.push(json!({"track_id":id, "added":after}));
        }
    }
    Ok(json!({"diffCount":diffs.len(), "diffs":diffs}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> Value {
        json!({"track_id":id,"element_id":"panel","shared_id":null,"channel":"opacity",
            "model":"spring","state":"running","current_value":{"kind":"scalar","value":0.5},
            "target_value":{"kind":"scalar","value":1.0},"velocity":[0.1],"elapsed_ms":10.0,
            "interruption_count":0,"capability":{"status":"supported"}})
    }

    #[test]
    fn motion_compare_reports_removed_added_and_complete_track_changes() {
        let a = track("a");
        let b = track("b");
        let baseline = json!({"tracks":[a.clone(),b.clone()], "frame_index":1});
        let same = json!({"snapshot":{"tracks":[b.clone(),a.clone()], "frame_index":9}});
        assert_eq!(compare(&baseline, &same, None).unwrap()["diffCount"], 0);
        let removed = compare(&baseline, &json!({"tracks":[a.clone()]}), None).unwrap();
        assert_eq!(removed["diffCount"], 1);
        assert_eq!(removed["diffs"][0]["removed"], b);
        let added = compare(&json!({"tracks":[]}), &baseline, None).unwrap();
        assert_eq!(added["diffCount"], 2);
        for (field, value) in [
            ("target_value", json!({"kind":"scalar","value":2.0})),
            ("velocity", json!([0.8])),
            ("elapsed_ms", json!(20.0)),
            ("interruption_count", json!(2)),
            ("model", json!("tween")),
            ("element_id", json!("other")),
            (
                "capability",
                json!({"status":"unsupported","reason":"test"}),
            ),
        ] {
            let mut changed = a.clone();
            changed[field] = value;
            let result =
                compare(&json!({"tracks":[a.clone()]}), &json!({"tracks":[changed]}), None).unwrap();
            assert_eq!(result["diffCount"], 1, "{field}");
        }
    }

    #[test]
    fn motion_compare_uses_selected_tracks_from_original_success_response() {
        let a = track("a");
        let mut b = track("b");
        let baseline = json!({"ok":true,"data":{"tracks":[a.clone()],
            "snapshot":{"tracks":[a.clone(),b.clone()]}}});
        b["elapsed_ms"] = json!(90.0);
        let current = json!({"tracks":[a.clone()],"snapshot":{"tracks":[a,b]}});
        assert_eq!(compare(&baseline, &current, None).unwrap()["diffCount"], 0);
    }

    #[test]
    fn motion_compare_selection_excludes_other_tracks_and_keeps_real_removal() {
        let a = track("a");
        let b = track("b");
        let baseline = json!({"ok":true,"data":{"tracks":[a.clone()],
            "snapshot":{"tracks":[a.clone(),b.clone()]}}});
        let current = json!({"snapshot":{"tracks":[a.clone(),b.clone()]}});
        assert_eq!(compare(&baseline, &current, Some("a")).unwrap()["diffCount"], 0);
        assert_eq!(compare(&baseline, &current, None).unwrap()["diffCount"], 1);
        let removed = compare(&baseline, &json!({"tracks":[b]}), Some("a")).unwrap();
        assert_eq!(removed["diffCount"], 1);
        assert_eq!(removed["diffs"][0]["removed"], a);
        for invalid in [json!({"ok":false,"data":{"tracks":[]}}),
            json!({"tracks":null,"snapshot":{"tracks":[]}}),
            json!({"tracks":[track("a"),track("a")]}), json!({"tracks":[{}]}),
            json!({"tracks":[],"snapshot":{"tracks":[{}]}})] {
            assert!(compare(&invalid, &current, Some("absent")).is_err());
            assert!(compare(&current, &invalid, Some("absent")).is_err());
        }
    }

    #[test]
    fn motion_compare_rejects_failed_missing_malformed_and_duplicate_tracks() {
        let empty = json!({"tracks":[]});
        for invalid in [
            Value::Null,
            json!({}),
            json!({"tracks":null}),
            json!({"tracks":[{}]}),
            json!({"tracks":[track("a"),track("a")]}),
            json!({"ok":false,"data":empty}),
            json!({"ok":true}),
            json!({"tracks":[track("")]}),
        ] {
            assert!(compare(&invalid, &empty, None).is_err(), "{invalid}");
            assert!(compare(&empty, &invalid, None).is_err(), "{invalid}");
        }
        assert_eq!(
            compare(&json!({"ok":true,"data":{"snapshot":empty}}), &empty, None).unwrap()["diffCount"],
            0
        );
    }
}
