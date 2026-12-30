//! Verify that the real CLI preserves attempt identifiers and RPC receipts.
use http_body_util::{BodyExt, Full};
use hyper::{body::{Bytes, Incoming}, server::conn::http1, service::service_fn, Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use std::{convert::Infallible, path::Path, process::Command, time::Duration};
use tokio::{net::TcpListener, time::timeout};

async fn call(
    listener: &TcpListener,
    home: &Path,
    args: &[&str],
    method: &str,
    params: Value,
    response: Value,
) -> Value {
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let mut command = Command::new(env!("CARGO_BIN_EXE_cavetto-dev"));
    command
        .env_clear()
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_STATE_HOME", home)
        .current_dir(home)
        .args(["--endpoint", &endpoint, "--token", "fixture-token", "--lease-epoch", "9", "test"])
        .args(args);
    let child = tokio::task::spawn_blocking(move || command.output().unwrap());
    let expected_response = response.clone();
    timeout(Duration::from_secs(20), async {
        let (io, _) = listener.accept().await.unwrap();
        http1::Builder::new().keep_alive(false).serve_connection(
            TokioIo::new(io),
            service_fn(|request: Request<Incoming>| {
                let params = params.clone();
                let response = response.clone();
                async move {
                    assert_eq!(request.method(), "POST");
                    assert_eq!(request.uri().path(), "/runtime/v1/rpc");
                    let body = request.into_body().collect().await.unwrap().to_bytes();
                    let body: Value = serde_json::from_slice(&body).unwrap();
                    assert_eq!(body["method"], method);
                    assert_eq!(body["lease_epoch"], 9);
                    assert_eq!(body["params"], params);
                    Ok::<_, Infallible>(Response::new(Full::new(Bytes::from(response.to_string()))))
                }
            }),
        ).await.unwrap();
    }).await.unwrap();
    let output = child.await.unwrap();
    let code = if expected_response["ok"] == true { 0 } else { 2 };
    assert_eq!(output.status.code(), Some(code), "{}", String::from_utf8_lossy(&output.stderr));
    let receipt: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt, expected_response);
    receipt
}

#[tokio::test]
async fn cli_finish_forwards_the_selected_attempt_and_leaves_omission_to_the_runtime() {
    let home = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let attempt = call(
        &listener, home.path(), &["attempt", "run"], "test.attempt",
        json!({ "runId": "run" }),
        json!({ "ok": true, "data": { "attempt": { "attempt_id": "current", "attempt_index": 2 } } }),
    ).await;
    let current = attempt["data"]["attempt"]["attempt_id"].as_str().unwrap();

    for (args, params, reason) in [
        (&["finish", "run", "old", "--status", "failed"][..],
         json!({ "runId": "run", "attemptId": "old", "passed": false }), "TEST_ATTEMPT_MISMATCH"),
        (&["finish", "run"][..],
         json!({ "runId": "run", "passed": true }), "TEST_ATTEMPT_REQUIRED"),
    ] {
        call(
            &listener, home.path(), args, "test.finish", params,
            json!({ "ok": false, "error": { "code": "TEST_RUN_ERROR", "message": reason, "retryable": false } }),
        ).await;
    }
    call(
        &listener, home.path(), &["finish", "run", current], "test.finish",
        json!({ "runId": "run", "attemptId": "current", "passed": true }),
        json!({ "ok": true, "data": { "run": { "status": "passed", "active_attempt_id": "current" } } }),
    ).await;
}

#[tokio::test]
async fn cli_abort_forwards_the_selected_attempt() {
    let home = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    call(
        &listener, home.path(), &["abort", "run", "old"], "test.abort",
        json!({ "runId": "run", "attemptId": "old" }),
        json!({ "ok": false, "error": { "code": "TEST_RUN_ERROR", "message": "TEST_ATTEMPT_MISMATCH", "retryable": false } }),
    ).await;
    call(
        &listener, home.path(), &["abort", "run", "current"], "test.abort",
        json!({ "runId": "run", "attemptId": "current" }),
        json!({ "ok": true, "data": { "run": { "status": "aborted", "active_attempt_id": "current" } } }),
    ).await;
}
