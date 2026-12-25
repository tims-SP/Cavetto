"""Check negative paths of the signed test itself, without exercising a user's display."""

import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from tools.e2e import foundation_access as access
from tools.e2e.foundation_task import snapshot_conflict, verify_restarted_task


class FoundationConsentTest(unittest.TestCase):
    def test_rpc_must_be_refused_for_missing_physical_input(self):
        cli = Mock(side_effect=RuntimeError("act failed (exit 2, HOST_ACTION_FAILED)"))
        labels = {
            "shell-status": "Use the visible control in the desktop window to confirm this action.",
            "provider-collect-status": "Not allowed",
            "provider-save-status": "Not allowed",
        }

        def node(name):
            return {"name": labels.get(name)}

        self.assertEqual(access.refuse_remote_allow(cli, node, lambda _: None), "HOST_ACTION_FAILED")
        cli.assert_called_once_with("act", "provider-collect-allow", "--action", "click")
        with self.assertRaises(AssertionError):
            access.refuse_remote_allow(cli, node, lambda _: {"id": "provider-collect-confirm"})
        labels["provider-save-status"] = "Allowed"
        with self.assertRaises(AssertionError):
            access.refuse_remote_allow(cli, node, lambda _: None)
        with self.assertRaisesRegex(RuntimeError, "connection"):
            access.refuse_remote_allow(Mock(side_effect=RuntimeError("connection failed")), node, lambda _: None)
        with self.assertRaisesRegex(AssertionError, "privileged"):
            access.refuse_remote_allow(Mock(return_value={}), node, lambda _: None)

    @patch.object(access.sys, "platform", "linux")
    @patch.object(access.subprocess, "run")
    def test_never_targets_an_unowned_or_ambiguous_window(self, run):
        args = SimpleNamespace(xvfb=False, width=880, height=680)
        process = Mock(pid=42)
        process.poll.return_value = None
        with self.assertRaisesRegex(RuntimeError, "Xvfb"):
            access.grant_in_window({}, process, args, None, None, None)
        run.assert_not_called()
        args.xvfb = True
        with self.assertRaisesRegex(RuntimeError, "Xvfb"):
            access.grant_in_window({}, process, args, None, None, None)
        run.assert_not_called()
        run.return_value = subprocess.CompletedProcess([], 0, "7\n8\n")
        with self.assertRaisesRegex(AssertionError, "client"):
            access.grant_in_window({"DISPLAY": ":12"}, process, args, None, None, None)
        self.assertEqual(run.call_count, 1)
        self.assertEqual(run.call_args.args[0], ["xdotool", "search", "--onlyvisible", "--pid", "42"])

    @patch.object(access.sys, "platform", "linux")
    @patch.object(access.subprocess, "run")
    def test_stale_or_clipped_geometry_cannot_prove_a_press(self, run):
        run.return_value = subprocess.CompletedProcess([], 0, "7\n")
        args = SimpleNamespace(xvfb=True, width=880, height=680)
        process = Mock(pid=42)
        process.poll.return_value = None
        box = {"x": 60, "y": 300, "width": 50, "height": 50,
               "scaleFactor": 2, "coordinateSpace": "window-logical"}
        cli = Mock(return_value={"matches": [{"bounds": box}], "boundsConsistent": True,
                                 "sceneRevision": 7})

        def once(check):
            result = check()
            if not result:
                raise TimeoutError("No new geometry")
            return result

        with self.assertRaises(AssertionError):
            access.grant_in_window({"DISPLAY": ":12"}, process, args, cli, None, once)
        self.assertEqual(run.call_count, 1, "Clipped geometry should never generate input")
        box["y"] = 50
        with self.assertRaisesRegex(TimeoutError, "geometry"):
            access.grant_in_window({"DISPLAY": ":12"}, process, args, cli, None, once)
        self.assertEqual(run.call_count, 3, "A stale revision must never be retried with another click")
        self.assertEqual(run.call_args.args[0],
                         ["xdotool", "mousemove", "--window", "7", "170", "150", "click", "1"])


class RestartPublicationTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.proof = Path(temp.name) / "last-save.json"
        self.journal = Path(temp.name) / "task.json"
        self.conflict = {"status": "conflict", "file": "Documents/article.txt"}
        self.proof.write_text(json.dumps({"result": self.conflict}))
        accepted = b'{"snapshot":{"id":"task-1234","revision":1,"status":"Accepted"}}'
        self.interruption = ("task-1234", self.journal, accepted, self.proof, b'{"result":{"status":"saved"}}')
        self.snapshot = {"id": "task-1234", "revision": 2, "status": {"Failed": "UnknownOutcome"}}
        self.journal.write_text(json.dumps({"snapshot": self.snapshot}))

    def test_restart_preserves_the_later_conflict_byte_for_byte(self):
        before = snapshot_conflict(self.interruption, self.conflict)
        result = verify_restarted_task(self.interruption, before)
        self.assertTrue(result["publication_unchanged"])
        self.assertEqual(result["outcome"], "unknown")
        self.proof.write_bytes(before + b" ")
        with self.assertRaisesRegex(AssertionError, "publication changed"):
            verify_restarted_task(self.interruption, before)
        self.proof.unlink()
        with self.assertRaises(FileNotFoundError):
            verify_restarted_task(self.interruption, before)

    def test_snapshot_must_match_the_observed_conflict(self):
        with self.assertRaises(AssertionError):
            snapshot_conflict(self.interruption, dict(self.conflict, file="another.txt"))
        self.proof.write_bytes(self.interruption[-1])
        with self.assertRaises(AssertionError):
            snapshot_conflict(self.interruption, {"status": "saved"})

    def test_preserved_publication_does_not_prove_task_recovery(self):
        before = snapshot_conflict(self.interruption, self.conflict)
        for field, value in (("id", "other"), ("status", "Accepted"), ("revision", 1)):
            with self.subTest(field=field):
                snapshot = {**self.snapshot, field: value}
                self.journal.write_text(json.dumps({"snapshot": snapshot}))
                with self.assertRaises(AssertionError):
                    verify_restarted_task(self.interruption, before)
