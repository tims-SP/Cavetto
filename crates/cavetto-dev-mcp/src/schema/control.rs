//! Public Runtime input types for state, fixtures, permission-aware capabilities and test runs.
use super::{array, automation, boolean, fallback, named, object, optional, string, strings, uint};
use serde_json::{json, Value};

pub(super) fn intervention(mut schema: Value) -> Value {
    let props = &mut schema["properties"];
    props["reason"] = string();
    props["testRunId"] = string();
    props["stepId"] = string();
    props["ttlSeconds"] = uint();
    props["scope"] = strings(&[
        "operation",
        "op",
        "session",
        "test_run",
        "testrun",
        "scenario",
        "target",
    ]);
    schema
}

fn network() -> Value {
    let header = json!({"type":"array","items":string(),"minItems":2,"maxItems":2});
    object(
        json!({
            "method":string(), "url":string(), "headers":array(header), "body":optional(string()),
            "timeout_ms":{"type":"integer","minimum":0,"default":10000},
            "max_bytes":{"type":"integer","minimum":0,"default":1048576},
            "max_redirects":{"type":"integer","minimum":0,"maximum":255,"default":5}
        }),
        &["method", "url"],
    )
}

fn register_provider() -> Value {
    let field = object(
        json!({
            "field_name":string(), "field_type":{"type":"string","examples":["string","number","boolean","enum"]},
            "writable":boolean(), "redacted":boolean(), "allowed_values":array(json!({})),
            "max_bytes":optional(uint()), "description":string()
        }),
        &["field_name", "field_type", "writable", "redacted"],
    );
    let mut schema = object(
        json!({
            "ownerKind":{"type":"string","default":"application_provider"},
            "fields":array(field),"values":{"type":"object"}
        }),
        &[],
    );
    fallback(&mut schema, "ownerKind", "owner_kind");
    named(schema, "providerId", "provider_id")
}

fn edit() -> Value {
    let mut schema = object(
        json!({
            "field":string(),"value":{},"expectedRevision":uint(),"codeRevision":string()
        }),
        &["field", "value"],
    );
    fallback(&mut schema, "expectedRevision", "expected_revision");
    named(intervention(schema), "providerId", "provider_id")
}

fn dispatch() -> Value {
    let action = object(json!({"type":{"type":"string","minLength":1}}), &["type"]);
    let mut schema = object(
        json!({
            "storeId":{"type":"string","default":"default"},"action":action,
            "expectedEffect":string(),"codeRevision":string()
        }),
        &["action"],
    );
    fallback(&mut schema, "storeId", "store_id");
    intervention(schema)
}

fn test_run(name: &str) -> Value {
    let attempt = json!({"type":"string","minLength":1});
    let mut schema = match name {
        "test.step_begin" => object(
            json!({
                "label":string(),"attemptId":string(),"sourceFile":string(),"sourceLine":uint(),"barrierKind":string()
            }),
            &["label"],
        ),
        "test.step_end" => {
            let result = object(
                json!({
                    "passed":boolean(),"failureClassification":{"type":"string","examples":[
                        "application","test_code","synchronization","infrastructure","unsupported","inconclusive"]},
                    "receipt":{},"diagnostics":{}
                }),
                &["passed"],
            );
            named(result, "stepId", "step_id")
        }
        "test.finish" => object(json!({"passed":boolean(),"attemptId":attempt}), &["passed"]),
        "test.abort" => object(json!({"attemptId":attempt}), &[]),
        "test.attempt" => object(json!({"codeRevision":string()}), &[]),
        _ => object(json!({}), &[]),
    };
    if schema["properties"].get("attemptId").is_some() {
        fallback(&mut schema, "attemptId", "attempt_id");
    }
    named(schema, "runId", "run_id")
}

pub(super) fn inputs(name: &str) -> Option<Value> {
    Some(match name {
        "capability.invoke" => {
            // A file selection can only come from a trusted window.
            let mut schema = object(
                json!({
                    "capabilityId":{"type":"string","not":{"const":"file.picker"}},
                    "action":{"type":"string","default":"invoke"},
                    "args":{"type":"object","not":{"required":["picked_path"]}}
                }),
                &["capabilityId"],
            );
            schema["not"] = json!({"required":["picked_path"]});
            schema
        }
        "capability.network.request" => network(),
        "lifecycle.phase.set" => {
            let mut phase = strings(&[
                "active",
                "inactive",
                "background",
                "suspended",
                "terminating",
            ]);
            phase["default"] = json!("active");
            object(json!({"phase":phase}), &[])
        }
        "state.register_provider" => register_provider(),
        "state.read" => object(json!({"providerId":string(),"provider_id":string()}), &[]),
        "state.edit" => edit(),
        "state.dispatch" => dispatch(),
        "fixture.apply" => named(
            intervention(object(json!({"data":{}}), &[])),
            "fixtureId",
            "fixture_id",
        ),
        "fixture.remove" => named(
            object(json!({"interventionId":string()}), &[]),
            "fixtureId",
            "fixture_id",
        ),
        "mock.list" => object(json!({"portId":string()}), &[]),
        "mock.install" => intervention(automation::dependency()),
        "mock.remove" | "dev.fake.remove" => named(
            object(json!({"interventionId":string()}), &[]),
            "portId",
            "overrideId",
        ),
        "intervention.list" => object(
            json!({
                "sessionId":string(),"limit":{"type":"integer","minimum":0,"default":100},"status":string()
            }),
            &[],
        ),
        "intervention.inspect" | "intervention.revoke" | "intervention.rollback" => {
            let mut schema = object(json!({}), &[]);
            if name != "intervention.inspect" {
                schema["properties"]["reason"] = string();
            }
            if name == "intervention.rollback" {
                schema["properties"]["force"] = boolean();
            }
            named(schema, "interventionId", "id")
        }
        "test.start" => {
            let mut schema = object(
                json!({
                    "suiteId":{"type":"string","default":"default-suite"},
                    "targetProfile":object(json!({"os":string(),"framework":string(),"buildProfile":string()}), &[]),
                    "codeRevision":string()
                }),
                &[],
            );
            fallback(&mut schema, "suiteId", "suite_id");
            named(schema, "testName", "test_name")
        }
        "test.attempt" | "test.step_begin" | "test.step_end" | "test.finish" | "test.pause"
        | "test.resume" | "test.abort" | "test.inspect" => test_run(name),
        "test.list" | "record.list" => object(
            json!({"sessionId":string(),
            "limit":{"type":"integer","minimum":0,"default":50}}),
            &[],
        ),
        _ => return None,
    })
}
