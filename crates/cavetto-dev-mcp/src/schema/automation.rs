//! Discovery for deterministic test control, motion and scenarios.
use super::{any_key, array, boolean, number, object, optional, string, strings, uint, wrapped};
use serde_json::{json, Value};

fn clock(name: &str) -> Value {
    // Publish the spellings shared by Rune's native and Web clock commands.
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
    if name == "test_control.clock.reset" {
        modes.push("");
    }
    let mode = strings(&modes);
    let ms = json!({"type":"number","minimum":0,"maximum":60000});
    match name {
        "test_control.clock.set_mode" => object(json!({"mode":mode}), &["mode"]),
        "test_control.clock.reset" => {
            object(json!({"mode":mode,"startUs":uint(),"start_us":uint()}), &[])
        }
        "test_control.clock.advance" => {
            let mut schema = object(json!({"deltaMs":ms,"delta_ms":ms}), &[]);
            schema["allOf"] = json!([any_key(&["deltaMs", "delta_ms"])]);
            schema
        }
        _ => object(json!({"dtMs":ms,"dt_ms":ms}), &[]),
    }
}

fn motion_watch() -> Value {
    let track = json!({"type":["string","null"],"minLength":1});
    let cursor = object(
        json!({
            "generationId":string(),"trackId":track,
            "sequence":{"type":"string","pattern":"^[0-9]+$","description":"Decimal u64 watermark."},
            "stateDigest":{"type":"string","pattern":"^[0-9a-fA-F]{64}$"}
        }),
        &["generationId", "sequence", "stateDigest"],
    );
    object(
        json!({
            "trackId":track,"after":optional(cursor),
            "limit":{"type":["integer","null"],"minimum":1,"maximum":4096,"default":200}
        }),
        &[],
    )
}

fn trajectory() -> Value {
    let id = json!({"type":"string","pattern":"\\S","maxLength":256});
    let coordinate = json!({"type":"number","minimum":-1e8,"maximum":1e8});
    let viewport = json!({"type":"number","minimum":1,"maximum":1e8});
    let content = json!({"type":"number","minimum":0,"maximum":1e8});
    let step = object(
        json!({
            "kind":strings(&["scroll_register","pointer_down","pointer_move","pointer_up","step_ms"]),
            "targetId":id,"scrollId":id,"parentScrollId":optional(id),
            "viewportWidth":viewport,"viewportHeight":viewport,"contentWidth":content,"contentHeight":content,
            "x":coordinate,"y":coordinate,"dtMs":{"type":"number","minimum":0,"maximum":60000}
        }),
        &["kind"],
    );
    let steps = json!({"type":"array","items":step,"minItems":1,"maxItems":4096,
        "description":"Ordered steps, at most 60000 ms of total simulated time."});
    let mut schema = object(json!({"steps":steps,"events":steps}), &[]);
    schema["allOf"] = json!([any_key(&["steps", "events"])]);
    schema
}

fn assertion(family: &str, fields: Value, required: &[&str]) -> Value {
    let mut keys = vec!["family"];
    keys.extend_from_slice(required);
    let mut result = object(fields, &keys);
    result["properties"]["family"] = json!({"const":family});
    result
}

fn motion_spec() -> Value {
    let rect = optional(object(
        json!({
            "x":number(),"y":number(),"width":number(),"height":number()
        }),
        &["x", "y", "width", "height"],
    ));
    let channel = strings(&[
        "opacity",
        "left",
        "top",
        "width",
        "height",
        "rect",
        "point",
        "size",
        "padding",
        "gap",
        "corner_radius",
        "corner_radii",
        "background",
        "linear_gradient",
        "color",
        "border_color",
        "border_width",
        "box_shadow",
        "font_size",
        "numeric_value",
        "path_progress",
        "clip_rect",
        "transform_2d",
        "transform_3d",
        "content_blur",
        "backdrop_blur",
        "scroll_offset",
        "z_index",
    ]);
    let variants = [
        assertion(
            "track_lifecycle",
            json!({"track_id":string(),"expected_state":
            strings(&["pending","running","paused","interrupted","completed","cancelled","unsupported"])}),
            &["track_id", "expected_state"],
        ),
        assertion(
            "spatial_envelope",
            json!({"element_id":string(),"channel":channel,
            "min_value":optional(number()),"max_value":optional(number()),"min_rect":rect,"max_rect":rect}),
            &["element_id", "channel"],
        ),
        assertion(
            "continuity",
            json!({"element_id":string(),"channel":channel,"max_position_jump":number(),
            "require_nonzero_velocity_at_interrupt":boolean(),"require_monotonic_velocity_sign":boolean()}),
            &[
                "element_id",
                "channel",
                "max_position_jump",
                "require_nonzero_velocity_at_interrupt",
                "require_monotonic_velocity_sign",
            ],
        ),
        assertion(
            "conflict",
            json!({"element_id":optional(string()),"expect_conflict":boolean()}),
            &["expect_conflict"],
        ),
        assertion(
            "capability_boundary",
            json!({"channel_or_key":string(),"expected_status":string()}),
            &["channel_or_key", "expected_status"],
        ),
        assertion(
            "scroll_physics",
            json!({"scroll_id":string(),"expect_phase":optional(string()),
            "max_overscroll_px":optional(number())}),
            &["scroll_id"],
        ),
        assertion(
            "shared_transition",
            json!({"shared_id":string(),"expected_status":string(),
            "expected_proxy_kind":optional(string())}),
            &["shared_id", "expected_status"],
        ),
        assertion(
            "reduce_motion",
            json!({"max_spatial_duration_ms":number()}),
            &["max_spatial_duration_ms"],
        ),
        assertion(
            "budget",
            json!({"max_active_tracks":uint(),"max_settle_ms":optional(number()),
            "allow_trace_drops":boolean()}),
            &["max_active_tracks", "allow_trace_drops"],
        ),
    ];
    wrapped(
        "spec",
        object(
            json!({
                "spec_id":string(),"assertions":array(json!({"oneOf":variants}))
            }),
            &["spec_id", "assertions"],
        ),
    )
}

fn scenario() -> Value {
    let point = json!({"type":["array","null"],"minItems":2,"maxItems":2,"items":number()});
    let step = object(
        json!({
            "action":string(),"target_id":optional(string()),"point":point,"offset":point,
            "anchor":optional(strings(&["center","top_left","top","top_right","left","right",
                "bottom_left","bottom","bottom_right"])), "route":optional(string()), "value":{}
        }),
        &["action"],
    );
    let check = object(
        json!({"assertion_id":string(),"target_id":optional(string()),
        "kind":string(),"expected":{}}),
        &["assertion_id", "kind", "expected"],
    );
    let definition = object(
        json!({
            "scenario_id":string(),"scenario_version":string(),"description":string(),
            "fixtures":array(json!({"type":"array","minItems":2,"maxItems":2,"prefixItems":[string(),{}]})),
            "overrides":array(json!({})),"steps":array(step),"assertions":array(check),"required_for_pass":boolean(),
            "lifecycle_policy":strings(&["reuse_session","reset_fixture","restart_app","clear_persisted_state"])
        }),
        &[
            "scenario_id",
            "scenario_version",
            "description",
            "steps",
            "assertions",
            "lifecycle_policy",
        ],
    );
    let mut schema = wrapped("scenario", definition);
    schema["properties"]["restartFrom"] = object(
        json!({
            "pid":uint(),"sessionId":string(),"processInstanceId":string(),
            "leaseEpoch":{"type":"integer","minimum":0,
                "description":"Optional previous process lease. Pass the active leaseEpoch at the root of the tool arguments."}
        }),
        &["pid", "sessionId", "processInstanceId"],
    );
    // Discovery adds the current leaseEpoch to every tool's root properties.
    let restart = json!({"required":["lifecycle_policy"],"properties":{"lifecycle_policy":{"const":"restart_app"}}});
    schema["allOf"] = json!([{
        "if":{"anyOf":[{"required":["scenario"],"properties":{"scenario":restart}},
                     {"not":{"required":["scenario"]},"allOf":[restart]}]},
        "then":{"required":["leaseEpoch","restartFrom"]}
    }]);
    schema
}

pub(super) fn dependency() -> Value {
    let fault = object(
        json!({
            "profile_id":string(),"delay_ms":uint(),"remaining_failures":{"type":"integer","minimum":0,"maximum":4294967295_u64},
            "error_code":string(),"error_message":string()
        }),
        &[
            "profile_id",
            "delay_ms",
            "remaining_failures",
            "error_code",
            "error_message",
        ],
    );
    object(
        json!({
            "port_id":string(),"provider_id":string(),"provider_kind":strings(&["real","mock","stub","fake"]),
            "override_id":string(),"spied":boolean(),"scope":string(),"stub_response":{},"fault":optional(fault),
            "call_count":uint(),"handler_js":optional(string()),"fake_state":{},"scripted_responses":array(json!({}))
        }),
        &["port_id", "provider_kind", "override_id"],
    )
}

pub(super) fn inputs(name: &str) -> Option<Value> {
    Some(match name {
        "test_control.fixture.load" => object(
            json!({"fixtureId":string(),"scope":string(),"data":{}}),
            &["fixtureId"],
        ),
        "test_control.override.install" => dependency(),
        "test_control.route.navigate" => object(
            json!({
                "routeId":string(), "mode":strings(&["test_entry","deep_link","user_navigation"])
            }),
            &["routeId"],
        ),
        "test_control.clock.set_mode"
        | "test_control.clock.reset"
        | "test_control.clock.advance"
        | "test_control.clock.step_frame" => clock(name),
        "ui.trajectory" | "motion.replay" => trajectory(),
        "motion.list" | "motion.inspect" | "motion.snapshot" => {
            object(json!({"trackId":string(),"elementId":string()}), &[])
        }
        "motion.trace" => object(
            json!({"limit":{"type":"integer","minimum":0,"default":200}}),
            &[],
        ),
        "motion.watch" => motion_watch(),
        "motion.evaluate" | "motion.report" => motion_spec(),
        "scenario.run" => scenario(),
        _ => return None,
    })
}
