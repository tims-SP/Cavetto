#!/usr/bin/env python3
"""Check a saved Reader control-expiry acceptance run without contacting the Host.

Use the same Native development build and private two-article foundation.xml
feed used by the Foundation CLI checks. Start on First article. Only use an
existing isolated control point able to withhold the result after window
admission. Keep the original replies, in this order:

  before: cavetto-dev observe
  start: cavetto-dev status
  lost: cavetto-dev act article-next --action click (keep the JSON on failure)
  recovered: cavetto-dev observe, after the controlled request has settled
  fresh: one new cavetto-dev act article-next --action click
  after: cavetto-dev observe
  end: cavetto-dev status
  trace: cavetto-dev trace --after-seq <start store cursor> --limit 100

Save those raw JSON replies under the corresponding keys in one private JSON
object. Add source_sha and trace_params {"afterSeq": <start cursor>, "limit":
100}, with no trace filters. Pass the independently checked delivery SHA via
--source-sha. Match the Host, CLI, Reader bundle and feed to that delivery at
capture time. Keep the test-point records and build provenance with the run.

This check covers the case where the lost action advanced Reader once. It
checks receipt consistency only. It cannot attest artifact provenance or how
the test point was established. It never runs the product, simulates a
disconnect or retries a request.
"""

import argparse
import json
from pathlib import Path
import re


def require(condition, message):
    if not condition:
        raise ValueError(message)


def observation(reply, session_id, title):
    require(reply["ok"] is True and reply["sessionId"] == session_id,
            "Observation is missing or belongs to another session")
    data = reply["data"]
    meta = data["observation"]
    revision = data["sceneRevision"]
    require(type(revision) is int and revision > 0
            and revision == data["logicalSceneRevision"] == data["renderedSceneRevision"]
            == meta["logical_scene_revision"] == meta["rendered_scene_revision"]
            and data["boundsConsistent"] is True and meta["bounds_consistent"] is True
            and meta["truncated"] is False and meta["frame_id"] and data["frameId"] == meta["frame_id"],
            "Observation lacks a coherent drawn frame")
    pending = [data["gcp"]["root"]]
    readers, titles = 0, []
    while pending:
        node = pending.pop()
        pending.extend(node.get("children", []))
        if node["id"] == "reader":
            readers += 1
        if node["id"] == "article-title":
            titles.append(node["name"])
    require(readers == 1 and titles == [title], "Reader article cursor is missing or did not move once")
    return revision, meta


def check(run, source_sha):
    require(re.fullmatch(r"[0-9a-f]{40}", source_sha) and run["source_sha"] == source_sha,
            "Expected the same delivery commit")
    start, end = run["start"], run["end"]
    session_key = ("session_id", "generation_id", "runtime_process_instance_id")
    session = tuple(start["data"]["session"][key] for key in session_key)
    session_id, generation, _ = session
    statuses = start, end
    require(all(session) and all(
        reply["ok"] is True and reply["sessionId"] == session_id
        and tuple(reply["data"]["session"][key] for key in session_key) == session
        for reply in statuses
    ), "Status did not stay in one Runtime session and generation")
    native_reader = {"engine": "spidermonkey", "execution_mode": "native-window",
                     "framework": "foundation", "backend": "rune"}
    require(all(all(reply["data"]["target"][key] == value for key, value in native_reader.items())
                for reply in statuses), "Need the Native Foundation Reader window")
    start_health, end_health = (reply["data"]["storeHealth"] for reply in statuses)
    require(start_health["store_id"] and start_health["store_id"] == end_health["store_id"]
            and all(health["storage_degraded"] is False and health["failed_writes"] == 0
                    and health["dropped_best_effort"] == 0
                    for health in (start_health, end_health)),
            "Evidence store changed or reported a gap")
    lower, upper = (health["last_committed_store_sequence"] for health in (start_health, end_health))

    lost, fresh = run["lost"], run["fresh"]
    old_id, new_id = lost["operationId"], fresh["operationId"]
    require(isinstance(old_id, str) and isinstance(new_id, str) and old_id and new_id and old_id != new_id,
            "The fresh action needs an independent operation ID")
    require(lost["ok"] is False and lost.get("sessionId") in (None, session_id)
            and lost["error"]["code"] == "ACT_RESULT_UNKNOWN"
            and lost["error"]["retryable"] is False and lost["data"].get("receipt") is None,
            "The original caller must have an unknown outcome and no receipt")
    outcome, receipt = fresh["data"]["outcome"], fresh["data"]["receipt"]
    require(fresh["ok"] is True and fresh["sessionId"] == session_id
            and receipt["operation_id"] == new_id and receipt["overall_ok"] is True
            and outcome["route"] == "host_input" and outcome["routedPublicId"] == "article-next"
            and outcome["eventDispatched"] is True and outcome["listenerInvoked"] is True
            and outcome["sceneCommitted"] is True,
            "The new operation needs a successful Reader click receipt")

    before_rev, before = observation(run["before"], session_id, "First article")
    recovered_rev, recovered = observation(run["recovered"], session_id, "Second article")
    after_rev, after = observation(run["after"], session_id, "First article")
    require(before_rev < recovered_rev < after_rev and recovered_rev < outcome["sceneRevision"] <= after_rev,
            "Reader scene did not advance for both actions")
    require(all(meta["generation_id"] == generation and meta["window_id"]
                and meta["window_id"] == before["window_id"] and meta["code_revision"]
                and meta["code_revision"] == before["code_revision"] for meta in (before, recovered, after))
            and before["frame_seq"] < recovered["frame_seq"] < after["frame_seq"],
            "Observations changed window, generation or code, or reused a frame")

    trace = run["trace"]
    require(trace["ok"] is True and trace["sessionId"] == session_id
            and run["trace_params"] == {"afterSeq": lower, "limit": 100}
            and 0 < len(trace["data"]["events"]) < 100,
            "Need the unfiltered, unsaturated trace from the start cursor")
    rows = trace["data"]["events"]
    seqs = [row["store_sequence"] for row in rows]
    require(lower < seqs[0] <= seqs[-1] <= upper and seqs == sorted(set(seqs)),
            "Trace is outside the closed evidence interval")
    accepted, dispatches, old_admission = [], [], []
    for row in rows:
        event = row["envelope"]
        name, context, payload = event["event_name"], event["context"], event["payload"]
        op_id = context.get("operation_id")
        if name == "operation.accepted" and payload.get("operation_kind") == "host.input":
            require(event["producer"]["producer_id"] == "runtime.operation"
                    and tuple(context.get(key) for key in session_key) == session,
                    "Host request belongs to another Runtime generation")
            accepted.append((op_id, row["store_sequence"]))
        elif name == "host.input.dispatched":
            require(tuple(context.get(key) for key in session_key) == session
                    and event["producer"]["kind"] == "host"
                    and event["origin"] == {"actor": "agent", "channel": "cli"}
                    and payload["backend"] == "rune" and payload["input_kind"] == "click" and payload["target_element_id"] == "article-next",
                    "Unexpected source, target or generation in dispatch evidence")
            dispatches.append((op_id, row["store_sequence"]))
            if op_id == old_id:
                old_admission.append(row["store_sequence"])
            if op_id == new_id:
                require(payload["host_event_id"] == str(outcome["sequence"])
                        and payload["scene_revision"] == outcome["sceneRevision"]
                        and context["trace"] == {"trace_id": receipt["trace_id"], "span_id": receipt["span_id"]},
                        "Fresh dispatch and result receipt disagree")
        elif (name == "operation.stage.timed_out" and op_id == old_id
              and payload.get("stage") == "HostDispatchComplete"):
            require(event["producer"]["producer_id"] == "runtime.operation"
                    and tuple(context.get(key) for key in session_key) == session
                    and payload.get("reason") == "HOST_ACTION_RESULT_UNKNOWN",
                    "Original request expired without proof of window admission")
            old_admission.append(row["store_sequence"])

    require([op_id for op_id, _ in accepted] == [old_id, new_id],
            "Expected one original and one new Host request, with no automatic replay")
    require(len(old_admission) == 1 and accepted[0][1] < old_admission[0] < accepted[1][1],
            "Original request lacks one proven window admission before the fresh request")
    require([op_id for op_id, _ in dispatches] in ([new_id], [old_id, new_id])
            and accepted[1][1] < dispatches[-1][1],
            "Expected exactly one fresh Reader dispatch")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("--source-sha", required=True)
    args = parser.parse_args()
    try:
        check(json.loads(args.evidence.read_bytes()), args.source_sha)
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"FAIL: Reader control-expiry evidence: {error}")
        return 1
    print("PASS: Reader control-expiry receipts satisfy the offline checks")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
