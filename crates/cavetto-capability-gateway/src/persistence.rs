//! Publish only complete files. On Unix the directory sync also commits the
//! name change. An error after rename means durability is unknown.
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;
use tempfile::NamedTempFile;

fn directory(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub(crate) fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    std::fs::File::open(directory(path))?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(crate) fn publish(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = NamedTempFile::new_in(directory(path))?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    sync_parent(path)
}

// A fresh installation starts empty. A malformed or unreadable store must
// never be overwritten by treating it as a new one.
const STORAGE_FAILURE: &str = "STORAGE_ERROR: app store unavailable";

fn read_app_map(path: &Path) -> Result<BTreeMap<String, Value>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| STORAGE_FAILURE.to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(_) => Err(STORAGE_FAILURE.to_owned()),
    }
}

pub(crate) fn kv_app_storage(root: &Path, action: &str, args: &Value) -> Result<Value, String> {
    std::fs::create_dir_all(root).map_err(|_| STORAGE_FAILURE.to_owned())?;
    // Multiple source instances can share one installation. A gateway's
    // per-generation mutex alone cannot serialize their read-modify-write.
    let _writer = if action == "set" {
        let lock = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("kv.lock"))
            .map_err(|_| STORAGE_FAILURE.to_owned())?;
        Some(crate::FileLock::acquire(lock).map_err(|_| STORAGE_FAILURE.to_owned())?)
    } else {
        None
    };
    let store_path = root.join("kv.json");
    let mut map: BTreeMap<String, Value> = read_app_map(&store_path)?;
    match action {
        "get" => {
            let key = args
                .get("key")
                .and_then(Value::as_str)
                .ok_or("missing key")?;
            Ok(json!({ "key": key, "value": map.get(key).cloned().unwrap_or(Value::Null) }))
        }
        "set" => {
            let key = args
                .get("key")
                .and_then(Value::as_str)
                .ok_or("missing key")?;
            // Compare under the same installation lock as publication. The
            // absent-key value matches the result returned by get.
            if let Some(expected) = args.get("expected") {
                if map.get(key).unwrap_or(&Value::Null) != expected {
                    return Err("Saved value changed. Reopen it and retry.".into());
                }
            }
            let val = args.get("value").cloned().unwrap_or(Value::Null);
            map.insert(key.to_string(), val);
            let bytes = serde_json::to_vec_pretty(&map).map_err(|_| STORAGE_FAILURE.to_owned())?;
            publish(&store_path, &bytes).map_err(|_| STORAGE_FAILURE.to_owned())?;
            Ok(json!({ "ok": true, "key": key }))
        }
        _ => Err(format!("unknown storage.app action '{action}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditional_storage_writes_keep_a_newer_value_and_unrelated_keys() {
        let dir = tempfile::tempdir().unwrap();
        let write = |args: Value| kv_app_storage(dir.path(), "set", &args);
        write(json!({"key":"neighbor","value":[1,2]})).unwrap();
        write(json!({"key":"view","expected":null,"value":"first"})).unwrap();
        let path = dir.path().join("kv.json");
        let before = std::fs::read(&path).unwrap();
        for expected in [Value::Null, json!("stale"), json!(["first"])] {
            let result = write(json!({"key":"view","expected":expected,"value":"replacement"}));
            assert!(result.is_err());
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        write(json!({"key":"view","expected":"first","value":"second"})).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved, json!({"view":"second","neighbor":[1,2]}));
    }

    #[test]
    fn conditional_writers_cannot_both_replace_the_same_snapshot() {
        use std::{sync::Barrier, thread};

        let dir = tempfile::tempdir().unwrap();
        let write = |args: Value| kv_app_storage(dir.path(), "set", &args);
        write(json!({"key":"neighbor","value":[1,2]})).unwrap();
        write(json!({"key":"view","value":"base"})).unwrap();
        let replace = |value: &str| write(json!({"key":"view","expected":"base","value":value}));
        let path = dir.path().join("kv.json");

        // A second source instance can see either a busy lock or a newer value.
        let start = Barrier::new(2);
        let attempt = |value: &str| {
            start.wait();
            replace(value)
        };
        let (left, right) = thread::scope(|scope| {
            let first = scope.spawn(|| attempt("left"));
            let second = scope.spawn(|| attempt("right"));
            (first.join().unwrap(), second.join().unwrap())
        });
        let (winner, loser, error) = match (left, right) {
            (Ok(_), Err(error)) => ("left", "right", error),
            (Err(error), Ok(_)) => ("right", "left", error),
            other => panic!("expected one successful publication, got {other:?}"),
        };
        let stale = "Saved value changed. Reopen it and retry.";
        assert!(error == STORAGE_FAILURE || error == stale);
        let published = std::fs::read(&path).unwrap();
        let saved: Value = serde_json::from_slice(&published).unwrap();
        assert_eq!(saved, json!({"view":winner,"neighbor":[1,2]}));

        // Once both descriptors have closed the old snapshot is still stale.
        assert_eq!(replace(loser).unwrap_err(), stale);
        assert_eq!(std::fs::read(&path).unwrap(), published);
        write(json!({"key":"view","expected":winner,"value":"current"})).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved, json!({"view":"current","neighbor":[1,2]}));
    }

    #[test]
    fn corrupt_store_get_and_set_are_storage_errors_and_preserve_original() {
        for original in [b"{".as_slice(), b"[1,2]".as_slice(), b"\xffprivate".as_slice()] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kv.json");
            std::fs::write(&path, original).unwrap();
            for action in ["get", "set"] {
                let error = kv_app_storage(dir.path(), action, &json!({"key":"note","value":"replacement"})).unwrap_err();
                assert_eq!(error, STORAGE_FAILURE);
                assert_eq!(std::fs::read(&path).unwrap(), original);
            }
        }
    }

    #[test]
    fn missing_store_is_empty_and_valid_store_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(kv_app_storage(dir.path(), "get", &json!({"key":"note"})).unwrap()["value"], Value::Null);
        assert!(!dir.path().join("kv.json").exists());
        kv_app_storage(dir.path(), "set", &json!({"key":"note","value":"saved"})).unwrap();
        assert_eq!(kv_app_storage(dir.path(), "get", &json!({"key":"note"})).unwrap()["value"], "saved");
    }

    #[test]
    fn unreadable_store_and_busy_writer_are_storage_failures() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("kv.json")).unwrap();
        assert_eq!(kv_app_storage(dir.path(), "get", &json!({"key":"note"})).unwrap_err(), STORAGE_FAILURE);
        let other = tempfile::tempdir().unwrap();
        let lock = std::fs::File::options().read(true).write(true).create(true).truncate(false)
            .open(other.path().join("kv.lock")).unwrap();
        let _held = crate::FileLock::acquire(lock).unwrap();
        assert_eq!(kv_app_storage(other.path(), "set", &json!({"key":"note","value":"x"})).unwrap_err(), STORAGE_FAILURE);
        assert!(!other.path().join("kv.json").exists());
    }
}
