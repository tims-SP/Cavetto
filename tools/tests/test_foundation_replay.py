import importlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

replay = importlib.import_module("tools.e2e.run-foundation-replay")


class ReplayGuardTest(unittest.TestCase):
    def setUp(self):
        self.build = {"host": "a" * 64, "shell": "b" * 64, "feed": "c" * 64}
        self.script = {"format": replay.FORMAT, "build": self.build, "steps": [
            {"seq": 1, "target": "collect", "action": "click", "after": {"active": "board"}}]}

    def test_rejects_stale_build_and_feed_before_opening_any_host(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(replay.foundation, "verify") as verify:
            for key in self.build:
                with self.subTest(key=key), self.assertRaisesRegex(ValueError, "digest changed"):
                    replay.run_session(Mock(), Path(tmp), {**self.build, key: "d" * 64}, self.script)
            verify.assert_not_called()

    def test_refuses_missing_steps_gaps_and_unrelated_actions(self):
        replay.validate_script(self.script, self.build)
        original = self.script["steps"][0]
        for steps in ([], [dict(original, seq=2)], [dict(original, action="type")],
                      [dict(original, target="--endpoint")], [original, original]):
            with self.assertRaises(ValueError):
                replay.validate_script(dict(self.script, steps=steps), self.build)

    def test_reader_requires_exact_sequence_before_opening_target(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(replay.foundation, "verify") as verify:
            for targets in (["article-prev", "article-next"], ["collect"], ["article-next"],
                            ["article-next", "article-prev", "collect"]):
                steps = [dict(self.script["steps"][0], seq=i, target=t) for i, t in enumerate(targets, 1)]
                with self.subTest(targets=targets), self.assertRaisesRegex(replay.ReplayError, "exactly next"):
                    replay.run_session(Mock(reader_only=True), Path(tmp), self.build, dict(self.script, steps=steps))
            verify.assert_not_called()

    def test_portable_trace_is_never_an_execution_input(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(replay, "run_session") as run:
            out = Path(tmp)
            path = out / "view.CAVTRACE"
            replay.write_json(path, self.script)
            with self.assertRaisesRegex(replay.ReplayError, "view-only"):
                replay.verify(Mock(out=out, replay=path, reader_only=True))
            run.assert_not_called()
            self.assertFalse((out / "report.json").exists())

    def test_reject_reused_host_or_profile_even_when_checkpoints_match(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(replay, "run_session", return_value=self.script), \
             patch.object(replay, "build_identity", return_value=self.build):
            out = Path(tmp)
            for phase in ("record", "replay"):
                (out / phase).mkdir()
            source = {"session_sha256": "session1", "profile_sha256": "profile1"}
            replay.write_json(out / "record/run.json", source)
            for changed, reason in (("session_sha256", "browser profile"), ("profile_sha256", "Host session")):
                replay.write_json(out / "replay/run.json", {**source, changed: "new"})
                with self.subTest(reason=reason), self.assertRaisesRegex(replay.ReplayError, reason):
                    replay.verify(Mock(out=out, replay=None, reader_only=True, web_bridge=True))
                self.assertFalse((out / "report.json").exists())

    def test_requires_actual_host_input_in_order_and_no_reassigned_targets(self):
        payload = {"action": "click", "route": "host_input", "targetId": "collect",
                   "routed_public_id": "collect", "listener_invoked": True, "value": None}
        event = {"family": "host_input", "expected_scene_rev": 3, "rec_seq": 1, "origin_actor": "agent",
                 "replay_policy": "deterministic", "payload": payload}
        manifest = {"app_id": "foundation", "completeness": "complete", "last_rec_seq": 1, "entry_count": 1}
        outcome = {"sceneRevision": 3, "routedPublicId": "collect"}

        def inspect(entry, rec=manifest):
            return replay.inspect_journal({"recording": rec, "entries": [entry]}, [outcome])

        self.assertEqual(inspect(event), [{"seq": 1, "target": "collect", "action": "click"}])
        for change in ({"family": "test_control"}, {"expected_scene_rev": 2}, {"rec_seq": 2},
                       {"payload": dict(payload, route="framework_invoke")},
                       {"payload": dict(payload, routed_public_id="save-documents")},
                       {"payload": dict(payload, listener_invoked=False)}):
            with self.assertRaisesRegex(ValueError, "step 1"):
                inspect({**event, **change})
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            inspect(event, dict(manifest, completeness="partial"))

    def test_business_divergence_identifies_step_without_disclosing_content(self):
        state = {"active": "files", "receipt": {"status": "saved", "sha256": "private"}}
        replay.compare(8, "save-documents", state, state.copy())
        for actual in ({"active": "files"}, {"active": "files", "receipt": {"status": "conflict"}}):
            with self.assertRaisesRegex(ValueError, r"step 8 \(save-documents\), field receipt$"):
                replay.compare(8, "save-documents", state, actual)

    def test_changed_build_during_replay_cannot_produce_a_success_report(self):
        from types import SimpleNamespace

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            script = root / "input.json"
            replay.write_json(script, self.script)
            args = SimpleNamespace(out=root, replay=script)
            with patch.object(replay, "run_session", return_value=self.script), \
                 patch.object(replay, "build_identity", side_effect=[self.build, dict(self.build, shell="replaced")]):
                with self.assertRaisesRegex(replay.ReplayError, "digest changed"):
                    replay.verify(args)
            self.assertFalse((root / "report.json").exists())

    def test_diagnostic_does_not_print_unrecognized_fields_from_the_recording(self):
        with self.assertRaisesRegex(replay.ReplayError, r"field unexpected$"):
            replay.compare(0, "boot", {"private key": "private content"}, {})
