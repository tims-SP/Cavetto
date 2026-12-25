//! MCP discovery metadata. CavettoRuntime remains the only execution and admission path.
//! Spec: docs/specs/dev-runtime-control-plane.md (CTR-DEV-RUNTIME-DESIGN).
use serde_json::{json, Value};

mod automation;
mod control;
mod diagnostics;
mod history;
mod operations;
#[cfg(test)]
mod tests;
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

fn number() -> Value {
    json!({"type":"number"})
}

fn optional(value: Value) -> Value {
    json!({"anyOf":[value,{"type":"null"}]})
}

fn wrapped(key: &str, body: Value) -> Value {
    let mut schema = object(body["properties"].clone(), &[]);
    schema["properties"][key] = body.clone();
    schema["if"] = json!({"not":{"required":[key]}});
    schema["then"] = body;
    schema
}

fn any_key(keys: &[&str]) -> Value {
    let options: Vec<_> = keys.iter().map(|key| json!({"required":[key]})).collect();
    json!({"anyOf":options})
}

fn require_one(schema: &mut Value, keys: &[&str]) {
    if schema.get("allOf").is_none() {
        schema["allOf"] = json!([]);
    }
    if let Some(rules) = schema["allOf"].as_array_mut() {
        rules.push(any_key(keys));
    }
}

fn named(mut schema: Value, key: &str, alternate: &str) -> Value {
    schema["properties"][key] = string();
    fallback(&mut schema, key, alternate);
    require_one(&mut schema, &[key, alternate]);
    schema
}

// These readers use get(primary).or_else(get(fallback)). Unlike Serde
// aliases they accept both spellings and prefer the first.
fn fallback(schema: &mut Value, name: &str, alternate: &str) {
    schema["properties"][alternate] = schema["properties"][name].clone();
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
        .or_else(|| operations::inputs(name))
        .or_else(|| automation::inputs(name))
        .or_else(|| control::inputs(name))
        .or_else(|| history::inputs(name))
        .or_else(|| diagnostics::inputs(name))
}
