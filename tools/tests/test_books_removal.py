"""Negative controls for the shared Books removal journey."""
from contextlib import contextmanager
import hashlib
import json
import unittest

from tools.e2e.books_removal import exercise_removal, sources


class RemovalTest(unittest.TestCase):
    def setUp(self):
        self.boots = 0
        self.actions = []
        self.snapshots = []
        self.report = {}
        self.originals = sources()
        self.files = dict(self.originals)
        self.visible = set()
        self.bookmark = "Bookmark"
        # Assemble the expected excerpt independently of the runner.
        text = b"Story b\nPassage b\n"
        raw = hashlib.sha256(text).hexdigest()
        context = ["cavetto-book-rendered-v1", raw, "txt", "b.txt", "", [[0, "b.txt"]], ["Story b", "Passage b"]]
        revision = hashlib.sha256(json.dumps(context, separators=(",", ":")).encode()).hexdigest()
        self.quote = f"Passage b\n\n— b.txt · b.txt · passage 2 · SHA-256 {revision}\n".encode()
        digest = hashlib.sha256(self.quote).hexdigest()
        self.export = f"Documents/books/excerpt-{digest[:12]}.md"
        self.receipt = {"status": "saved", "file": self.export, "sha256": digest}
        self.files[self.export] = self.quote

    @contextmanager
    def session(self):
        self.boots += 1
        yield

    def cli(self, command, flag, name):
        self.assertEqual((command, flag), ("query", "--id"))
        return {"matches": [{"id": name}] if name in self.visible else []}

    def click(self, name, *args):
        self.actions.append((self.boots, name))

    def node(self, name, text=""):
        return {"value": json.dumps(self.receipt), "name": self.bookmark}, 1

    def snapshot(self, name):
        self.snapshots.append(name)

    def check_removal(self):
        exercise_removal(self, self.session, self.originals, self.files.__getitem__)

    def test_reopens_and_confirms_once_after_selecting_second_book(self):
        self.check_removal()
        self.assertEqual(self.boots, 2)
        self.assertEqual(self.snapshots, ["pending", "cancelled", "removed", "reopened", "reimported"])
        self.assertEqual([boot for boot, key in self.actions if key == "book-remove-confirm"], [1])
        self.assertEqual([boot for boot, key in self.actions if key == "book-export"], [2])
        self.assertEqual(self.report["receipt"], self.receipt)

    def test_pending_confirmation_must_disappear(self):
        self.visible.add("book-remove-confirm")
        with self.assertRaisesRegex(AssertionError, "book-remove-confirm"):
            self.check_removal()
        self.assertNotIn((1, "book-remove-confirm"), self.actions)

    def test_survivor_must_not_become_the_excerpt_target(self):
        self.visible.add("book-export")
        with self.assertRaisesRegex(AssertionError, "book-export"):
            self.check_removal()

    def test_post_removal_source_change_is_detected_before_restart(self):
        self.files["a.txt"] += b"unexpected"
        with self.assertRaisesRegex(AssertionError, "Modified original"):
            self.check_removal()
        self.assertEqual(self.boots, 1)

    def test_reopening_cannot_export_an_unrelated_excerpt(self):
        self.files[self.export] = b"Passage a"
        with self.assertRaisesRegex(AssertionError, "wrong excerpt"):
            self.check_removal()

    def test_reimported_book_has_no_old_mark(self):
        self.bookmark = "Remove bookmark"
        with self.assertRaisesRegex(AssertionError, "bookmark returned"):
            self.check_removal()
