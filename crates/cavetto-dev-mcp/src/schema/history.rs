//! Recording, replay and evidence coverage.
use super::{any_key, array, fallback, named, object, require_one, string, strings, uint};
use serde_json::{json, Value};

fn recording() -> Value {
    let mut schema = object(
        json!({
            "appId":string(), "captureSource":{"type":"boolean","default":false},
            "bundleBase64":string(), "artifactDigest":string(),
            "segmentMaxEntries":{"type":"integer","minimum":0,"default":64,
                "description":"The runtime keeps at least four entries per segment."},
            "manifest":{"type":"object","description":"Supplementary metadata. The connected host supplies execution identity."}
        }),
        &[],
    );
    fallback(&mut schema, "appId", "app_id");
    fallback(&mut schema, "artifactDigest", "artifact_digest");
    schema["if"] =
        json!({"required":["captureSource"],"properties":{"captureSource":{"const":true}}});
    schema["then"] = json!({"not":any_key(&["bundleBase64","artifactDigest","artifact_digest"])});
    schema
}

fn ingest() -> Value {
    let mut schema = object(
        json!({
            "family":strings(&["host_input","logical_clock","randomness","timer_fired","async_completion",
                "network_gateway","storage","native_capability","test_control","state_checkpoint"]),
            "replayPolicy":strings(&["deterministic","capture_result","virtualized","replay_stub","non_replayable"]),
            "originActor":string(),"payload":{},"interventionRef":{},
            "expectedStateHash":string(),"expectedSceneRev":uint()
        }),
        &[],
    );
    schema["properties"]["family"]["default"] = json!("state_checkpoint");
    schema["properties"]["replayPolicy"]["default"] = json!("capture_result");
    for (field, alternative) in [
        ("replayPolicy", "replay_policy"),
        ("originActor", "origin_actor"),
        ("expectedStateHash", "expected_state_hash"),
        ("expectedSceneRev", "expected_scene_rev"),
    ] {
        fallback(&mut schema, field, alternative);
    }
    schema
}

fn replay_overrides() -> Value {
    json!({"oneOf":[
        {"type":"object","additionalProperties":true,
            "patternProperties":{"^(0|[1-9][0-9]*)$":{}},
            "description":"Decimal sequence keys replace payloads. Other keys are retained as branch metadata only."},
        array(object(json!({"rec_seq":uint(), "payload":{}}), &["rec_seq"]))
    ]})
}

fn replay(name: &str) -> Value {
    let mut schema = named(object(json!({}), &[]), "replayId", "replay_id");
    match name {
        "replay.seek" => {
            schema["properties"]["seq"] = uint();
            fallback(&mut schema, "seq", "recSeq");
            require_one(&mut schema, &["seq", "recSeq"]);
        }
        "replay.fork" => {
            schema["properties"]["overrides"] = replay_overrides();
            schema["properties"]["seekSeq"] = uint();
            fallback(&mut schema, "seekSeq", "seq");
        }
        "replay.inspect" => schema["properties"]["query"] = string(),
        _ => {}
    }
    schema
}

fn coverage() -> Value {
    let mut schema = object(
        json!({
            "projectId":string(),"appId":string(),"featureId":string(),"dimension":string(),
            "targetProfile":{"type":"string","pattern":"\\S"},
            "state":{"type":"string","default":"executed","enum":["uncovered","executed","asserted","evidenced",
                "failed","inconclusive","unsupported","blocked"]},
            "runRef":string(),"evidenceRefs":array(string()),"metadata":{}
        }),
        &[],
    );
    for (field, alternative) in [
        ("featureId", "feature_id"),
        ("targetProfile", "target_profile"),
        ("runRef", "run_ref"),
        ("evidenceRefs", "evidence_refs"),
    ] {
        fallback(&mut schema, field, alternative);
    }
    named(schema, "behaviorId", "behavior_id")
}

pub(super) fn inputs(name: &str) -> Option<Value> {
    Some(match name {
        "record.start" => recording(),
        "record.ingest" => ingest(),
        "record.inspect" => named(object(json!({}), &[]), "recordingId", "recording_id"),
        "replay.open" => named(
            object(json!({"overrides":replay_overrides()}), &[]),
            "recordingId",
            "recording_id",
        ),
        "replay.seek" | "replay.step" | "replay.inspect" | "replay.diff" | "replay.fork"
        | "replay.close" => replay(name),
        "coverage.record" => coverage(),
        "coverage.report" | "coverage.gaps" => {
            object(json!({"featureId":string(),"feature_id":string()}), &[])
        }
        "coverage.explain" => {
            let mut schema = object(
                json!({"target":string(),"featureId":string(),"behaviorId":string()}),
                &[],
            );
            fallback(&mut schema, "featureId", "feature_id");
            fallback(&mut schema, "behaviorId", "behavior_id");
            require_one(
                &mut schema,
                &[
                    "target",
                    "featureId",
                    "behaviorId",
                    "feature_id",
                    "behavior_id",
                ],
            );
            schema
        }
        _ => return None,
    })
}
