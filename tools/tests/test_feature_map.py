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

    def test_each_current_feature_appears_once_in_tree(self):
        tree = self.content.split('id="tree"', 1)[1].split('id="tasks"', 1)[0]
        self.assertCountEqual(re.findall(r'\]\(#(ftr-[a-z0-9-]+)\)', tree),
                              [f["id"].lower() for f in self.catalog["features"] if fm.active(f)])

    def test_dynamic_shell_controls_and_missing_navigation(self):
        expected = {"nav-" + name for name in ("reader", "board", "files", "home", "images", "books", "video")}
        for name in ("shell", "shell-deck"):
            code = (ROOT / f"apps/foundation/{name}.tsx").read_text(encoding="utf-8")
            self.assertEqual({k for k in fm.foundation_actions(code) if k.startswith("nav-")}, expected)
            with self.assertRaisesRegex(ValueError, "unresolved Shell destination"):
                fm.foundation_actions(code.replace('name="video"', 'name={route}'))
        with self.assertRaisesRegex(ValueError, "unresolved Foundation Action"):
            fm.foundation_actions("<Action id={makeId()} />")
        catalog = copy.deepcopy(self.catalog)
        screens = next(f for f in catalog["features"] if f["id"] == "FTR-ECO-002")["navigation"]["screens"]
        del screens[0]["actions"]["nav-reader"]
        with self.assertRaisesRegex(ValueError, "actions out of sync"):
            fm.validate_navigation(catalog, ROOT)

    def test_provider_only_requests_and_release_roles(self):
        host = fm.registries(ROOT)["FTR-ECO-002"][2]
        self.assertEqual(fm.host_only(ROOT, host), [])
        self.assertEqual(fm.host_only(ROOT, {**host, "future_action": "请求"}), ["future_action"])
        roles = fm.install_contracts(ROOT)
        self.assertEqual(roles["video"], "video.playback@1")
        self.assertIn("images", roles)
        self.assertNotIn("shell-deck", roles)
        for role, contract in roles.items():
            self.assertIn(f"`{role}` → `{contract}`", self.content)

    def test_prototype_links_and_inspection_methods(self):
        folder = ROOT / "docs/design-system/prototypes"
        html = (folder / "cavetto-core-gui.html").read_text(encoding="utf-8")
        guide = (folder / "README.md").read_text(encoding="utf-8")
        self.assertIn("design-system/prototypes/README.md", self.content)
        for action in ("brightness_up", "brightness_down", "hidden", "video_previous", "video_next",
                       "opml-apply", "opml-export", "dav-copy", "dav-move", "dav-preview", "cast", "subtitle"):
            self.assertIn(f"'{action}'", html)
        methods = fm.registries(ROOT)["FTR-IFC-001"][2]
        for name in ("platform.environment", "platform.providers", "platform.permission.sync",
                     "debug.status", "debug.scopes", "debug.variables", "render.stats",
                     "render.set_blur_override", "bench.run_matched"):
            self.assertIn(name, methods)
            self.assertIn(f"'{name}'", html)
            self.assertIn(f"`{name}`", guide)

    def test_mcp_tool_catalog_tracks_rust_and_preserves_surrounding_html(self):
        fm.sync_prototype_manifest(ROOT, write=False)
        tools = fm.mcp_manifest(ROOT)
        self.assertEqual({name for name, _, _ in tools}, set(fm.registries(ROOT)["FTR-IFC-003"][2]))
        restricted = {name for name, _, gate in tools if gate}
        self.assertIn("app.reload", restricted)
        self.assertIn("golden.update", restricted)
        self.assertIn("session.lease.acquire", restricted)
        self.assertNotIn("session.status", restricted)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for relative in [fm.PROTOTYPE, fm.MCP, fm.RPC]:
                (root / relative).parent.mkdir(parents=True)
                (root / relative).write_bytes((ROOT / relative).read_bytes())
            file = root / fm.PROTOTYPE
            original = file.read_text(encoding="utf-8")
            file.write_text(original.replace('"app.reload", "', '"app.reload", "stale ', 1), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "stale tool catalog"):
                fm.sync_prototype_manifest(root, write=False)
            fm.sync_prototype_manifest(root, write=True)
            self.assertEqual(file.read_text(encoding="utf-8"), original)
            (root / fm.RPC).write_text("", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "cannot read minimum_role"):
                fm.mcp_manifest(root)

    def test_player_owns_subtitle_selection(self):
        folder = ROOT / "docs/design-system/prototypes"
        html = (folder / "cavetto-core-gui.html").read_text(encoding="utf-8")
        self.assertEqual(html.count('data-tool="choose-subtitle" aria-expanded="false"'), 1)
        sources = html.split("function toggleSubtitlePicker()", 1)[1].split("function player()", 1)[0]
        for entry in ("picker('subtitle',", "row('subtitle:'"):
            self.assertEqual(html.count(entry), 1)
            self.assertIn(entry, sources)
        files = html.split("function files()", 1)[1].split("const videos=", 1)[0]
        remote = html.split("case 'remote':", 1)[1].split("case 'scan':", 1)[0]
        for section in (files, remote):
            self.assertNotIn("subtitle", section.lower())
        self.assertIn("design-system/prototypes/README.md#single-action", self.content)

    def test_registry_layers_and_examples_are_distinct(self):
        registry = fm.registries(ROOT)
        rpc = registry["FTR-IFC-001"][2]
        mcp = registry["FTR-IFC-003"][2]
        self.assertIn("debug.pause", rpc.keys() & mcp.keys())
        self.assertIn("platform.permission.sync", rpc.keys() - mcp.keys())
        self.assertIn("render blur-algorithm", registry["FTR-IFC-002"][2])
        self.assertIn("render blur", registry["FTR-IFC-002"][2])
        self.assertIn("CavettoTestClient::call", registry["FTR-IFC-004"][2])
        self.assertIn("CavettoTestSdkClient.call", registry["FTR-IFC-004"][2])
        self.assertIn("media.camera", registry["FTR-CAP-005"][2])
        demos = fm.demo_controls(ROOT)
        self.assertIn("trigger-race-btn", demos["settings-redux"])
        self.assertIn("showcase-close-toast-btn", demos["uikit-showcase"])
        self.assertIn("probe-camera-btn", demos["settings-solid"])
        self.assertIn("__cavettoDrive.reorder", demos["solid"])
        for ids in demos.values():
            for control in ids:
                self.assertIn(f"`{control}`", self.content)

    def test_coverage_of_specs_proposals_and_module_readmes(self):
        for directory in ("specs", "rfcs", "ui-kit", "design-system", "product/features", "product/domains"):
            for path in (ROOT / "docs" / directory).glob("*.md"):
                self.assertIn(f"{directory}/{path.name})", self.content)
        for unit in self.arch["units"]:
            path = unit["dir"] + "/README.md"
            if (ROOT / path).is_file():
                self.assertIn(f"../{path})", self.content)

    def test_trace_by_action_issue_path_registry_and_snapshot(self):
        for term, fid in [("视频字幕", "FTR-ECO-002"), ("video-subtitle", "FTR-ECO-002"),
                          ("nav-video", "FTR-ECO-002"), ("brightness_down", "FTR-ECO-002"),
                          ("cavetto-dev release stage", "FTR-ECO-004"), ("debug.scopes", "FTR-IFC-001"),
                          ("cavetto-dev clock step-frame", "FTR-IFC-002"), ("video.playback@1", "FTR-ECO-004"),
                          ("trigger-race-btn", "FTR-DEV-008"), ("motionGraph", "FTR-IFC-004"),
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
            upstream.write_text("# Upstream", encoding="utf-8")
            index.write_text("[broken reference](missing.md)", encoding="utf-8")
            files = docs.collect_repo_markdown_files(root)
            self.assertCountEqual(files, [index, upstream])
            with self.assertRaisesRegex(ValueError, "broken link target"):
                docs.check_markdown_links(root, files)
