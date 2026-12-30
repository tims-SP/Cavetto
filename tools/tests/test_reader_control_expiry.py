import importlib.util
from pathlib import Path
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "e2e/verify-reader-control-expiry.py"
SPEC = importlib.util.spec_from_file_location("reader_control_expiry", SCRIPT)
verify = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(verify)

SOURCE_SHA = "a" * 40
SESSION = "test-session"
GENERATION = "gen-1"
PROCESS = "test-process"
OLD, NEW = "cli-lost", "cli-new"
LINK = {"trace_id": "trace-new", "span_id": "span-new"}


def reply(data):
    return {"ok": True, "sessionId": SESSION, "data": data}


def event(seq, name, operation_id, payload):
    dispatch = name == "host.input.dispatched"
    return {"store_sequence": seq, "envelope": {
        "event_name": name,
        "context": {"session_id": SESSION, "generation_id": GENERATION,
                    "runtime_process_instance_id": PROCESS, "operation_id": operation_id, "trace": LINK},
        "origin": {"actor": "agent", "channel": "cli"},
        "producer": {"kind": "host" if dispatch else "runtime", "producer_id": "runtime.operation"},
        "payload": payload,
    }}


def accepted(seq, op_id):
    return event(seq, "operation.accepted", op_id, {"operation_kind": "host.input"})


def dispatch(seq, op_id, revision, event_id):
    return event(seq, "host.input.dispatched", op_id, {
        "backend": "rune", "input_kind": "click", "target_element_id": "article-next",
        "scene_revision": revision, "host_event_id": str(event_id),
    })


def status(cursor):
    return reply({
        "target": {"engine": "spidermonkey", "execution_mode": "native-window",
                   "framework": "foundation", "backend": "rune"},
        "session": {"session_id": SESSION, "generation_id": GENERATION,
                    "runtime_process_instance_id": PROCESS},
        "storeHealth": {"store_id": "test-store", "dropped_best_effort": 0, "failed_writes": 0,
                        "storage_degraded": False, "last_committed_store_sequence": cursor},
    })


def observe(revision, title):
    frame = f"frame-{revision}"
    return reply({
        "observation": {"generation_id": GENERATION, "code_revision": "reader-revision", "window_id": "reader",
                        "logical_scene_revision": revision, "rendered_scene_revision": revision,
                        "frame_seq": revision, "frame_id": frame, "truncated": False, "bounds_consistent": True},
        "sceneRevision": revision, "logicalSceneRevision": revision, "renderedSceneRevision": revision,
        "frameId": frame, "boundsConsistent": True,
        "gcp": {"root": {"id": "reader", "children": [{"id": "article-title", "name": title}]}},
    })


def synthetic_capture():
    fresh = reply({
        "receipt": {"operation_id": NEW, "overall_ok": True, **LINK},
        "outcome": {"route": "host_input", "routedPublicId": "article-next", "eventDispatched": True,
                    "listenerInvoked": True, "sceneCommitted": True, "sceneRevision": 12, "sequence": 40},
    })
    fresh["operationId"] = NEW
    return {
        "source_sha": SOURCE_SHA, "start": status(100), "end": status(115),
        "before": observe(10, "First article"), "recovered": observe(11, "Second article"),
        "after": observe(12, "First article"),
        "lost": {"ok": False, "operationId": OLD, "data": {},
                 "error": {"code": "ACT_RESULT_UNKNOWN", "retryable": False}},
        "fresh": fresh, "trace_params": {"afterSeq": 100, "limit": 100},
        "trace": reply({"events": [
            accepted(102, OLD),
            event(104, "operation.stage.timed_out", OLD, {
                "stage": "HostDispatchComplete", "reason": "HOST_ACTION_RESULT_UNKNOWN",
            }),
            accepted(106, NEW), dispatch(108, NEW, 12, 40),
        ]}),
    }


class ReaderControlExpiry(unittest.TestCase):
    def setUp(self):
        self.run_data = synthetic_capture()
        self.rows = self.run_data["trace"]["data"]["events"]

    def test_accepts_matching_offline_capture(self):
        verify.check(self.run_data, SOURCE_SHA)
        self.rows[1] = dispatch(104, OLD, 11, 39)
        verify.check(self.run_data, SOURCE_SHA)

    def test_rejects_queue_or_debugger_only(self):
        for name, stage in (("operation.stage.completed", "InputAccepted"),
                            ("debug.pause.expired", "DebuggerPaused")):
            with self.subTest(name=name):
                self.rows[1] = event(104, name, OLD, {"stage": stage})
                with self.assertRaisesRegex(ValueError, "proven window admission"):
                    verify.check(self.run_data, SOURCE_SHA)

    def test_rejects_expiry_before_window_admission(self):
        self.rows[1]["envelope"]["payload"]["reason"] = "HOST_ACTION_EXPIRED"
        with self.assertRaisesRegex(ValueError, "expired without proof"):
            verify.check(self.run_data, SOURCE_SHA)

    def test_rejects_retry_of_lost_request_even_if_it_could_not_dispatch(self):
        self.rows.insert(2, accepted(105, OLD))
        with self.assertRaisesRegex(ValueError, "no automatic replay"):
            verify.check(self.run_data, SOURCE_SHA)

    def test_rejects_duplicate_fresh_dispatch(self):
        self.rows.append(dispatch(109, NEW, 12, 40))
        with self.assertRaisesRegex(ValueError, "one fresh Reader dispatch"):
            verify.check(self.run_data, SOURCE_SHA)

    def test_rejects_evidence_from_other_operation_or_generation(self):
        context = self.rows[1]["envelope"]["context"]
        context["operation_id"] = "another-request"
        with self.assertRaisesRegex(ValueError, "proven window admission"):
            verify.check(self.run_data, SOURCE_SHA)
        context["operation_id"] = OLD
        context["generation_id"] = "gen-2"
        with self.assertRaisesRegex(ValueError, "expired without proof"):
            verify.check(self.run_data, SOURCE_SHA)

    def test_rejects_readback_that_never_advanced_or_never_drew(self):
        recovered = self.run_data["recovered"]["data"]
        recovered["gcp"]["root"]["children"][0]["name"] = "First article"
        with self.assertRaisesRegex(ValueError, "cursor"):
            verify.check(self.run_data, SOURCE_SHA)
        recovered["renderedSceneRevision"] = 10
        with self.assertRaisesRegex(ValueError, "drawn frame"):
            verify.check(self.run_data, SOURCE_SHA)

    def test_rejects_filtered_trace(self):
        self.run_data["trace_params"]["operationId"] = NEW
        with self.assertRaisesRegex(ValueError, "unfiltered"):
            verify.check(self.run_data, SOURCE_SHA)

    def test_rejects_preview_target(self):
        self.run_data["start"]["data"]["target"]["execution_mode"] = "web-wasi-worker"
        with self.assertRaisesRegex(ValueError, "Native Foundation"):
            verify.check(self.run_data, SOURCE_SHA)


if __name__ == "__main__":
    unittest.main()
