"""Cross-check the expected Books export source against the shared fixture."""
import json
from pathlib import Path
import unittest

from tools.e2e.book_fixture import plain_text_revision


class RenderedContext(unittest.TestCase):
    def test_exact_parsed_context(self):
        path = Path(__file__).resolve().parents[2] / "tests/fixtures/book-context.json"
        fixture = json.loads(path.read_text(encoding="utf-8"))
        source = fixture["source"].encode()
        revision = plain_text_revision(fixture["name"], source)
        self.assertEqual(revision, fixture["expectedContext"])
        self.assertNotEqual(revision, fixture["expectedRawRevision"])
        self.assertNotEqual(revision, plain_text_revision("different.txt", source))

    def test_no_inference_for_other_reading_modes(self):
        for name, source in [("x.md", b"title"), ("y.txt", b""), ("z.txt", b"x" * 321)]:
            with self.subTest(name=name), self.assertRaises(ValueError):
                plain_text_revision(name, source)
