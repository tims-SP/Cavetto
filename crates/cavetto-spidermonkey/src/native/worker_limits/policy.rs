//! Native host policy only. No file discovery, manifest policy or application RPC.
use super::{BTreeMap, Group, Runtime, Target, WorkerLimits};
use crate::spidermonkey::APP_GC_HEAP_BYTES;
use cavetto_core::app::InstalledApp;
use serde::Deserialize;
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuntimePolicy {
    total_workers: usize,
    groups: Vec<WorkerGroup>,
    apps: Vec<AppPolicy>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerGroup {
    name: String,
    workers: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppPolicy {
    app: String,
    installation: String,
    turn_ms: u64,
    gc_heap_bytes: u32,
    groups: Vec<String>,
}

impl Runtime {
    /// Replace all overrides from trusted host JSON, using Core's verified
    /// installation records as authority. Omitted installations use defaults.
    /// Worker admission changes immediately. VM limits apply at next launch.
    ///
    /// # Errors
    /// An unknown, duplicate, invalid or overcommitted entry rejects the
    /// entire document. No current generation is evicted or reconfigured.
    pub fn apply_runtime_policy(
        &mut self,
        json: &str,
        installed: &[&InstalledApp],
    ) -> Result<(), String> {
        self.apply_verified_policy(json, |id, key| {
            installed
                .iter()
                .any(|app| app.info.id == id && app.installation == key)
        })
    }

    fn apply_verified_policy(
        &mut self,
        json: &str,
        verified: impl Fn(&str, &str) -> bool,
    ) -> Result<(), String> {
        let policy: RuntimePolicy = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let mut groups = BTreeMap::new();
        for group in policy.groups {
            if group.name.trim().is_empty()
                || group.workers == 0
                || groups.contains_key(&group.name)
            {
                return Err("invalid or duplicate worker group".into());
            }
            groups.insert(
                group.name,
                Group {
                    limit: group.workers,
                    members: Vec::new(),
                },
            );
        }
        let mut turns = BTreeMap::new();
        let mut heaps = BTreeMap::new();
        for app in policy.apps {
            let key = (app.app, app.installation);
            let turn = Duration::from_millis(app.turn_ms);
            if !verified(&key.0, &key.1) || turns.contains_key(&key) {
                return Err("unverified or duplicate installation".into());
            }
            if turn.is_zero()
                || turn > self.turn_budget
                || !(16 << 20..=APP_GC_HEAP_BYTES).contains(&app.gc_heap_bytes)
            {
                return Err("invalid application turn or JS GC heap limit".into());
            }
            for name in app.groups {
                let group = groups.get_mut(&name).ok_or("unknown worker group")?;
                if group.members.contains(&key) {
                    return Err("duplicate worker group membership".into());
                }
                group.members.push(key.clone());
            }
            turns.insert(key.clone(), turn);
            heaps.insert(key, app.gc_heap_bytes);
        }
        if policy.total_workers == 0
            || self.owners(None).count() > policy.total_workers
            || groups
                .values()
                .any(|g| g.members.is_empty() || self.owners(Some(g)).count() > g.limit)
        {
            return Err("empty group or insufficient worker capacity".into());
        }
        self.worker_limits = WorkerLimits {
            total: Some(policy.total_workers),
            groups,
        };
        self.app_turn_budgets = turns;
        self.app_gc_heaps = heaps;
        Ok(())
    }

    /// Engine-checked nominal JS GC heap limit for this live generation.
    ///
    /// # Errors
    /// Rejects a stale target or unavailable worker.
    pub fn app_gc_heap_bytes(&self, target: Target) -> Result<u32, String> {
        self.lookup(target)?
            .worker
            .as_ref()
            .and_then(|w| w.app_gc_heap_bytes)
            .ok_or_else(|| "application worker unavailable".into())
    }

    /// Current main worker ceiling for a group or the runtime. None is unlimited.
    ///
    /// # Errors
    /// Rejects an unknown group.
    pub fn app_worker_limit(&self, group: Option<&str>) -> Result<Option<usize>, String> {
        match group {
            None => Ok(self.worker_limits.total),
            Some(name) => self
                .worker_limits
                .groups
                .get(name)
                .map(|g| Some(g.limit))
                .ok_or_else(|| "unknown worker group".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Bundle;
    use serde_json::json;
    use sha2::{Digest, Sha256};

    #[test]
    fn policy_is_atomic_and_only_new_vms_take_changed_limits() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let mut runtime = Runtime::new(root.path().into(), Duration::from_secs(3))?;
        let source = "globalThis.__cavettoReceive = x => JSON.stringify(x)";
        let bundle = Bundle::from_trusted_manifest(
            &json!({
                "artifact_id":"notes", "installation":"one",
                "artifact_digest":format!("{:x}", Sha256::digest(source.as_bytes())),
            })
            .to_string(),
            source.into(),
        )?;
        let mut policy = json!({
            "total_workers":3,"groups":[{"name":"pair","workers":2}],
            "apps":[{"app":"notes","installation":"one","turn_ms":500,
            "gc_heap_bytes":33554432,"groups":["pair"]}]
        });
        let first = runtime.activate(bundle.clone(), &[])?;
        // Even a matching live manifest is not an installation authority.
        assert!(runtime
            .apply_runtime_policy(&policy.to_string(), &[])
            .is_err());
        assert_eq!(runtime.app_worker_limit(None)?, None);
        let trusted = |id: &str, key: &str| id == "notes" && key == "one";
        runtime.apply_verified_policy(&policy.to_string(), trusted)?;
        assert_eq!(runtime.app_turn_budget(first)?, Duration::from_secs(3));
        assert_eq!(runtime.app_gc_heap_bytes(first)?, 128 << 20);
        let second = runtime.activate(bundle.clone(), &[])?;
        assert_eq!(runtime.app_gc_heap_bytes(second)?, 32 << 20);
        assert_eq!(runtime.app_turn_budget(second)?, Duration::from_millis(500));
        assert!(runtime.activate(bundle.clone(), &[]).is_err());
        policy["apps"][0]["turn_ms"] = json!(750);
        policy["apps"][0]["gc_heap_bytes"] = json!(64 << 20);
        for (pointer, value) in [
            ("/groups/0/workers", json!(1)),
            ("/total_workers", json!(1)),
            ("/apps/0/installation", json!("other")),
            ("/apps/0/groups", json!(["unknown"])),
            ("/apps/0/turn_ms", json!(3001)),
            ("/apps/0/gc_heap_bytes", json!(0)),
        ] {
            let mut invalid = policy.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(runtime
                .apply_verified_policy(&invalid.to_string(), trusted)
                .is_err());
        }
        let mut unknown = policy.clone();
        unknown["apps"][0]["grant"] = json!(true);
        assert!(runtime
            .apply_verified_policy(&unknown.to_string(), trusted)
            .is_err());
        assert_eq!(runtime.app_worker_limit(None)?, Some(3));
        assert_eq!(runtime.app_worker_limit(Some("pair"))?, Some(2));
        assert_eq!(runtime.app_worker_owners(Some("pair"))?, [first, second]);
        runtime.close(second)?;
        let old = runtime.reload(first, bundle.clone(), &[])?;
        assert!(runtime.app_gc_heap_bytes(first).is_err());
        assert_eq!(runtime.app_gc_heap_bytes(old)?, 32 << 20);
        assert_eq!(runtime.app_turn_budget(old)?, Duration::from_millis(500));
        runtime.apply_verified_policy(&policy.to_string(), trusted)?;
        let next = runtime.reload(old, bundle, &[])?;
        assert_eq!(runtime.app_gc_heap_bytes(next)?, 64 << 20);
        assert_eq!(runtime.app_turn_budget(next)?, Duration::from_millis(750));
        assert_eq!(runtime.message(next, &json!("ok"))?, "ok");
        Ok(())
    }
}
