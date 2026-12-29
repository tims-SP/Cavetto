import importlib
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


E2E = Path(__file__).resolve().parents[1] / "e2e"
with patch.object(sys, "path", [str(E2E), *sys.path]):
    references = importlib.import_module("run-linux-board-references")


class BoardReferenceIndexTest(unittest.TestCase):
    A = "a" * 64
    B = "b" * 64

    def test_checks_each_stage_in_legacy_and_v2(self):
        for stage, expected in (("original", [self.A]), ("pair", [self.B, self.A]),
                                ("removed", [self.A]), ("restart", [self.A])):
            document = {"version": 2, "entries": [
                {"kind": "article", "id": digest} for digest in expected
            ]}
            for index in (expected, document):
                with self.subTest(stage=stage, index=index):
                    self.assertEqual(references.read_reference_ids(
                        json.dumps(index).encode(), expected, stage
                    ), expected)

    def test_rejects_wrong_shape_identity_order_and_private_fields(self):
        a = {"kind": "article", "id": self.A}
        b = {"kind": "article", "id": self.B}
        document = {"version": 2, "entries": [b, a]}
        invalid = {
            "legacy reversed": [self.A, self.B],
            "legacy duplicate": [self.B, self.B],
            "legacy prefix": [self.B, self.A[:16]],
            "null": None,
            "missing version": {"entries": [b, a]},
            "future version": {**document, "version": 3},
            "wrong version type": {**document, "version": 2.0},
            "non-list entries": {**document, "entries": {"article": b}},
            "private top-level field": {**document, "notes": []},
            "private article field": {**document, "entries": [{**b, "note": "private"}, a]},
            "missing entry field": {**document, "entries": [{"id": self.B}, a]},
            "wrong kind": {**document, "entries": [{**b, "kind": "excerpt"}, a]},
            "extra excerpt": {**document, "entries": [b, a, {
                "kind": "excerpt", "id": self.B, "snapshot": {
                    "title": "Book", "chapter": "Chapter", "passage": 1,
                    "revision": self.A, "text": "Excerpt",
                },
            }]},
            "duplicate article": {**document, "entries": [b, b]},
            "wrong digest": {**document, "entries": [b, {**a, "id": "c" * 64}]},
            "v2 reversed": {**document, "entries": [a, b]},
        }
        for case, index in invalid.items():
            with self.subTest(case=case), self.assertRaisesRegex(AssertionError, "pair: unexpected"):
                references.read_reference_ids(json.dumps(index).encode(), [self.B, self.A], "pair")

    def test_rejects_duplicate_json_keys_and_invalid_json(self):
        duplicate = ('{"version":2,"entries":[{"kind":"excerpt","kind":"article","id":"'
                     + self.A + '"}]}').encode()
        with self.assertRaisesRegex(AssertionError, "original: duplicate Board index field"):
            references.read_reference_ids(duplicate, [self.A], "original")
        with self.assertRaises(json.JSONDecodeError):
            references.read_reference_ids(b'{"version":2,"entries":', [self.A], "original")
