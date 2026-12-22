//! Read snapshot data from raw captures or successful CLI responses.
use serde_json::{json, Value};

pub(super) fn read(value: Value) -> Result<Value, String> {
    let snapshot = match value.get("ok") {
        Some(Value::Bool(true)) => value
            .get("data")
            .cloned()
            .ok_or("motion baseline response has no data")?,
        Some(_) => return Err("motion baseline response was not successful".into()),
        None => value,
    };
    let tracks = snapshot.get("snapshot").unwrap_or(&snapshot).get("tracks");
    if !tracks.is_some_and(Value::is_array) {
        return Err("motion baseline requires a snapshot tracks array".into());
    }
    Ok(snapshot)
}

pub(super) fn request(value: Value, track_id: Option<&str>) -> Result<Value, String> {
    let mut params = json!({"baseline": read(value)?});
    if let Some(id) = track_id {
        if id.is_empty() {
            return Err("motion compare trackId must not be empty".into());
        }
        params["trackId"] = json!(id);
    }
    Ok(params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn motion_compare_request_keeps_selected_original_response() {
        let data = json!({"tracks":[],"snapshot":{"tracks":[]}});
        let response = json!({"ok":true,"data":data});
        assert_eq!(request(response.clone(), Some("a")).unwrap(),
            json!({"baseline":data,"trackId":"a"}));
        assert_eq!(request(response, None).unwrap(), json!({"baseline":data}));
        assert!(request(json!({"ok":false,"data":data}), Some("a")).is_err());
        assert!(request(data, Some("")).is_err());
    }

    #[test]
    fn motion_baseline_consumes_only_successful_snapshot_data() {
        let snapshot = json!({"snapshot":{"tracks":[]}});
        assert_eq!(read(json!({"ok":true,"data":snapshot})).unwrap(), snapshot);
        assert_eq!(read(snapshot.clone()).unwrap(), snapshot);
        for invalid in [
            json!({"ok":false,"data":snapshot}),
            json!({"ok":true}),
            json!({"ok":"true","data":snapshot}),
            json!({"data":snapshot}),
            json!({"tracks":null}),
            Value::Null,
        ] {
            assert!(read(invalid).is_err());
        }
    }
}
