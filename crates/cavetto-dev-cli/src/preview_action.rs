//! Spec: docs/specs/dev-runtime-control-plane.md (CTR-AGENT-OP-0.2).
//! Check a Linux or Web Preview SDK interaction using the selected Runtime's existing RPCs.
//! Reads bracket a single dispatch. They do not lock the launcher or the page.

use super::{resolve_endpoint, rpc_at, send_rpc, watch, Cli};
use cavetto_control::{build_operation_result, RuntimeRequest};
use serde_json::{json, Value};

pub(super) fn input_value(action: &str, raw: &str) -> Value {
    match action {
        "type" | "input" => json!(raw),
        // Preserve a bare digit as a key, including JSON-quoted key names.
        "key_down" => serde_json::from_str::<String>(raw)
            .map(Value::String)
            .unwrap_or_else(|_| json!(raw)),
        _ => serde_json::from_str(raw).unwrap_or_else(|_| json!(raw)),
    }
}

/// Runtime uses request_id as the operation ID. A broken connection can
/// hide a successful write. Keep the lookup key even without a receipt.
pub(super) fn send_input(
    request: reqwest::blocking::RequestBuilder,
    endpoint: &str,
    body: &RuntimeRequest,
) -> Value {
    let message = "Input result unknown. Check trace --op with operationId and inspect application state before replay.";
    match send_rpc(request, endpoint, body) {
        Ok(reply) if reply["ok"].is_boolean() => reply,
        _ => build_operation_result(
            &body.request_id,
            None,
            false,
            "failed",
            message,
            json!({}),
            vec![],
            Some(json!({"code":"ACT_RESULT_UNKNOWN","message":message,"retryable":false})),
        ),
    }
}

fn matches_text(data: &Value, text: &str) -> bool {
    let node = &data["matches"][0];
    data["totalMatches"] == 1 && (node["name"] == text || node["value"] == text)
}

fn observed(query: &Value, status: &Value) -> bool {
    let data = &query["data"];
    query["sessionId"] == status["sessionId"]
        && data["boundsConsistent"] == true
        && data["sceneRevision"] == data["renderedSceneRevision"]
        && data["sceneRevision"] == status["data"]["telemetry"]["project_frame"]["scene_revision"]
}

fn dispatch_matches(rows: &Value, action: &Value, input: &Value, before: &Value) -> bool {
    let receipt = &action["data"]["receipt"];
    let outcome = &action["data"]["outcome"];
    let events = &rows["data"]["events"];
    let event = &events[0]["envelope"];
    let ctx = &event["context"];
    rows["sessionId"] == before["sessionId"]
        && action["sessionId"] == before["sessionId"]
        && receipt["overall_ok"] == true
        && outcome["route"] == "host_input"
        && outcome["eventDispatched"] == true
        && outcome["routedPublicId"] == input["targetId"]
        && events.as_array().is_some_and(|e| e.len() == 1)
        && action["operationId"] == receipt["operation_id"]
        && ctx["operation_id"] == receipt["operation_id"]
        && ctx["session_id"] == before["sessionId"]
        && ctx["generation_id"] == before["data"]["app"]["generation_id"]
        && receipt["trace_id"].is_string()
        && receipt["span_id"].is_string()
        && ctx["trace"]["trace_id"] == receipt["trace_id"]
        && ctx["trace"]["span_id"] == receipt["span_id"]
        && event["payload"]["input_kind"] == input["action"]
        && event["payload"]["target_element_id"] == input["targetId"]
}

fn failure(mut reply: Value, code: &str, message: &str) -> Value {
    reply["ok"] = json!(false);
    reply["status"] = json!("failed");
    reply["summary"] = json!(message);
    reply["error"] = json!({"code":code,"message":message,"retryable":false});
    reply
}

/// # Errors
/// Returns discovery or transport errors before the action. After dispatch,
/// failures preserve any receipt so the caller can reconcile without replay.
pub(super) fn run(
    cli: &Cli,
    input: Value,
    revision: &str,
    id: &str,
    text: &str,
) -> Result<Value, String> {
    let endpoint = resolve_endpoint(cli)?;
    let rpc = |method, params| rpc_at(cli, &endpoint, method, params);
    let query = || rpc("ui.query", json!({"id":id,"detail":"summary"}));
    let before = rpc("app.status", json!({}))?;
    if before["ok"] != true {
        return Ok(before);
    }
    let session = &before["sessionId"];
    let frame = &before["data"]["telemetry"]["project_frame"];
    let preflight = json!({"sessionId":session, "data":{"project_frame":frame}});
    if !session.is_string() || !watch::current_frame(&before, revision) {
        return Ok(failure(
            preflight,
            "ACT_FRAME_MISMATCH",
            "No input sent. Check the active SDK build and current Linux debug or Web Preview frame with app status.",
        ));
    }
    let previous = query()?;
    if previous["ok"] != true {
        return Ok(previous);
    }
    if !observed(&previous, &before) {
        return Ok(failure(
            preflight,
            "ACT_FRAME_MISMATCH",
            "No input sent. Wait for a stable result scene and check app status.",
        ));
    }
    if matches_text(&previous["data"], text) {
        return Ok(failure(
            preflight,
            "ACT_ALREADY_MATCHED",
            "No input sent. Choose a result that changes after the action.",
        ));
    }
    let mut reply = rpc("host.input", input.clone())?;
    if reply["ok"] != true {
        return Ok(reply);
    }
    reply["data"]["verification"] = json!({"before":frame,"result_id":id,"verified":false});
    let op = &reply["data"]["receipt"]["operation_id"];
    if !op.is_string() {
        return Ok(failure(
            reply,
            "ACT_RECEIPT_MISSING",
            "Check app status and trace. Do not replay automatically.",
        ));
    }
    let rows = rpc(
        "trace.query",
        json!({"sessionId":session, "operationId":op,
        "eventName":"host.input.dispatched", "limit":2}),
    );
    if !rows
        .is_ok_and(|rows| rows["ok"] == true && dispatch_matches(&rows, &reply, &input, &before))
    {
        return Ok(failure(reply,"ACT_DISPATCH_UNCONFIRMED",
            "Input returned a receipt. Check trace --op for its target, generation and dispatch count before replay."));
    }
    let waited = rpc(
        "ui.wait",
        json!({"id":id,"text":text,"ready":true,"operationId":op,
        "minSceneRevision":frame["scene_revision"].as_u64().unwrap_or_default().saturating_add(1),
        "afterFrameSeq":frame["frame_seq"],"timeoutMs":8000}),
    );
    if !waited.is_ok_and(|r| r["ok"] == true && r["sessionId"] == *session) {
        return Ok(failure(reply,"ACT_RESULT_UNCONFIRMED",
            "Input dispatched. Check app status and query the result before considering another action."));
    }
    let (Ok(result), Ok(after)) = (query(), rpc("app.status", json!({}))) else {
        return Ok(failure(
            reply,
            "ACT_RESULT_UNKNOWN",
            "Input dispatched. Reconnect and check the result before considering another action.",
        ));
    };
    let next = &after["data"]["telemetry"]["project_frame"];
    reply["data"]["verification"]["after"] = next.clone();
    if after["ok"] != true
        || after["sessionId"] != *session
        || !watch::current_frame(&after, revision)
        || before["data"]["session"]["target_environment_id"]
            != after["data"]["session"]["target_environment_id"]
        || frame["generation"] != next["generation"]
        || frame["frame_seq"].as_u64() >= next["frame_seq"].as_u64()
        || frame["scene_revision"].as_u64() >= next["scene_revision"].as_u64()
        || result["ok"] != true
        || !observed(&result, &after)
        || !matches_text(&result["data"], text)
    {
        return Ok(failure(reply,"ACT_RESULT_MISMATCH",
            "Input dispatched. Check the painted build, generation and exact result with app status and query before replay."));
    }
    reply["data"]["verification"]["verified"] = json!(true);
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn dropped_input_response_keeps_the_operation_for_reconciliation() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::time::Duration;
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", server.local_addr().unwrap());
        let receiving = std::thread::spawn(move || {
            let (mut connection, _) = server.accept().unwrap();
            connection
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut part = [0; 1024];
            while !bytes.ends_with(b"}") && bytes.len() < 8192 {
                let n = connection.read(&mut part).unwrap();
                if n == 0 {
                    break;
                }
                bytes.extend_from_slice(&part[..n]);
            }
            // Drop the socket after receiving the request, before sending any response.
            String::from_utf8(bytes).unwrap()
        });
        let body = RuntimeRequest {
            request_id: "cli-lost-result".into(),
            principal_id: "test".into(),
            lease_epoch: Some(1),
            method: "host.input".into(),
            params: json!({"targetId":"save","action":"click"}),
        };
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let reply = send_input(client.post(&endpoint), &endpoint, &body);
        assert!(receiving.join().unwrap().contains("cli-lost-result"));
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["operationId"], body.request_id);
        assert_eq!(reply["error"]["code"], "ACT_RESULT_UNKNOWN");
        assert_eq!(reply["error"]["retryable"], false);
        assert!(reply["data"]["receipt"].is_null());
    }

    #[test]
    fn editor_input_preserves_text_even_if_it_parses_as_json() {
        for action in ["type", "input"] {
            for raw in ["42", "true", "null", " 100 ", "[1,2]", "中文"] {
                assert_eq!(input_value(action, raw), json!(raw));
            }
        }
        assert_eq!(input_value("scroll", "-195"), json!(-195));
        assert_eq!(input_value("scroll", "[0,42]"), json!([0, 42]));
    }

    #[test]
    fn digit_keys_keep_their_name_in_host_input() {
        for raw in ["0", "1", "9", " ", "Enter", "中"] {
            assert_eq!(input_value("key_down", raw), json!(raw));
        }
        assert_eq!(input_value("key_down", r#""1""#), json!("1"));
    }

    #[test]
    fn partial_expectations_cannot_silently_dispatch() {
        let args = [
            "cavetto-dev",
            "act",
            "submit",
            "--expect-revision",
            "rev-a",
            "--expect-id",
            "notice",
            "--expect-text",
            "Saved",
        ];
        assert!(Cli::try_parse_from(args).is_ok());
        for skip in [2, 3, 5, 7] {
            let mut incomplete = args.to_vec();
            incomplete.drain(skip..if skip == 2 { 3 } else { skip + 2 });
            assert!(Cli::try_parse_from(incomplete).is_err());
        }
    }

    #[test]
    fn exact_result_does_not_accept_partial_or_ambiguous_matches() {
        let mut data = json!({"totalMatches":1,"matches":[{"name":"Not saved","value":"42"}]});
        assert!(matches_text(&data, "42"));
        assert!(matches_text(&data, "Not saved"));
        assert!(!matches_text(&data, "saved"));
        assert!(!matches_text(&data, "2"));
        data["totalMatches"] = json!(2);
        assert!(!matches_text(&data, "42"));
    }
}
