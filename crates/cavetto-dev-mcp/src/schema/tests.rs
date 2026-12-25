use crate::mcp_tools_manifest;
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[test]
fn every_listed_tool_has_an_explicit_input_contract() {
    let manifest = mcp_tools_manifest();
    let tools = manifest["tools"].as_array().unwrap();
    let mut names = BTreeSet::new();
    let mut parameterless = BTreeSet::new();
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        assert!(names.insert(name), "duplicate tool {name}");
        let input = &tool["inputSchema"];
        assert_eq!(input["type"], "object", "{name}");
        let fields = input["properties"].as_object().unwrap();
        assert_eq!(fields["leaseEpoch"]["type"], "integer", "{name}");
        assert_eq!(fields["leaseEpoch"]["minimum"], 0, "{name}");
        for required in input["required"].as_array().into_iter().flatten() {
            let key = required.as_str().unwrap();
            assert_ne!(key, "leaseEpoch", "{name}");
            assert!(
                fields.contains_key(key),
                "{name} requires unknown field {key}"
            );
        }
        if fields.len() == 1 {
            assert_eq!(input["additionalProperties"], false, "{name}");
            parameterless.insert(name);
        }
    }
    assert_eq!(names.len(), 146);
    // A method losing its useful properties must not silently look parameterless.
    assert_eq!(
        parameterless,
        BTreeSet::from([
            "session.status",
            "session.capabilities",
            "app.status",
            "ui.capture_frame",
            "inspect.catalog",
            "debug.targets.list",
            "debug.pause",
            "debug.detach",
            "debug.snapshot",
            "dev.hook.list",
            "motion.graph",
            "capability.list",
            "state.list",
            "fixture.list",
            "app.update.status",
            "app.update.eval_bench",
            "runtime.budgets.get",
            "job.list",
            "record.stop",
            "perf.snapshot",
            "perf.record.stop",
            "flight.status",
            "flight.dump",
            "platform.matrix",
            "storage.usage",
            "storage.sync"
        ])
    );
}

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
fn replay_accepts_sequence_maps_and_rule_lists() {
    for name in ["replay.open", "replay.fork"] {
        let schema = listed(name);
        let choices = &schema["properties"]["overrides"]["oneOf"];
        assert_eq!(choices[0]["type"], "object", "{name}");
        assert_eq!(choices[0]["additionalProperties"], true);
        assert_eq!(choices[0]["patternProperties"]["^(0|[1-9][0-9]*)$"], json!({}));
        assert_eq!(choices[1]["type"], "array");
        let rule = &choices[1]["items"];
        assert_eq!(rule["type"], "object");
        assert_eq!(rule["required"], json!(["rec_seq"]));
        assert_eq!(rule["properties"]["rec_seq"], json!({"type":"integer","minimum":0}));
        assert_eq!(rule["properties"]["payload"], json!({}));
    }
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
fn coverage_describes_states_and_query_keys() {
    let schema = listed("coverage.record");
    let state = &schema["properties"]["state"];
    assert_eq!(state["default"], "executed");
    assert_eq!(
        state["enum"],
        json!([
            "uncovered",
            "executed",
            "asserted",
            "evidenced",
            "failed",
            "inconclusive",
            "unsupported",
            "blocked"
        ])
    );
    let explain = listed("coverage.explain");
    for key in [
        "target",
        "featureId",
        "feature_id",
        "behaviorId",
        "behavior_id",
    ] {
        assert_eq!(explain["properties"][key]["type"], "string");
    }
}

#[test]
fn frame_edits_require_a_pause_as_well_as_both_edit_fields() {
    let schema = listed("debug.set_variable");
    assert_eq!(schema["required"], json!(["name", "value"]));
    let pause = json!({"anyOf":[{"required":["pauseId"]},{"required":["pause_id"]}]});
    assert!(schema["allOf"].as_array().unwrap().contains(&pause));
}

#[test]
fn restart_distinguishes_current_lease_from_optional_previous_lease() {
    let schema = listed("scenario.run");
    let fields = &schema["properties"];
    assert_eq!(fields["leaseEpoch"]["type"], "integer");
    assert_eq!(
        schema["allOf"][0]["then"]["required"],
        json!(["leaseEpoch", "restartFrom"])
    );
    let previous = &fields["restartFrom"];
    assert_eq!(previous["properties"]["leaseEpoch"]["type"], "integer");
    assert_eq!(
        previous["required"],
        json!(["pid", "sessionId", "processInstanceId"])
    );
}

#[test]
fn clock_modes_match_native_and_web_commands() {
    let mut modes = vec![
        "live",
        "live_debug",
        "deterministic",
        "deterministic_test",
        "virtual",
        "profile",
        "performance_profiling",
        "perf",
    ];
    let set = listed("test_control.clock.set_mode");
    assert_eq!(set["properties"]["mode"]["enum"], json!(modes));
    assert_eq!(set["required"], json!(["mode"]));
    // An omitted or empty mode preserves the clock mode on reset.
    modes.push("");
    let reset = listed("test_control.clock.reset");
    assert_eq!(reset["properties"]["mode"]["enum"], json!(modes));
    assert!(reset.get("required").is_none());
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
