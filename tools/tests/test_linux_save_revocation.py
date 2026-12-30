"""Exercise the revocation evidence checks on synthetic files, without a Host or display."""
from hashlib import sha256
from importlib import import_module
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from xml.etree import ElementTree

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    runner = import_module("run-linux-save-revocation")


class SaveRevocationTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.home = self.root / "apps/foundation"
        self.journal = self.root / "sandboxes/files/business/last-save.json"
        self.journal.parent.mkdir(parents=True)
        self.tasks = self.root / "system/tasks"
        self.tasks.mkdir(parents=True)
        self.library = runner.SaveHistory(self.home)
        item = ElementTree.fromstring("<item><title>First</title><description>One.</description></item>")
        self.first = runner.Article(item, "Documents")
        item.find("title").text = "Second"
        item.find("description").text = "书"
        self.second = runner.Article(item, "Archive")
        self.size = len("Second\n\n书\n".encode())
        self.target = self.save("task-first", self.first, b"First\n\nOne.\n", "Documents")
        self.record("task-waiting", "Accepted", 1)
        # Only the in-memory progress is newer than the durable acceptance.
        self.waiting = dict(id="task-waiting", revision=2, phase="waiting", totalBytes=self.size, preparedBytes=0)
        self.progress = self.library.observe(self.waiting, self.second, "waiting")
        self.finished = dict(self.waiting, revision=5, phase="finished")

    def record(self, key, status, revision, completed=0):
        snapshot = dict(id=key, revision=revision, completed=completed, total=completed or self.size, status=status)
        (self.tasks / (key + ".json")).write_text(json.dumps({
            "caller": {"app": "staging-board"}, "provider": {"app": "file-manager"}, "snapshot": snapshot,
        }))

    def save(self, key, article, content, folder):
        digest = sha256(content).hexdigest()
        name = f"article-{digest[:16]}.txt"
        dest = self.home / folder / name
        dest.parent.mkdir(parents=True)
        dest.write_bytes(content)
        result = dict(status="saved", file=folder + "/" + name, bytes=len(content), sha256=digest)
        self.journal.write_text(json.dumps({"binding": {"task": key}, "result": result}))
        success = dict(name=name, bytes=len(content), sha256=digest)
        self.record(key, {"Succeeded": success}, 5, len(content))
        task = dict(id=key, revision=5, phase="finished", preparedBytes=len(content), totalBytes=len(content))
        self.library.observe(task, article, "saved")
        return dest

    def test_cancellation_keeps_publication_until_new_confirmation(self):
        self.record("task-waiting", "Cancelled", 5)
        cancelled = self.library.observe(self.finished, self.second, "cancelled")
        self.assertNotIn("task-", json.dumps([self.progress, cancelled]))
        self.save("task-retry", self.second, "Second\n\n书\n".encode(), "Archive")
        self.library.unchanged()

    def test_rejects_wrong_or_stale_cancellation(self):
        self.record("task-waiting", "Cancelled", 5)
        for change in ({"id": "task-first"}, {"revision": 2}, {"preparedBytes": 1}):
            with self.subTest(**change), self.assertRaises(AssertionError):
                self.library.observe({**self.finished, **change}, self.second, "cancelled")

    def test_cancellation_must_match_persisted_outcome(self):
        self.record("task-waiting", {"Failed": "UnknownOutcome"}, 5)
        with self.assertRaisesRegex(AssertionError, "outcome"):
            self.library.observe(self.finished, self.second, "cancelled")

    def test_rejects_early_output_while_waiting(self):
        (self.home / "partial").write_bytes(b"pending")
        with self.assertRaisesRegex(AssertionError, "Home changed"):
            self.library.unchanged()

    def test_rejects_same_size_change_to_first_export(self):
        self.target.write_bytes(b"First\n\nTwo.\n")
        with self.assertRaisesRegex(AssertionError, "Home changed"):
            self.library.unchanged()

    def test_rejects_even_byte_identical_journal_replacement(self):
        replacement = self.journal.with_suffix(".tmp")
        replacement.write_bytes(self.journal.read_bytes())
        replacement.replace(self.journal)
        with self.assertRaisesRegex(AssertionError, "receipt changed"):
            self.library.unchanged()

    def test_new_task_without_confirmation_is_a_replay(self):
        self.record("task-waiting", "Cancelled", 5)
        self.library.observe(self.finished, self.second, "cancelled")
        self.record("task-unexpected", "Accepted", 1)
        with self.assertRaisesRegex(AssertionError, "replayed"):
            self.library.unchanged()
