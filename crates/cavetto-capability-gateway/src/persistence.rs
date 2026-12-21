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
fn read_app_map(path: &Path) -> Result<BTreeMap<String, Value>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("parse app store: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("read app store: {e}")),
    }
}

pub(crate) fn kv_app_storage(root: &Path, action: &str, args: &Value) -> Result<Value, String> {
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    // Multiple source instances can share one installation. A gateway's
    // per-generation mutex alone cannot serialize their read-modify-write.
    let _writer = if action == "set" {
        let lock = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("kv.lock"))
            .map_err(|e| e.to_string())?;
        Some(crate::FileLock::acquire(lock).map_err(|error| error.to_string())?)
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
            let val = args.get("value").cloned().unwrap_or(Value::Null);
            map.insert(key.to_string(), val);
            let bytes = serde_json::to_vec_pretty(&map).map_err(|e| e.to_string())?;
            publish(&store_path, &bytes).map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "key": key }))
        }
        _ => Err(format!("unknown storage.app action '{action}'")),
    }
}
