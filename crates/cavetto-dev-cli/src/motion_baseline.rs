//! Read snapshot data from raw captures or successful CLI responses.
use serde_json::Value;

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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
