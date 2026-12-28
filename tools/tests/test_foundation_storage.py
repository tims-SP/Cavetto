"""Exercise the Foundation runner's storage checks without starting a host."""
from importlib import import_module
import json
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

foundation = import_module("tools.e2e.run-foundation-cli")
UNSUPPORTED = "UNSUPPORTED_CAPABILITY"


def rejection(code=UNSUPPORTED, **fields):
    error = {"code": code, "message": "private article " + UNSUPPORTED}
    return CompletedProcess([], 2, json.dumps({"ok": False, "error": error, **fields}), "private stderr")


class StorageRejectionTest(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        args = SimpleNamespace(out=root, cli="test-cli", signed=False, profile="release",
                               android_serial=None, ios_udid=None)
        self.ready = root / "ready.json"
        self.cli = foundation.verify(args, {}, root, driver=lambda cli, **_: cli)
        self.steps = []
        self.files = {"document": b"existing content", "archive": b"original article"}
        self.responses = [rejection() for _ in range(3)]

    def verify(self, *, preview=False, change_after=None):
        def run(command, **options):
            self.assertEqual(command[:3], ["test-cli", "--ready-file", self.ready])
            if command[3:] == ["storage", "sync-status"]:
                self.assertEqual(options["timeout"], 15)
            self.steps.append(tuple(command[3:]))
            if change_after and change_after[0] in command[3:]:
                self.files[change_after[1]] = b"private changed bytes"
            return self.responses.pop(0)

        def read_file(path):
            self.steps.append(path)
            return self.files[path]

        with patch.object(foundation.subprocess, "run", run):
            return foundation.verify_storage_rejections(
                self.cli, read_file, preview=preview, document=("document", b"existing content"),
                archive=("archive", b"original article"),
            )

    def test_marker_is_confined_to_storage_and_carries_no_payload(self):
        error = foundation.control_failure("storage", rejection())
        self.assertEqual(vars(error), {"storage_unsupported": True})
        self.assertEqual(str(error), "cavetto-dev storage failed (exit 2, UNSUPPORTED_CAPABILITY)")
        for command in ("act", "app", "query"):
            self.assertFalse(hasattr(foundation.control_failure(command, rejection()), "storage_unsupported"))

    def test_native_only_checks_sync_and_reads_both_articles(self):
        self.assertEqual(self.verify(), {"sync-status": UNSUPPORTED})
        self.assertEqual(self.steps, [("storage", "sync-status"), "document", "archive"])

    def test_preview_checks_both_scoped_aliases_and_reads_after_each_rejection(self):
        self.assertEqual(self.verify(preview=True), {
            "sync-status": UNSUPPORTED, "retained": UNSUPPORTED, "retained_app_sandbox": UNSUPPORTED,
        })
        self.assertEqual(self.steps, [
            ("storage", "sync-status"), "document", "archive",
            ("storage", "cleanup", "--scope", "retained", "--app", "images"), "document", "archive",
            ("storage", "cleanup", "--scope", "retained_app_sandbox", "--app", "images"), "document", "archive",
        ])

    def test_only_a_runtime_rejection_counts(self):
        for index, result in enumerate((
            CompletedProcess([], 1, "", "private lookup failure"),
            CompletedProcess([], 1, rejection().stdout, ""),
            CompletedProcess([], 2, "private malformed response", ""),
            CompletedProcess([], 2, json.dumps({"error": {"code": UNSUPPORTED}}), ""),
            rejection(ok=True), rejection(ok=0), rejection(httpStatus=403),
            rejection("INVALID_ARGUMENT"), rejection("NOT_UNSUPPORTED_CAPABILITY"),
        )):
            with self.subTest(case=index):
                self.steps.clear()
                self.responses = [result]
                with self.assertRaises(RuntimeError) as raised:
                    self.verify()
                self.assertNotIn("private", str(raised.exception))
                self.assertEqual(self.steps, [("storage", "sync-status")])

    def test_success_and_wrong_alias_failure_stop_the_run(self):
        self.responses[1] = CompletedProcess([], 0, '{"ok":true,"data":"private data"}', "")
        with self.assertRaisesRegex(AssertionError, "retained") as raised:
            self.verify(preview=True)
        self.assertNotIn("private", str(raised.exception))
        self.assertEqual(len(self.responses), 1)
        self.responses = [rejection(), rejection(), rejection("INVALID_ARGUMENT")]
        with self.assertRaisesRegex(RuntimeError, "INVALID_ARGUMENT"):
            self.verify(preview=True)

    def test_article_changes_stop_the_run_at_the_affected_operation(self):
        for index, operation in enumerate(("sync-status", "retained", "retained_app_sandbox")):
            for key in ("document", "archive"):
                with self.subTest(operation=operation, key=key), patch.dict(self.files):
                    self.responses = [rejection() for _ in range(3)]
                    with self.assertRaisesRegex(AssertionError, f"storage {operation}$") as raised:
                        self.verify(preview=True, change_after=(operation, key))
                    self.assertNotIn("private", str(raised.exception))
                    self.assertEqual(len(self.responses), 2 - index)
