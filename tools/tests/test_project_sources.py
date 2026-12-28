"""Source and layout evidence checks for the SDK reading preferences guide."""

import importlib
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    sources = importlib.import_module("run-project-sources")


class PreviewOwnershipTest(unittest.TestCase):
    def test_visible_preview_requires_current_mapping_in_both_directions(self):
        node = {"publicId": "preview", "nodeId": 7}
        owner = {"component_name": "Tabs", "source_file": "src/main.tsx", "source_line": 26}
        direct = {"status": "resolved", "activeCodeRevision": "rev-a", "sourcemapRevision": "rev-a",
                  "matches": [dict(node, components=[owner])]}
        reverse = {"status": "resolved", "activeCodeRevision": "rev-a", "line": 26, "sceneNodes": [node]}
        linked = sources.check_pair("preview", 26, "rev-a", direct, reverse, True)
        self.assertEqual(linked["node_id"], 7)
        for forward, back in ((dict(direct, sourcemapRevision="rev-b"), reverse),
                              (direct, dict(reverse, stale=True)),
                              (direct, dict(reverse, sceneNodes=[dict(node, nodeId=8)])),
                              (direct, dict(reverse, sceneNodes=[node, node]))):
            with self.subTest(forward=forward, back=back), self.assertRaises(AssertionError):
                sources.check_pair("preview", 26, "rev-a", forward, back, True)

    def test_same_line_siblings_are_legal_but_cannot_claim_the_preview_node(self):
        preview = {"publicId": "preview", "nodeId": 7}
        owner = {"component_name": "Tabs", "source_file": "src/main.tsx", "source_line": 26}
        direct = {"status": "resolved", "activeCodeRevision": "rev-a", "sourcemapRevision": "rev-a",
                  "matches": [dict(preview, components=[owner])]}
        reverse = {"status": "resolved", "activeCodeRevision": "rev-a", "line": 26}
        for sibling in ({"publicId": "section"}, {"publicId": ""}, {"publicId": None}, {}):
            with self.subTest(sibling=sibling):
                other = dict(sibling, nodeId=8)
                valid = dict(reverse, sceneNodes=[other, preview])
                result = sources.check_pair("preview", 26, "rev-a", direct, valid, True)
                self.assertEqual(result["reverse_ids"], [7])
                conflict = dict(reverse, sceneNodes=[other, preview, dict(sibling, nodeId=7)])
                with self.assertRaises(AssertionError):
                    sources.check_pair("preview", 26, "rev-a", direct, conflict, True)

    def test_hidden_preview_must_disappear_in_both_directions(self):
        direct = {"status": "unavailable", "reason": "NODE_NOT_FOUND", "matches": []}
        reverse = {"status": "resolved", "activeCodeRevision": "rev-a", "line": 26,
                   "sceneNodes": [{"publicId": "section", "nodeId": 2}]}
        sources.check_pair("preview", 26, "rev-a", direct, reverse, False)
        node = {"publicId": "preview", "nodeId": 7}
        for forward, back in ((dict(direct, matches=[node]), reverse),
                              (direct, dict(reverse, sceneNodes=[node])),
                              (dict(direct, reason="STALE_SCENE"), reverse)):
            with self.subTest(forward=forward, back=back), self.assertRaisesRegex(AssertionError, "Detached"):
                sources.check_pair("preview", 26, "rev-a", forward, back, False)

    def test_hidden_node_cannot_remain_linked_under_a_different_name(self):
        direct = {"status": "unavailable", "reason": "NODE_NOT_FOUND", "matches": []}
        sibling = {"publicId": "section", "nodeId": 2}
        reverse = {"status": "resolved", "activeCodeRevision": "rev-a", "line": 26, "sceneNodes": [sibling]}
        sources.check_pair("preview", 26, "rev-a", direct, reverse, False, detached_id=7)
        for name in ("section", "", None):
            leaked = dict(reverse, sceneNodes=[sibling, {"nodeId": 7, "publicId": name}])
            with self.subTest(name=name), self.assertRaisesRegex(AssertionError, "Detached"):
                sources.check_pair("preview", 26, "rev-a", direct, leaked, False, detached_id=7)

    def test_hidden_edits_survive_two_restorations_with_the_same_source(self):
        source = {"node_id": 7, "projectSource": {"path": "src/main.tsx", "line": 26}}
        small = {"source": source, "zoom": 1, "height": 19.5}
        large = {"source": source, "zoom": 1.1, "height": 21.25}
        sources.check_preview_update("zoom-inc", small, 1.1, large)
        sources.check_preview_update("zoom-dec", large, 1, small)
        for bad in (dict(large, source=dict(source, node_id=8)),
                    dict(large, source=dict(source, projectSource={"path": "src/main.tsx", "line": 27})),
                    dict(large, zoom=1), dict(large, height=19.5), dict(large, height=18),
                    dict(large, height=float("inf"))):
            with self.subTest(restored=bad), self.assertRaises(AssertionError):
                sources.check_preview_update("zoom-inc", small, 1.1, bad)
        with self.assertRaises(AssertionError):
            sources.check_preview_update("zoom-inc", small, 1, large)
        with self.assertRaises(AssertionError):
            sources.check_preview_update("zoom-dec", small, 1.1, large)
