//! Runtime budgets, batch jobs, storage selection and application updates.
use super::{aliases, any_key, array, boolean, fallback, object, string, strings, uint};
use serde_json::{json, Value};

fn budgets() -> Value {
    let limit = json!({"type":["integer","null"],"minimum":1});
    let mut schema = object(
        json!({
            "maxSteps":limit, "maxDurationMs":limit, "maxConcurrency":limit, "maxMemoryMb":limit,
            "maxOutputBytes":{"type":["integer","null"],"minimum":64}
        }),
        &[],
    );
    aliases(
        &mut schema,
        &[
            ("maxSteps", "max_steps"),
            ("maxDurationMs", "max_duration_ms"),
            ("maxConcurrency", "max_concurrency"),
            ("maxMemoryMb", "max_memory_mb"),
            ("maxOutputBytes", "max_output_bytes"),
        ],
    );
    schema["description"] =
        json!("Applies one patch. Null or omitted limits keep their previous value.");
    schema
}

fn batch(async_job: bool) -> Value {
    let mut step = object(
        json!({"method":string(),"params":{"type":"object"}}),
        &["method"],
    );
    if !async_job {
        step["properties"]["method"]["not"] = json!({"enum":["operation.batch","job.submit"]});
    }
    let mut schema = object(
        json!({
            "steps":array(step), "stopOnError":{"type":"boolean","default":true},
            "budget":object(json!({"maxSteps":uint(),"maxDurationMs":uint()}), &[])
        }),
        &[],
    );
    if async_job {
        let props = &mut schema["properties"];
        props["kind"] =
            json!({"type":"string","default":"batch","examples":["batch","delay_probe"]});
        props["idempotencyKey"] = string();
        props["stepDelayMs"] = uint();
        props["stepsCount"] = json!({"type":"integer","minimum":0,"default":5,
            "description":"Number of probe steps for delay_probe."});
        fallback(&mut schema, "idempotencyKey", "idempotency_key");
        schema["anyOf"] = json!([
            {"required":["kind"],"properties":{"kind":{"const":"delay_probe"}}},
            {"required":["steps"],"properties":{"steps":{"minItems":1}}}
        ]);
    } else {
        schema["required"] = json!(["steps"]);
    }
    schema
}

fn storage(name: &str) -> Value {
    let app = json!({"type":"string","maxLength":128,"pattern":"^[A-Za-z0-9][A-Za-z0-9._-]*$"});
    let mut schema = match name {
        "storage.cleanup" => {
            let mut schema = object(
                json!({
                    "scope":{"type":"string","default":"all_caches",
                        "enum":["system_caches","system","all_caches","caches",
                            "app_caches","apps","retained_app_sandbox","retained"]},
                    "app":{"anyOf":[app,{"type":"null"}]}
                }),
                &[],
            );
            schema["allOf"] = json!([
                {"if":{"required":["app"],"properties":{"app":{"type":"string"}}},
                 "then":{"required":["scope"],"properties":{"scope":{"enum":[
                     "app_caches","apps","retained_app_sandbox","retained"]}}}},
                {"if":{"required":["scope"],"properties":{"scope":{"enum":["retained_app_sandbox","retained"]}}},
                 "then":{"required":["app"],"properties":{"app":app}}}
            ]);
            schema
        }
        "storage.export" => {
            let mut schema = object(
                json!({
                    "destDir":{"type":"string","pattern":"\\S","not":{"pattern":"\\u0000"}},
                    "paths":{"type":["array","null"],"uniqueItems":true,
                        "items":{"type":"string","minLength":1,
                            "pattern":r"^(?!\s)(?!.*\s$)(?!.*[\x00-\x1f\x7f\\])(?:(?!\.|[a-zA-Z]:)(?=[^/]*[^\s/])[^/]+/){0,5}(?!\.|[a-zA-Z]:)(?=[^/]*[^\s/])[^/]+$",
                            "description":"Relative Cavetto Home file, at most six non-hidden path components."}}
                }),
                &[],
            );
            fallback(&mut schema, "destDir", "dest_dir");
            schema["oneOf"] = json!([{"required":["destDir"]},{"required":["dest_dir"]}]);
            schema
        }
        "storage.uninstall" => object(
            json!({
                "app":app,"level":{"type":"string","default":"retain","enum":[
                    "retain","retain_app_data","retain-app-data","delete_app_data","delete-app-data","delete"]}
            }),
            &["app"],
        ),
        _ => object(json!({}), &[]),
    };
    schema["additionalProperties"] = json!(false);
    schema
}

fn manifest() -> Value {
    let module = object(
        json!({
            "module_id":string(),"digest":string(),"hmr_accepted":boolean(),"state_policy":string()
        }),
        &["module_id", "digest"],
    );
    object(
        json!({
            "artifact_id":{"type":"string","pattern":"\\S"},
            "artifact_digest":{"type":"string","minLength":8},
            "code_revision":{"type":"string","pattern":"\\S"},"framework":string(),
            "build_profile":{"type":"string","default":"debug"},
            "artifact_format":strings(&["source_js"]),
            "sourcemap_digest":{"type":["string","null"]},"modules":array(module)
        }),
        &[
            "artifact_id",
            "artifact_digest",
            "code_revision",
            "framework",
        ],
    )
}

fn bundle(validate: bool) -> Value {
    let mut schema = object(
        json!({
            "bundlePath":string(),"bundleBytesBase64":string(),"bundleBase64":string()
        }),
        &[],
    );
    let selection = ["bundlePath", "bundleBytesBase64", "bundleBase64"];
    schema["allOf"] = json!([
        {"not":{"required":["bundlePath","bundleBytesBase64"]}},
        {"not":{"required":["bundlePath","bundleBase64"]}},
        {"not":{"required":["bundleBytesBase64","bundleBase64"]}}
    ]);
    let mut verified = manifest();
    if validate {
        if let (Some(props), Some(fields)) = (
            schema["properties"].as_object_mut(),
            verified["properties"].as_object(),
        ) {
            props.extend(fields.clone());
        }
        schema["anyOf"] = json!([{"required":["manifest"]},{"required":verified["required"]}]);
        schema["properties"]["manifest"] = verified;
    } else {
        verified["type"] = json!(["object", "null"]);
        schema["properties"]["manifest"] = verified;
        schema["properties"]["reason"] = string();
        schema["properties"]["restoreProviders"] = array(object(
            json!({
                "providerId":string(),"field":string(),"value":{}
            }),
            &["providerId", "field", "value"],
        ));
        schema["if"] = any_key(&selection);
        schema["then"] =
            json!({"required":["manifest"],"properties":{"manifest":{"type":"object"}}});
    }
    schema
}

fn update_module() -> Value {
    let mut schema = object(
        json!({
            "source":string(),"moduleId":string(),"codeRevision":string(),"artifactDigest":string(),
            "hmrAccepted":{"type":"boolean","default":true},"statePolicy":{"type":"string","default":"preserve"}
        }),
        &["source"],
    );
    for (key, alternate) in [
        ("moduleId", "module_id"),
        ("codeRevision", "code_revision"),
        ("artifactDigest", "artifact_digest"),
        ("hmrAccepted", "hmr_accepted"),
        ("statePolicy", "state_policy"),
    ] {
        fallback(&mut schema, key, alternate);
    }
    schema["allOf"] = json!([
        any_key(&["moduleId", "module_id"]),
        any_key(&["codeRevision", "code_revision"]),
        any_key(&["artifactDigest", "artifact_digest"])
    ]);
    schema
}

pub(super) fn inputs(name: &str) -> Option<Value> {
    Some(match name {
        "runtime.budgets.set" => budgets(),
        "operation.batch" | "job.submit" => batch(name == "job.submit"),
        "job.status" | "job.cancel" => object(json!({"jobId":string()}), &["jobId"]),
        "job.wait" => object(
            json!({
                "jobId":string(),"timeoutMs":{"type":"integer","minimum":0,"default":5000}
            }),
            &["jobId"],
        ),
        "cursor.subscribe" => object(
            json!({
                "sessionId":string(), "eventNamePrefix":string(), "operationId":string(), "afterSeq":uint()
            }),
            &[],
        ),
        "cursor.read" => object(
            json!({
                "cursorId":string(), "afterSeq":uint(),"limit":{"type":"integer","minimum":0,"default":50}
            }),
            &["cursorId"],
        ),
        "cursor.unsubscribe" => object(json!({"cursorId":string()}), &["cursorId"]),
        "storage.usage" | "storage.cleanup" | "storage.export" | "storage.uninstall"
        | "storage.sync" => storage(name),
        "app.update.validate" | "app.reload" | "app.update.reload" => {
            bundle(name == "app.update.validate")
        }
        "app.update.module" => update_module(),
        "app.update.receipts" => object(json!({"sessionId":string(),"limit":uint()}), &[]),
        _ => return None,
    })
}
