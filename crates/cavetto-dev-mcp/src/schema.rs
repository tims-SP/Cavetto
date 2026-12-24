//! MCP discovery metadata. CavettoRuntime remains the only execution and admission path.
//! Spec: docs/specs/dev-runtime-control-plane.md (CTR-DEV-RUNTIME-DESIGN).
use serde_json::{json, Value};

mod ui;

fn object(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({"type":"object","properties":properties,"additionalProperties":true});
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

fn string() -> Value {
    json!({"type":"string"})
}

fn uint() -> Value {
    json!({"type":"integer","minimum":0})
}

fn boolean() -> Value {
    json!({"type":"boolean"})
}

fn strings(choices: &[&str]) -> Value {
    json!({"type":"string","enum":choices})
}

fn array(item: Value) -> Value {
    json!({"type":"array","items":item})
}

fn aliases(schema: &mut Value, pairs: &[(&str, &str)]) {
    for &(name, alias) in pairs {
        schema["properties"][alias] = schema["properties"][name].clone();
        // Serde aliases address one field. Both names in one request are duplicates.
        if schema.get("allOf").is_none() {
            schema["allOf"] = json!([]);
        }
        if let Some(rules) = schema["allOf"].as_array_mut() {
            rules.push(json!({"not":{"required":[name,alias]}}));
        }
    }
}

pub(super) fn inputs(name: &str) -> Option<Value> {
    ui::inputs(name)
}
