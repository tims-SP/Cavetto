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
                  "matches": [dict(node, components=[owner],
                                   projectSource={"ownerIndex": 0, "path": "src/main.tsx", "line": 26})]}
        reverse = {"status": "resolved", "activeCodeRevision": "rev-a", "line": 26, "sceneNodes": [node]}
        linked = sources.check_pair("preview", 26, "rev-a", direct, reverse, True)
        self.assertEqual(linked["node_id"], 7)
        for forward, back in ((dict(direct, sourcemapRevision="rev-b"), reverse),
                              (direct, dict(reverse, stale=True)),
                              (direct, dict(reverse, sceneNodes=[dict(node, nodeId=8)])),
                              (direct, dict(reverse, sceneNodes=[node, node]))):
            with self.subTest(forward=forward, back=back), self.assertRaises(AssertionError):
                sources.check_pair("preview", 26, "rev-a", forward, back, True)

    def test_project_owner_must_select_the_guide_not_a_same_line_framework_site(self):
        node = {"publicId": "picker-option-page", "nodeId": 7}
        framework = {"component_name": "Button", "source_file": "../node_modules/ui/src/main.tsx",
                     "source_line": 21, "parent_instance_id": 2}
        guide = {"component_name": "Select", "source_file": "../src/main.tsx", "source_line": 21,
                 "instance_id": 2}
        owner = {"path": "src/main.tsx", "line": 21, "ownerIndex": 1}
        reverse = {"status": "resolved", "activeCodeRevision": "rev-a", "line": 21, "sceneNodes": [node]}

        def observe(source, caller=guide):
            direct = {"status": "resolved", "activeCodeRevision": "rev-a", "sourcemapRevision": "rev-a",
                      "matches": [dict(node, components=[framework, caller], projectSource=source)]}
            return sources.check_pair(node["publicId"], 21, "rev-a", direct, reverse, True)

        for bad in (-1, False, True, 0, 1.0, "1", 2, None):
            with self.subTest(index=bad), self.assertRaisesRegex(AssertionError, "owner"):
                observe(dict(owner, ownerIndex=bad))
        for bad in (None, {}, dict(owner, path="src/other.tsx"), dict(owner, line=21.0), dict(owner, line=22)):
            with self.subTest(source=bad), self.assertRaisesRegex(AssertionError, "owner"):
                observe(bad)
        for bad in (dict(guide, source_file="../../src/main.tsx"), dict(guide, source_file="src/other.tsx"),
                    dict(guide, source_line=20), dict(guide, source_line=21.0)):
            with self.subTest(caller=bad), self.assertRaisesRegex(AssertionError, "owner"):
                observe(owner, bad)
        self.assertEqual(observe(owner)["projectSource"], owner)

    def test_nested_guide_components_use_the_nearest_owner(self):
        target = {"publicId": "preview", "nodeId": 7}
        owner = {"component_name": "Tabs", "source_file": "src/main.tsx", "source_line": 26}
        chain = [dict(owner, parent_instance_id=8), dict(owner, instance_id=8)]
        source = {"ownerIndex": 0, "path": "src/main.tsx", "line": 26}
        direct = {"status": "resolved", "activeCodeRevision": "rev-a", "sourcemapRevision": "rev-a",
                  "matches": [dict(target, components=chain, projectSource=source)]}
        reverse = {"status": "resolved", "activeCodeRevision": "rev-a", "line": 26, "sceneNodes": [target]}
        sources.check_pair("preview", 26, "rev-a", direct, reverse, True)
        source["ownerIndex"] = 1
        with self.assertRaisesRegex(AssertionError, "owner"):
            sources.check_pair("preview", 26, "rev-a", direct, reverse, True)

    def test_guide_cannot_skip_a_nearer_project_file_with_a_different_name(self):
        node = {"publicId": "preview", "nodeId": 7}
        chain = [dict(component_name="Title", source_file="src/widgets/Button.ts", source_line=4,
                      parent_instance_id="parent"),
                 dict(component_name="Tabs", instance_id="parent", source_file="../src/main.tsx", source_line=26)]
        source = dict(ownerIndex=1, path="src/main.tsx", line=26)
        direct = dict(status="resolved", activeCodeRevision="rev-a", sourcemapRevision="rev-a",
                      matches=[dict(node, components=chain, projectSource=source)])
        reverse = dict(status="resolved", activeCodeRevision="rev-a", line=26, sceneNodes=[node])
        with self.assertRaisesRegex(AssertionError, "owner"):
            sources.check_pair("preview", 26, "rev-a", direct, reverse, True)

    def test_same_line_siblings_are_legal_but_cannot_claim_the_preview_node(self):
        preview = {"publicId": "preview", "nodeId": 7}
        owner = {"component_name": "Tabs", "source_file": "src/main.tsx", "source_line": 26}
        direct = {"status": "resolved", "activeCodeRevision": "rev-a", "sourcemapRevision": "rev-a",
                  "matches": [dict(preview, components=[owner],
                                   projectSource={"ownerIndex": 0, "path": "src/main.tsx", "line": 26})]}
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

    def test_hidden_lookup_rejects_invalid_or_duplicate_siblings(self):
        direct = {"status": "unavailable", "reason": "NODE_NOT_FOUND", "matches": []}
        reverse = {"status": "resolved", "activeCodeRevision": "rev-a", "line": 26}
        for invalid in (2, None, False, 3.0, -1, 2**64):
            rows = [{"publicId": "section", "nodeId": 2}, {"nodeId": invalid}]
            with self.subTest(invalid=invalid), self.assertRaises(AssertionError):
                sources.check_pair("preview", 26, "rev-a", direct, dict(reverse, sceneNodes=rows),
                                   False, detached_id=7)

    def test_preview_siblings_are_stable_within_each_visibility_state(self):
        section = {"nodeId": 2, "publicId": "section", "tag": "column"}
        preview = {"nodeId": 7, "publicId": "preview", "tag": "label"}
        text = {"nodeId": 8, "tag": ""}
        states = {}
        visible = [section, preview, text]
        hidden = [section, dict(text, nodeId=9)]
        for cycle in range(2):
            sources.section_members(states, True, visible)
            sources.section_members(states, False, hidden)
            sources.section_members(states, False, [dict(text, nodeId=10), section])
            sources.section_members(states, True, list(reversed(visible)))
        for showing, rows in ((True, visible), (False, hidden)):
            for bad in (rows + [dict(text, nodeId=11)], rows[:-1], [*rows[:-1], dict(text, tag="row")],
                        [dict(section, publicId="other"), *rows[1:]]):
                with self.subTest(showing=showing, rows=bad), self.assertRaises(AssertionError):
                    sources.section_members(states, showing, bad)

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
