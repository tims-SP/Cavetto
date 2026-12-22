//! Strict track comparison for captured Motion snapshots.
use cavetto_motion::TrackSnapshotView;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) fn tracks(value: &Value) -> Result<BTreeMap<&str, &Value>, String> {
    let snapshot = match value.get("ok") {
        Some(Value::Bool(true)) => value
            .get("data")
            .ok_or("missing successful snapshot data")?,
        Some(_) => return Err("snapshot response was not successful".into()),
        None => value,
    };
    let snapshot = snapshot.get("snapshot").unwrap_or(snapshot);
    let values = snapshot
        .get("tracks")
        .and_then(Value::as_array)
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

pub(super) fn compare(baseline: &Value, current: &Value) -> Result<Value, String> {
    let baseline = tracks(baseline)?;
    let current = tracks(current)?;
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
        assert_eq!(compare(&baseline, &same).unwrap()["diffCount"], 0);
        let removed = compare(&baseline, &json!({"tracks":[a.clone()]})).unwrap();
        assert_eq!(removed["diffCount"], 1);
        assert_eq!(removed["diffs"][0]["removed"], b);
        let added = compare(&json!({"tracks":[]}), &baseline).unwrap();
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
                compare(&json!({"tracks":[a.clone()]}), &json!({"tracks":[changed]})).unwrap();
            assert_eq!(result["diffCount"], 1, "{field}");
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
            assert!(compare(&invalid, &empty).is_err(), "{invalid}");
            assert!(compare(&empty, &invalid).is_err(), "{invalid}");
        }
        assert_eq!(
            compare(&json!({"ok":true,"data":{"snapshot":empty}}), &empty).unwrap()["diffCount"],
            0
        );
    }
}
