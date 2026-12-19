"""Regression tests for the generated Cavetto feature map."""
import copy
import json
import re
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import docs_catalog as docs
import feature_map as fm


class TestFeatureMap(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.catalog = json.loads((ROOT / "docs/product/catalog.json").read_text(encoding="utf-8"))
        cls.arch = docs.validate_architecture_policy(ROOT, cls.catalog)
        cls.content = fm.render_feature_map(cls.catalog, ROOT, cls.arch)

    def test_unique_anchors_and_complete_registries(self):
        anchors = re.findall(r'<a id="([^"]+)">', self.content)
        self.assertEqual(len(anchors), len(set(anchors)))
        self.assertEqual({f["id"].lower() for f in self.catalog["features"]},
                         {a for a in anchors if a.startswith("ftr-")})
        self.assertFalse(set(re.findall(r'\]\(#([^)]+)\)', self.content)) - set(anchors))
        for _, _, names in fm.registries(ROOT).values():
            self.assertTrue(all(f"`{name}`" in self.content for name in names))
        self.assertNotIn("cavetto-desktop-host", self.content)

    def test_trace_by_action_issue_path_registry_and_snapshot(self):
        for term, fid in [("视频字幕", "FTR-ECO-002"), ("video-subtitle", "FTR-ECO-002"),
                          ("Issue #58", "FTR-ECO-002"), ("apps/foundation/video.tsx", "FTR-ECO-002"),
                          ("debug.pause", "FTR-IFC-003"), ("TreeView", "FTR-UIK-007"),
                          ("fs/promises", "FTR-FRM-010"), ("PR#167", "FTR-IFC-006"),
                          ("CAVETTO_FEATURE_TREE_PR167.zh-CN.md", "FTR-IFC-006")]:
            with self.subTest(term=term):
                result = docs.query_trace(self.catalog, ROOT, term)
                feature = next(f for f in result["features"] if f["id"] == fid)
                self.assertEqual(feature["map_path"], f"{fm.MAP_PATH}#{fid.lower()}")
        context = docs.query_context(self.catalog, "FTR-ECO-002")
        self.assertIn(58, context["feature"]["navigation"]["issues"])
        self.assertTrue(any("::VideosState::subtitle" in ref for ref in context["code_refs"]))
        self.assertTrue(any("video_state_machine" in test for test in context["tests"]))

    def test_rejects_missing_or_invalid_navigation(self):
        for key, value in [("name", ""), ("issues", [58, 58]), ("targets", {"unknown": "test"}),
                           ("screens", [{"name": "Video", "source": "missing", "actions": {}}])]:
            with self.subTest(key=key):
                catalog = copy.deepcopy(self.catalog)
                nav = next(f for f in catalog["features"] if f["id"] == "FTR-ECO-002")["navigation"]
                nav[key] = value
                with self.assertRaises(ValueError):
                    fm.validate_navigation(catalog, ROOT)

    def test_rejects_stale_action_and_orphan_spec(self):
        catalog = copy.deepcopy(self.catalog)
        nav = next(f for f in catalog["features"] if f["id"] == "FTR-ECO-002")["navigation"]
        nav["screens"][0]["actions"]["no-such-control"] = "旧入口"
        with self.assertRaisesRegex(ValueError, "actions out of sync"):
            fm.validate_navigation(catalog, ROOT)
        with tempfile.TemporaryDirectory() as tmp:
            orphan = Path(tmp) / "docs/product/features/unregistered.md"
            orphan.parent.mkdir(parents=True)
            orphan.write_text("# Orphan", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "orphan product document"):
                fm.validate_navigation({"features": [], "domains": []}, Path(tmp))

    def test_rejects_stale_map(self):
        catalog = copy.deepcopy(self.catalog)
        feature = next(f for f in catalog["features"] if fm.active(f))
        feature["navigation"]["entry"] = "moved to another menu"
        with self.assertRaisesRegex(ValueError, "out of sync"):
            fm.check_feature_map(catalog, ROOT, self.arch)

    def test_reference_indexes_remain_checked(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            index = root / "docs/references/solid/README.md"
            upstream = index.parent / "upstream/original.md"
            upstream.parent.mkdir(parents=True)
            upstream.write_text("[asset](website-only.png)", encoding="utf-8")
            index.write_text("[broken reference](missing.md)", encoding="utf-8")
            files = docs.collect_repo_markdown_files(root)
            self.assertEqual(files, [index])
            with self.assertRaisesRegex(ValueError, "broken link target"):
                docs.check_markdown_links(root, files)
