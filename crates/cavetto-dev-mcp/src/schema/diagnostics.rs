//! Typed discovery metadata for debugger, trace and diagnostic requests.
use super::{
    aliases, array, boolean, control, fallback, named, number, object, optional, require_one,
    string, strings, uint,
};
use serde_json::{json, Value};

fn frame(edit: bool) -> Value {
    let mut schema = object(
        json!({
            "frameIndex":{"type":"integer","minimum":0,"maximum":4294967295_u64,"default":0},
            "expectedCodeRevision":string(),"reason":string(),"testRunId":string(),"stepId":string()
        }),
        &[],
    );
    aliases(&mut schema, &[("frameIndex", "frame_index")]);
    let mut schema = named(schema, "pauseId", "pause_id");
    if edit {
        schema["properties"]["name"] = json!({"type":"string","minLength":1,"maxLength":512,
            "description":"The schema bounds characters. Runtime additionally checks that the encoded name fits in 512 UTF-8 bytes."});
        schema["properties"]["value"] = json!({});
        schema["required"] = json!(["name", "value"]);
        schema
    } else {
        named(schema, "expression", "expr")
    }
}

fn source_map() -> Value {
    let index = json!({"type":["integer","null"],"minimum":0,"maximum":4294967295_u64});
    let owner = object(
        json!({
            "instance_id":string(),"component_name":string(),"parent_instance_id":optional(string()),
            "node_ids":array(uint()),"generated_line":index,"generated_column":index,
            "source_file":optional(string()),"source_line":index,"source_column":index
        }),
        &["instance_id", "component_name", "node_ids"],
    );
    let mut schema = object(
        json!({
            "mapJson":string(),"codeRevision":string(),"artifactDigest":string(),"ownership":array(owner)
        }),
        &["mapJson"],
    );
    schema["not"] = json!({"required":["mapPath"]});
    schema
}

fn evaluation() -> Value {
    let mut schema = object(
        json!({
            "source":string(),"expression":string(),"expr":string(),"expectedEngine":string(),
            "expectedCodeRevision":string(),"sourceUrl":string(),"reason":string(),"testRunId":string(),"stepId":string(),
            "budget":object(json!({
                "maxSourceBytes":{"type":"integer","minimum":0,"default":262144},
                "maxOutputBytes":{"type":"integer","minimum":0,"default":131072}
            }), &[])
        }),
        &[],
    );
    require_one(&mut schema, &["source", "expression", "expr"]);
    schema
}

fn gesture() -> Value {
    let pair = json!({"type":"array","minItems":2,"maxItems":2,"items":number()});
    object(
        json!({
            "kind":strings(&["tap","long_press","swipe","drag","scroll"]),
            "target_id":optional(string()),"start":pair,"end":optional(pair),
            "steps":{"type":"integer","minimum":0,"default":4},
            "duration_ms":uint(),"delta_y":optional(number())
        }),
        &["kind", "start"],
    )
}

fn stress(shrink: bool) -> Value {
    let steps = array(object(
        json!({"method":string(),"params":{"type":"object"}}),
        &["method"],
    ));
    if shrink {
        return object(
            json!({
                "steps":steps,"failureCode":string(),"requireMethod":string()
            }),
            &["steps"],
        );
    }
    let fault = object(
        json!({
            "portId":string(), "delayMs":uint(), "failures":{"type":"integer","minimum":0,"maximum":4294967295_u64},
            "errorCode":string(),"errorMessage":string()
        }),
        &["portId"],
    );
    object(
        json!({
            "workers":{"type":"integer","minimum":0,"default":2,"description":"Runtime clamps to 1..32."},
            "iterations":{"type":"integer","minimum":0,"default":20,"description":"Runtime clamps to 1..10000."},
            "steps":steps,"captureFirstFailure":boolean(),"compoundFaults":array(fault)
        }),
        &[],
    )
}

pub(super) fn inputs(name: &str) -> Option<Value> {
    Some(match name {
        "debug.stack" => object(json!({"pauseId":string()}), &["pauseId"]),
        "debug.step_over" | "debug.step_into" | "debug.step_out" | "debug.continue" => object(
            json!({
                "pauseId":string(), "commandSeq":{"type":"integer","minimum":1,"default":1}
            }),
            &["pauseId"],
        ),
        "debug.breakpoints.set" => object(
            json!({
                "file":string(),"line":{"type":"integer","minimum":1,"maximum":4294967295_u64}
            }),
            &["file", "line"],
        ),
        "debug.set_variable" | "debug.eval_frame" => frame(name == "debug.set_variable"),
        "debug.sourcemap.load" => source_map(),
        "dev.eval" => evaluation(),
        "dev.hook.install" => named(
            object(
                json!({
                    "family":strings(&["lifecycle","observability","intervention"]),
                    "enabled":boolean(),"targetFn":string(),"conditionExpr":string(),"onMatchJs":string()
                }),
                &[],
            ),
            "hookId",
            "id",
        ),
        "dev.hook.remove" => named(object(json!({}), &[]), "hookId", "id"),
        "dev.fake.install" => {
            let mut schema = object(
                json!({
                    "portId":string(),"overrideId":string(),"spied":boolean(),"stubResponse":{},
                    "handlerJs":string(),"initialState":{},"scriptedResponses":array(json!({}))
                }),
                &["portId"],
            );
            fallback(&mut schema, "overrideId", "id");
            control::intervention(schema)
        }
        "trace.query" => object(
            json!({
                "operationId":string(),"traceId":string(),"eventName":string(),"sessionId":string(),
                "afterSeq":uint(),"level":string(),"limit":{"type":"integer","minimum":0,"default":100}
            }),
            &[],
        ),
        "diagnostics.query" => object(
            json!({
                "sessionId":string(),"operationId":string(),
                "limit":{"type":"integer","minimum":0,"default":50,"description":"Runtime clamps to 1..500."}
            }),
            &[],
        ),
        "perf.record.start" => object(json!({"level":strings(&["off","lightweight","deep"])}), &[]),
        "perf.diff" => named(
            named(object(json!({}), &[]), "baselineId", "baseline"),
            "currentId",
            "current",
        ),
        "flight.configure" => object(json!({"capacity":uint(),"clear":boolean()}), &[]),
        "gesture.trajectory" => gesture(),
        "stress.run" | "replay.shrink" => stress(name == "replay.shrink"),
        "fuzz.explore" => object(
            json!({
                "seed":uint(),"targetIds":array(string()),
                "steps":{"type":"integer","minimum":0,"default":20,"description":"Runtime clamps to 1..500."}
            }),
            &[],
        ),
        _ => return None,
    })
}
