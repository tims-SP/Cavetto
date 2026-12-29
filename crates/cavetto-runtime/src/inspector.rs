//! D1–D3: Bounded Object Inspector, Generation-Scoped Handles, Redaction,
//! Framework Inspection Adapter Normalization, and Change Tracking (watch/diff/history).

use chrono::Utc;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use uuid::Uuid;

const HISTORY_CAPACITY: usize = 256;
const WATCH_CAPACITY: usize = 128;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DebugValue {
    Null,
    Boolean {
        value: bool,
    },
    Number {
        value: f64,
    },
    String {
        value: String,
    },
    Object {
        handle_id: String,
        type_name: String,
        field_count: usize,
    },
    Array {
        handle_id: String,
        len: usize,
    },
    Function {
        name: String,
        arity: Option<u32>,
    },
    Reference {
        handle_id: String,
    },
    Native {
        type_name: String,
        summary: String,
    },
    Accessor {
        key: String,
        has_getter: bool,
        has_setter: bool,
    },
    Redacted,
    Unavailable {
        reason: String,
    },
    OutOfScope,
    OptimizedOut,
    NotCaptured,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleSummary {
    pub module_id: String,
    pub owner_kind: String, // "application_provider" | "framework_adapter" | "rust_provider"
    pub generation_id: String,
    pub root_handle_id: String,
    pub capability_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeRecord {
    pub change_id: u64,
    pub module_id: String,
    pub generation_id: String,
    pub recorded_utc: String,
    pub diff_keys: Vec<String>,
    pub snapshot_summary: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpandPage {
    pub handle_id: String,
    pub generation_id: String,
    pub total_items: usize,
    pub offset: usize,
    pub limit: usize,
    pub entries: Vec<(String, DebugValue)>,
}

struct StoredObject {
    generation_id: String,
    raw: Value,
}

struct InspectorWatch {
    principal_id: String,
    generation_id: String,
    module_id: String,
    delivered_through: u64,
    overflowed: bool,
}

impl InspectorWatch {
    fn pending(&self, record: &ChangeRecord) -> bool {
        record.generation_id == self.generation_id
            && record.module_id == self.module_id
            && record.change_id > self.delivered_through
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InspectorWatchPage {
    events: Vec<ChangeRecord>,
    has_more: bool,
}

#[derive(Debug)]
pub(crate) enum InspectorWatchError {
    ModuleNotFound,
    WatchNotFound,
    Limit,
    Overflow,
}

impl InspectorWatchError {
    pub(crate) fn into_operation_error(self) -> (&'static str, String, bool) {
        let (code, message) = match self {
            Self::ModuleNotFound => ("NOT_FOUND", "no inspectable module with this moduleId in the current generation"),
            Self::WatchNotFound => ("NOT_FOUND", "no active inspector watch with this watchId"),
            Self::Limit => ("INSPECT_WATCH_LIMIT", "the active inspector watch limit was reached"),
            Self::Overflow => ("INSPECT_WATCH_OVERFLOW", "unread inspector changes were evicted; stop and start a new watch"),
        };
        (code, message.into(), false)
    }
}

struct InspectorInner {
    modules: BTreeMap<String, (ModuleSummary, Value)>,
    handles: BTreeMap<String, StoredObject>,
    redact_keys: Vec<String>,
    watched_modules: Vec<String>,
    watches: BTreeMap<String, InspectorWatch>,
    retired_generations: BTreeSet<String>,
    history: VecDeque<ChangeRecord>,
    next_seq: u64,
}

pub struct InspectorRegistry {
    inner: Mutex<InspectorInner>,
}

impl Default for InspectorRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl InspectorRegistry {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(InspectorInner {
                modules: BTreeMap::new(),
                handles: BTreeMap::new(),
                redact_keys: vec![
                    "password".into(),
                    "token".into(),
                    "secret".into(),
                    "apikey".into(),
                    "api_key".into(),
                    "authorization".into(),
                ],
                watched_modules: Vec::new(),
                watches: BTreeMap::new(),
                retired_generations: BTreeSet::new(),
                history: VecDeque::with_capacity(HISTORY_CAPACITY),
                next_seq: 1,
            }),
        }
    }

    pub fn add_redacted_key(&self, key: impl Into<String>) {
        let mut g = self.inner.lock();
        let k = key.into().to_ascii_lowercase();
        if !g.redact_keys.contains(&k) {
            g.redact_keys.push(k);
        }
    }

    pub fn register_module(
        &self,
        module_id: impl Into<String>,
        owner_kind: impl Into<String>,
        generation_id: &str,
        value: Value,
        capability_note: impl Into<String>,
    ) -> ModuleSummary {
        let mid = module_id.into();
        let mut g = self.inner.lock();
        g.next_seq += 1;
        let handle_id = format!("h-{}-{}", generation_id, g.next_seq);
        let summary = ModuleSummary {
            module_id: mid.clone(),
            owner_kind: owner_kind.into(),
            generation_id: generation_id.to_string(),
            root_handle_id: handle_id,
            capability_note: capability_note.into(),
        };
        if g.retired_generations.contains(generation_id) {
            return summary;
        }
        let previous = g.modules.get(&mid);
        let unchanged = previous.is_some_and(|(module, previous_value)| {
            module.generation_id == generation_id && previous_value == &value
        });
        let prev = previous.map(|(_, value)| value.clone());
        g.handles.insert(
            summary.root_handle_id.clone(),
            StoredObject {
                generation_id: generation_id.to_string(),
                raw: value.clone(),
            },
        );
        g.modules
            .insert(mid.clone(), (summary.clone(), value.clone()));

        if !unchanged && (g.watched_modules.contains(&mid) || prev.is_some()) {
            let mut diff_keys = Vec::new();
            if let (Some(Value::Object(old_m)), Value::Object(new_m)) = (&prev, &value) {
                for (k, nv) in new_m {
                    if old_m.get(k) != Some(nv) {
                        diff_keys.push(k.clone());
                    }
                }
                diff_keys.extend(
                    old_m
                        .keys()
                        .filter(|key| !new_m.contains_key(*key))
                        .cloned(),
                );
                diff_keys.sort();
            }
            let cid = g.next_seq;
            g.next_seq += 1;
            if g.history.len() == HISTORY_CAPACITY {
                let evicted = g.history.pop_front().expect("full history");
                for watch in g.watches.values_mut().filter(|watch| watch.pending(&evicted)) {
                    watch.overflowed = true;
                }
            }
            g.history.push_back(ChangeRecord {
                change_id: cid,
                module_id: mid,
                generation_id: generation_id.to_string(),
                recorded_utc: Utc::now().to_rfc3339(),
                diff_keys,
                snapshot_summary: Value::String("bounded_update".into()),
            });
        }
        summary
    }

    pub fn catalog(&self, current_generation: &str) -> Vec<ModuleSummary> {
        self.inner
            .lock()
            .modules
            .values()
            .filter(|(s, _)| s.generation_id == current_generation)
            .map(|(s, _)| s.clone())
            .collect()
    }

    fn to_debug_value(
        inner: &mut InspectorInner,
        generation_id: &str,
        key_hint: Option<&str>,
        val: &Value,
        depth: usize,
    ) -> DebugValue {
        if let Some(k) = key_hint {
            let kl = k.to_ascii_lowercase();
            if inner.redact_keys.iter().any(|r| kl.contains(r)) {
                return DebugValue::Redacted;
            }
        }
        match val {
            Value::Null => DebugValue::Null,
            Value::Bool(b) => DebugValue::Boolean { value: *b },
            Value::Number(n) => DebugValue::Number {
                value: n.as_f64().unwrap_or(0.0),
            },
            Value::String(s) => {
                if s == "[function]" {
                    DebugValue::Function {
                        name: key_hint.unwrap_or("anonymous").to_string(),
                        arity: None,
                    }
                } else {
                    let bounded = if s.len() > 2048 {
                        {
                            let mut end = 2048;
                            while !s.is_char_boundary(end) {
                                end -= 1;
                            }
                            format!("{}...(truncated)", &s[..end])
                        }
                    } else {
                        s.clone()
                    };
                    DebugValue::String { value: bounded }
                }
            }
            Value::Array(arr) => {
                inner.next_seq += 1;
                let hid = format!("h-{}-{}", generation_id, inner.next_seq);
                if depth < 8 {
                    inner.handles.insert(
                        hid.clone(),
                        StoredObject {
                            generation_id: generation_id.to_string(),
                            raw: val.clone(),
                        },
                    );
                }
                DebugValue::Array {
                    handle_id: hid,
                    len: arr.len(),
                }
            }
            Value::Object(map) => {
                if map.get("__accessor").and_then(Value::as_bool) == Some(true) {
                    return DebugValue::Accessor {
                        key: key_hint.unwrap_or("").to_string(),
                        has_getter: map.get("get").and_then(Value::as_bool).unwrap_or(true),
                        has_setter: map.get("set").and_then(Value::as_bool).unwrap_or(false),
                    };
                }
                inner.next_seq += 1;
                let hid = format!("h-{}-{}", generation_id, inner.next_seq);
                if depth < 8 {
                    inner.handles.insert(
                        hid.clone(),
                        StoredObject {
                            generation_id: generation_id.to_string(),
                            raw: val.clone(),
                        },
                    );
                }
                DebugValue::Object {
                    handle_id: hid,
                    type_name: map
                        .get("__type")
                        .and_then(Value::as_str)
                        .unwrap_or("Object")
                        .to_string(),
                    field_count: map.len(),
                }
            }
        }
    }

    pub fn read_module(
        &self,
        module_id: &str,
        current_generation: &str,
    ) -> Result<DebugValue, String> {
        let mut g = self.inner.lock();
        let (summary, val) = g
            .modules
            .get(module_id)
            .cloned()
            .ok_or_else(|| format!("module '{module_id}' not registered"))?;
        if summary.generation_id != current_generation {
            return Err(format!(
                "stale module '{module_id}' belongs to generation {} (current {current_generation})",
                summary.generation_id
            ));
        }
        Ok(Self::to_debug_value(
            &mut g,
            current_generation,
            None,
            &val,
            0,
        ))
    }

    pub fn expand_handle(
        &self,
        handle_id: &str,
        current_generation: &str,
        offset: usize,
        limit: usize,
    ) -> Result<ExpandPage, String> {
        let mut g = self.inner.lock();
        let obj = g
            .handles
            .get(handle_id)
            .ok_or_else(|| format!("invalid or disposed handle '{handle_id}'"))?;
        if obj.generation_id != current_generation {
            return Err(format!(
                "stale handle '{handle_id}' from generation {} (current {current_generation})",
                obj.generation_id
            ));
        }
        let raw = obj.raw.clone();
        let limit = limit.clamp(1, 100);
        let mut entries = Vec::new();
        let total = match &raw {
            Value::Object(map) => {
                for (k, v) in map.iter().skip(offset).take(limit) {
                    let dv = Self::to_debug_value(&mut g, current_generation, Some(k), v, 1);
                    entries.push((k.clone(), dv));
                }
                map.len()
            }
            Value::Array(arr) => {
                for (idx, v) in arr.iter().enumerate().skip(offset).take(limit) {
                    let dv = Self::to_debug_value(&mut g, current_generation, None, v, 1);
                    entries.push((idx.to_string(), dv));
                }
                arr.len()
            }
            _ => {
                entries.push((
                    "value".to_string(),
                    Self::to_debug_value(&mut g, current_generation, None, &raw, 1),
                ));
                1
            }
        };
        Ok(ExpandPage {
            handle_id: handle_id.to_string(),
            generation_id: current_generation.to_string(),
            total_items: total,
            offset,
            limit,
            entries,
        })
    }

    pub fn watch(&self, module_id: &str) {
        let mut g = self.inner.lock();
        let m = module_id.to_string();
        if !g.watched_modules.contains(&m) {
            g.watched_modules.push(m);
        }
    }

    pub(crate) fn start_watch(
        &self,
        module_id: &str,
        generation_id: &str,
        principal_id: &str,
    ) -> Result<String, InspectorWatchError> {
        let mut g = self.inner.lock();
        if !g.modules.get(module_id).is_some_and(|(module, _)| module.generation_id == generation_id) {
            return Err(InspectorWatchError::ModuleNotFound);
        }
        if g.watches.len() >= WATCH_CAPACITY {
            return Err(InspectorWatchError::Limit);
        }
        let watch_id = format!("watch-{}", Uuid::new_v4());
        let delivered_through = g.next_seq;
        g.watches.insert(watch_id.clone(), InspectorWatch {
            principal_id: principal_id.into(),
            generation_id: generation_id.into(),
            module_id: module_id.into(),
            delivered_through,
            overflowed: false,
        });
        Ok(watch_id)
    }

    pub(crate) fn read_watch(
        &self,
        watch_id: &str,
        generation_id: &str,
        principal_id: &str,
        limit: usize,
    ) -> Result<InspectorWatchPage, InspectorWatchError> {
        let mut g = self.inner.lock();
        let InspectorInner { watches, history, .. } = &mut *g;
        let watch = watches.get_mut(watch_id)
            .filter(|watch| watch.generation_id == generation_id && watch.principal_id == principal_id)
            .ok_or(InspectorWatchError::WatchNotFound)?;
        if watch.overflowed {
            return Err(InspectorWatchError::Overflow);
        }
        let mut pending = history.iter().filter(|entry| watch.pending(entry));
        let events: Vec<_> = pending.by_ref().take(limit).cloned().collect();
        let has_more = pending.next().is_some();
        if let Some(last) = events.last() {
            watch.delivered_through = last.change_id;
        }
        Ok(InspectorWatchPage { events, has_more })
    }

    pub(crate) fn stop_watch(
        &self,
        watch_id: &str,
        generation_id: &str,
        principal_id: &str,
    ) -> Result<(), InspectorWatchError> {
        let mut g = self.inner.lock();
        if !g.watches.get(watch_id).is_some_and(|watch| {
            watch.generation_id == generation_id && watch.principal_id == principal_id
        }) {
            return Err(InspectorWatchError::WatchNotFound);
        }
        g.watches.remove(watch_id);
        Ok(())
    }

    pub fn history(&self, module_id: Option<&str>, limit: usize) -> Vec<ChangeRecord> {
        self.inner
            .lock()
            .history
            .iter()
            .rev()
            .filter(|r| module_id.is_none_or(|m| r.module_id == m))
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn teardown_generation(&self, old_generation: &str) {
        let mut g = self.inner.lock();
        g.retired_generations.insert(old_generation.into());
        g.watches.retain(|_, watch| watch.generation_id != old_generation);
        g.handles
            .retain(|_, obj| obj.generation_id != old_generation);
        g.modules
            .retain(|_, (s, _)| s.generation_id != old_generation);
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn utf8_boundary_and_deleted_keys_are_inspectable() {
        let registry = InspectorRegistry::new();
        let summary = registry.register_module(
            "module",
            "app",
            "g1",
            json!({"text":"甲".repeat(684),"removed":1,"token":"private"}),
            "",
        );
        let page = registry
            .expand_handle(&summary.root_handle_id, "g1", 0, 50)
            .unwrap();
        assert!(page.entries.iter().any(|(k,v)| k=="text" && matches!(v,DebugValue::String{value} if value.starts_with('甲') && value.ends_with("...(truncated)"))));
        assert!(page
            .entries
            .iter()
            .any(|(k, v)| k == "token" && matches!(v, DebugValue::Redacted)));
        registry.register_module(
            "module",
            "app",
            "g1",
            json!({"text":"changed","token":"private"}),
            "",
        );
        assert!(registry.history(Some("module"), 1)[0]
            .diff_keys
            .iter()
            .any(|k| k == "removed"));
    }
    #[test]
    fn unchanged_same_generation_snapshot_does_not_append_history() {
        let registry = InspectorRegistry::new();
        registry.register_module("m", "app", "g1", json!({"value": 1}), "");
        registry.watch("m");
        let changed = json!({"value": 2});
        registry.register_module("m", "app", "g1", changed.clone(), "");
        let change_id = registry.history(Some("m"), 10)[0].change_id;
        registry.register_module("m", "app", "g1", changed.clone(), "");
        let history = registry.history(Some("m"), 10);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].change_id, change_id);
        assert_eq!(history[0].diff_keys, ["value"]);

        registry.register_module("m", "app", "g2", changed, "");
        let history = registry.history(Some("m"), 10);
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].generation_id, "g2");
        assert_eq!(history[1].change_id, change_id);
    }

    #[test]
    fn deletion_without_other_changes_is_in_history() {
        let registry = InspectorRegistry::new();
        registry.register_module("m", "app", "g1", json!({"keep":1,"removed":2}), "");
        registry.register_module("m", "app", "g1", json!({"keep":1}), "");
        assert_eq!(registry.history(Some("m"), 1)[0].diff_keys, vec!["removed"]);
    }
    #[test]
    fn fifty_one_entries_page_without_duplicates_and_reject_stale_handles() {
        let registry = InspectorRegistry::new();
        let summary =
            registry.register_module("array", "app", "g1", json!((0..51).collect::<Vec<_>>()), "");
        let first = registry
            .expand_handle(&summary.root_handle_id, "g1", 0, 50)
            .unwrap();
        let last = registry
            .expand_handle(&summary.root_handle_id, "g1", 50, 50)
            .unwrap();
        assert_eq!(first.total_items, 51);
        assert_eq!(last.entries.len(), 1);
        let keys = first
            .entries
            .iter()
            .chain(last.entries.iter())
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        assert_eq!(keys, (0..51).map(|i| i.to_string()).collect::<Vec<_>>());
        assert!(registry
            .expand_handle(&summary.root_handle_id, "g2", 0, 50)
            .unwrap_err()
            .contains("stale"));
        registry.teardown_generation("g1");
        assert!(registry
            .expand_handle(&summary.root_handle_id, "g1", 0, 50)
            .is_err());
    }
}
