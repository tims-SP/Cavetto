//! UI inspection, input and visual evidence share the runtime's wire vocabulary.
use super::{aliases, array, boolean, object, string, strings, uint};
use serde_json::{json, Value};

fn text() -> Value {
    json!({"type":["string","null"]})
}

fn count() -> Value {
    json!({"type":["integer","null"],"minimum":0})
}

fn projection(query: bool) -> Value {
    let mut schema = object(
        json!({
            "rootId":text(), "maxDepth":count(),
            "detail":{"type":["string","null"],"examples":["summary","full"]},
            "offset":count(), "limit":count()
        }),
        &[],
    );
    aliases(
        &mut schema,
        &[("rootId", "root_id"), ("maxDepth", "max_depth")],
    );
    let props = &mut schema["properties"];
    if query {
        for selector in ["id", "role", "name", "text", "test_id"] {
            props[selector] = text();
        }
        props["allowAmbiguous"] = json!({"type":"boolean","default":false});
        props["test_id"]["description"] =
            json!("Effective element ID. An explicit id takes precedence over testId.");
        aliases(
            &mut schema,
            &[("allowAmbiguous", "allow_ambiguous"), ("test_id", "testId")],
        );
    } else {
        props["sinceRevision"] = count();
        props["sinceObservationId"] = text();
        props["snapshotMode"] = json!({
            "type":["string","null"],
            "description":"Use \"logical\" for the logical scene. Otherwise prefer the rendered scene when available.",
            "examples":["logical"]
        });
        aliases(
            &mut schema,
            &[
                ("sinceRevision", "since_revision"),
                ("sinceObservationId", "since_observation_id"),
                ("snapshotMode", "snapshot_mode"),
            ],
        );
    }
    schema
}

fn wait() -> Value {
    let mut schema = object(
        json!({
            "id":text(), "text":text(), "ready":boolean(),
            "state":{"enum":["exists","absent","enabled","disabled",null]},
            "minSceneRevision":count(), "afterFrameSeq":count(), "operationId":text(),
            "timeoutMs":{"type":["integer","null"],"minimum":0,"default":8000,
                "description":"Runtime clamps the wait to 1..120000 ms."}
        }),
        &[],
    );
    schema["allOf"] = json!([
        {"anyOf":[
            {"required":["id"],"properties":{"id":string()}},
            {"properties":{"text":{"type":"null"},"state":{"type":"null"}}}
        ]},
        {"if":{"required":["state"],"properties":{"state":{"const":"absent"}}},
         "then":{"properties":{"text":{"type":"null"}}}}
    ]);
    schema
}

fn host_input() -> Value {
    let pair = json!({"type":["array","null"],"minItems":2,"maxItems":2,"items":{"type":"number"}});
    let mut schema = object(
        json!({
            "action":strings(&["click","double_click","pointer_down","pointer_move","pointer_up",
                "type","input","key_down","toggle","change","dismiss","scroll"]),
            "targetId":text(), "point":pair, "offset":pair, "scrollDelta":pair,
            "anchor":strings(&["center","top_left","top","top_right","left","right",
                "bottom_left","bottom","bottom_right"]),
            "clickCount":count(), "modifiers":{}, "value":{}, "allowAmbiguous":boolean()
        }),
        &["action"],
    );
    schema["anyOf"] = json!([
        {"required":["targetId"],"properties":{"targetId":string()}},
        {"required":["point"],"properties":{"point":{"type":"array"}}},
        {"properties":{"action":{"enum":["key_down","dismiss"]}}}
    ]);
    schema
}

fn geometry() -> Value {
    let axis = json!({"type":["integer","null"],"minimum":1,"maximum":16384});
    let mut schema = object(
        json!({
            "width":axis, "height":axis,
            "scaleFactor":{"type":["number","null"],"minimum":0.25,"maximum":8,"default":1}
        }),
        &[],
    );
    schema["description"] = json!("The scaled capture may contain at most 16777216 pixels.");
    aliases(&mut schema, &[("scaleFactor", "scale_factor")]);
    schema
}

fn golden(name: &str) -> Value {
    let mut schema = geometry();
    let props = &mut schema["properties"];
    props["actualPath"] = string();
    props["actualPngBase64"] = string();
    if name == "golden.diff" {
        props["expectedPath"] = string();
        props["expectedPngBase64"] = string();
        props["maxChannelDiff"] = json!({"type":"integer","minimum":0,"maximum":255,"default":0});
        props["maxMismatchRatio"] = json!({"type":"number","minimum":0,"maximum":1,"default":0});
        schema["oneOf"] = json!([{"required":["expectedPath"]},{"required":["expectedPngBase64"]}]);
    } else {
        props["manifestPath"] = string();
        props["entryName"] =
            json!({"type":"string","minLength":1,"description":"Single portable entry name"});
        props["profile"] = object(
            json!({
                "os":string(),"gpu_renderer":text(), "width":uint(),"height":uint(),
                "scale_factor":{"type":"number","default":1}
            }),
            &["os", "width", "height"],
        );
        if name == "golden.compare" {
            props["allowMismatch"] = boolean();
            props["persistArtifacts"] = boolean();
        }
        schema["required"] = json!(["manifestPath", "entryName"]);
    }
    schema["not"] = json!({"required":["actualPath","actualPngBase64"]});
    schema
}

pub(super) fn inputs(name: &str) -> Option<Value> {
    Some(match name {
        "ui.query" | "ui.observe" => projection(name == "ui.query"),
        "ui.wait" => wait(),
        "ui.diff" => object(
            json!({
                "fromObservationId":string(), "fromRevision":uint(),
                "toObservationId":string(), "toRevision":uint()
            }),
            &[],
        ),
        "host.input" => host_input(),
        "framework.invoke" => object(
            json!({
                "targetId":string(), "action":strings(&["click","input","type","toggle","change","dismiss"]),
                "value":{}
            }),
            &["targetId", "action"],
        ),
        "capture.render" => geometry(),
        "golden.compare" | "golden.diff" | "golden.update" => golden(name),
        "evidence.artifact.read" => object(
            json!({
                "relativeKey":string(), "offset":uint(), "limit":uint()
            }),
            &["relativeKey"],
        ),
        "inspect.read" => object(json!({"moduleId":string()}), &["moduleId"]),
        "inspect.history" => object(
            json!({
                "moduleId":string(), "limit":{"type":"integer","minimum":0,"default":20}
            }),
            &[],
        ),
        "session.lease.acquire" => object(
            json!({
                "role":{"type":"string","enum":["observer","controller","owner"],"default":"controller"},
                "ttlSecs":{"type":"integer","default":600}
            }),
            &[],
        ),
        "app.reload" | "app.update.reload" => {
            let mut schema = object(
                json!({
                    "bundlePath":string(), "bundleBytesBase64":string(),"bundleBase64":string(),
                    "manifest":{"type":["object","null"]},"reason":string(),
                    "restoreProviders":array(object(json!({
                        "providerId":string(),"field":string(),"value":{}
                    }), &["providerId","field","value"]))
                }),
                &[],
            );
            schema["if"] = json!({"anyOf":[{"required":["bundlePath"]},
                {"required":["bundleBytesBase64"]},{"required":["bundleBase64"]}]});
            schema["then"] =
                json!({"required":["manifest"],"properties":{"manifest":{"type":"object"}}});
            schema
        }
        _ => return None,
    })
}
