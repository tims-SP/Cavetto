//! Explicit desktop launch input only. No discovery in app storage or bundle metadata.
use cavetto_core::app::InstalledApp;
use cavetto_spidermonkey::{Bundle, Runtime, Target};
use serde::Deserialize;
use serde_json::json;
use std::{str::FromStr, sync::Arc};

/// Limits for one desktop Runtime. Separate --app processes count independently.
#[derive(Clone, Debug)]
pub struct LaunchLimits(Input);

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    turn_ms: u64,
    gc_heap_bytes: u32,
    total_workers: usize,
    group_workers: usize,
}

impl FromStr for LaunchLimits {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, String> {
        // Reject invalid input before Core begins a launch trial.
        if !raw.trim_start().starts_with('{') {
            return Err("expected a runtime policy JSON object".into());
        }
        let input: Input = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        if !(1..=3000).contains(&input.turn_ms)
            || !(16 << 20..=128 << 20).contains(&input.gc_heap_bytes)
            || input.total_workers == 0
            || input.group_workers == 0
        {
            return Err(
                "expected 1..3000 ms, 16..128 MiB JS GC heap and positive worker limits".into(),
            );
        }
        Ok(Self(input))
    }
}

const GROUP: &str = "selected";

pub(crate) fn activate(
    runtime: &mut Runtime,
    bundle: Bundle,
    app: Arc<InstalledApp>,
    limits: Option<&LaunchLimits>,
) -> Result<Target, String> {
    let Some(LaunchLimits(input)) = limits else {
        return runtime.activate_signed_app(bundle, app);
    };
    // The desktop launches one selected installation per process.
    let policy = json!({
        "total_workers": input.total_workers,
        "groups": [{"name": GROUP, "workers": input.group_workers}],
        "apps": [{
            "app": app.info.id, "installation": app.installation,
            "turn_ms": input.turn_ms, "gc_heap_bytes": input.gc_heap_bytes, "groups": [GROUP]
        }]
    });
    runtime.apply_runtime_policy(&policy.to_string(), &[&app])?;
    let target = runtime.activate_signed_app(bundle, app.clone())?;
    let usage = |group| -> Result<String, String> {
        let used = runtime.app_worker_owners(group)?.len();
        let limit = runtime
            .app_worker_limit(group)?
            .ok_or("missing worker limit")?;
        Ok(format!("{used}/{limit}"))
    };
    eprintln!(
        "Cavetto {}: turn {} ms, JS GC heap {} bytes, this Runtime main workers {}, selected group {}",
        app.info.id,
        runtime.app_turn_budget(target)?.as_millis(),
        runtime.app_gc_heap_bytes(target)?,
        usage(None)?,
        usage(Some(GROUP))?,
    );
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_cannot_supply_identity_or_skip_validation() {
        let mut input =
            json!({"turn_ms":500,"gc_heap_bytes":33554432,"total_workers":2,"group_workers":1});
        assert!(input.to_string().parse::<LaunchLimits>().is_ok());
        for key in ["app", "installation", "grants"] {
            input[key] = json!("fake");
            assert!(input.to_string().parse::<LaunchLimits>().is_err());
            input.as_object_mut().unwrap().remove(key);
        }
        for key in ["turn_ms", "gc_heap_bytes", "total_workers", "group_workers"] {
            let mut invalid = input.clone();
            invalid[key] = json!(0);
            assert!(invalid.to_string().parse::<LaunchLimits>().is_err());
        }
        assert!("[500,33554432,2,1]".parse::<LaunchLimits>().is_err());
    }
}
