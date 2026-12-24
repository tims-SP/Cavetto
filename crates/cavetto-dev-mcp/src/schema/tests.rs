use crate::mcp_tools_manifest;
use serde_json::{json, Value};

fn listed(name: &str) -> Value {
    mcp_tools_manifest()["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == name)
        .unwrap()["inputSchema"]
        .clone()
}

#[test]
fn storage_selection_is_closed_without_losing_the_lease_or_aliases() {
    for name in [
        "storage.usage",
        "storage.cleanup",
        "storage.export",
        "storage.uninstall",
        "storage.sync",
    ] {
        let schema = listed(name);
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["leaseEpoch"]["minimum"], 0);
    }
    let export = listed("storage.export");
    assert_eq!(
        export["oneOf"],
        json!([{"required":["destDir"]},{"required":["dest_dir"]}])
    );
    assert_eq!(export["properties"]["paths"]["uniqueItems"], true);
    assert_eq!(
        listed("storage.uninstall")["properties"]["level"]["default"],
        "retain"
    );
    assert_eq!(
        listed("storage.cleanup")["properties"]["scope"]["default"],
        "all_caches"
    );
}

#[test]
fn clients_can_distinguish_batch_jobs_and_incremental_budget_updates() {
    let batch = listed("operation.batch");
    assert_eq!(batch["required"], json!(["steps"]));
    assert_eq!(
        batch["properties"]["steps"]["items"]["required"],
        json!(["method"])
    );
    let job = listed("job.submit");
    assert_eq!(job["properties"]["stepsCount"]["default"], 5);
    let limits = listed("runtime.budgets.set");
    for field in [
        "maxSteps",
        "maxConcurrency",
        "maxMemoryMb",
        "maxDurationMs",
        "max_steps",
    ] {
        assert_eq!(limits["properties"][field]["minimum"], 1);
    }
    assert_eq!(limits["properties"]["maxOutputBytes"]["minimum"], 64);
}

#[test]
fn replay_clock_and_motion_cursors_bound_host_work() {
    let trajectory = listed("ui.trajectory");
    assert_eq!(trajectory, listed("motion.replay"));
    let steps = &trajectory["properties"]["steps"];
    assert_eq!(steps["minItems"], 1);
    assert_eq!(steps["maxItems"], 4096);
    assert_eq!(steps["items"]["properties"]["dtMs"]["maximum"], 60000);
    assert_eq!(
        listed("test_control.clock.advance")["properties"]["delta_ms"]["maximum"],
        60000
    );
    let watch = listed("motion.watch");
    assert_eq!(watch["properties"]["limit"]["maximum"], 4096);
    let cursor = &watch["properties"]["after"]["anyOf"][0];
    assert_eq!(cursor["properties"]["sequence"]["type"], "string");
    assert_eq!(
        cursor["required"],
        json!(["generationId", "sequence", "stateDigest"])
    );
}
