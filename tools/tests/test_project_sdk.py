"""Local source receipts for the SDK host drivers. No installation or running host."""

import importlib
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, call, patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    sdk = importlib.import_module("project_sdk")


class SDKSourceTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.project = SimpleNamespace(source=root / "main.tsx", bundle=root / "app.debug.js")
        self.manifest = root / "app.debug.js.manifest.json"
        self.manifest.write_text(json.dumps({"code_revision": "rev-a"}))
        self.project.source.write_text('function Notes() {\n  return <Button id="save-note" />;\n}\n')
        self.library = dict(source_file="../node_modules/ui/src/main.tsx", source_line=2)
        self.caller = dict(source_file="../src/main.tsx", source_line=2)
        self.owner = dict(path="src/main.tsx", line=2, ownerIndex=1)
        self.node = dict(publicId="save-note", nodeId=7)
        self.match = dict(self.node, projectSource=self.owner, components=[self.library, self.caller])
        self.forward = dict(status="resolved", activeCodeRevision="rev-a", sourcemapRevision="rev-a",
                            matches=[self.match])
        self.reverse = dict(status="resolved", activeCodeRevision="rev-a", sourceQuery="src/main.tsx",
                            line=2, sceneNodes=[self.node])

    def check(self, forward=None, back=None, *, name="save-note", reverse=True, **kwargs):
        self.project.control = Mock(side_effect=[forward or self.forward, back or self.reverse])
        self.project.record = Mock()
        return sdk.NotesProject.check_map(self.project, name, reverse=reverse, **kwargs)

    def test_library_with_same_suffix_and_line_is_not_the_recorded_source(self):
        self.assertEqual(self.check(), "rev-a")
        self.project.record.assert_called_once_with("source", id="save-note", revision="rev-a",
                                                    file="../src/main.tsx", line=2, reverse=True)
        for source in (None, {}, dict(self.owner, path="src/sub/main.tsx"), dict(self.owner, line=2.0),
                       *(dict(self.owner, ownerIndex=i) for i in (True, False, 0, 1.0, "1", -1, 2))):
            with self.subTest(source=source), self.assertRaisesRegex(AssertionError, "owner"):
                self.check(dict(self.forward, matches=[dict(self.match, projectSource=source)]), reverse=False)
            self.project.control.assert_called_once_with("source", "--id", "save-note")
            self.project.record.assert_not_called()

    def test_nearest_project_site_and_the_calling_declaration_can_differ(self):
        for path in ("src/widgets/Button.ts", "../src/child.js", "src/a.jsx", "../src/sub/main.tsx", "src/main.tsx",
                     "src/" + "汉" * 83 + ".ts"):
            child = dict(source_file=path, source_line=12)
            owner = dict(path=path.removeprefix("../"), line=12, ownerIndex=0)
            match = dict(self.match, components=[child, self.caller], projectSource=owner)
            with self.subTest(path=path):
                self.assertEqual(self.check(dict(self.forward, matches=[match])), "rev-a")
                with self.assertRaisesRegex(AssertionError, "owner"):
                    self.check(dict(self.forward, matches=[dict(match, projectSource=self.owner)]))
                with self.assertRaises(AssertionError):
                    self.check(dict(self.forward, matches=[dict(match, components=[child, self.library])]))

    def test_nonproject_sites_never_replace_the_real_caller(self):
        for path in ("../../src/main.tsx", "src/node_modules/ui/src/main.tsx", "src//main.tsx",
                     "src/./a.js", "src/../a.ts", r"src\a.ts", "src/a:b.ts", "src/a\u0085b.js",
                     "src/.tsx", "src/other.md", "src/" + "汉" * 84 + ".ts", None):
            with self.subTest(path=path):
                prior = dict(source_file=path, source_line=2)
                match = dict(self.match, components=[prior, self.caller])
                self.assertEqual(self.check(dict(self.forward, matches=[match])), "rev-a")
                with self.assertRaises(AssertionError):
                    self.check(dict(self.forward, matches=[dict(match, components=[prior])]))

    def test_each_mount_must_match_once_without_excluding_same_line_siblings(self):
        other = dict(self.node, nodeId=9)
        forward = dict(self.forward, matches=[self.match, dict(self.match, nodeId=9)])
        rows = [other, {"nodeId": 11}, {"nodeId": 12, "publicId": "another"}, self.node]
        self.assertEqual(self.check(forward, dict(self.reverse, sceneNodes=rows)), "rev-a")
        for invalid in ([self.node], rows + [other], rows + [dict(other, nodeId=13)],
                        rows + [dict(other, publicId="another")], rows + [dict(other, publicId=None)],
                        rows + [{"nodeId": 9}], rows + [dict(other, publicId="")]):
            with self.subTest(invalid=invalid), self.assertRaises(AssertionError):
                self.check(forward, dict(self.reverse, sceneNodes=invalid))
            self.project.record.assert_not_called()
        for invalid in ([], [self.match, self.match], [dict(self.match, publicId="wrong")],
                        [self.match, dict(self.match, nodeId=9, projectSource=None)]):
            with self.subTest(invalid=invalid), self.assertRaises(AssertionError):
                self.check(dict(self.forward, matches=invalid), reverse=False)

    def test_matching_ids_must_still_be_real_scene_numbers(self):
        for value in (True, -1, 7.0, "7", 2**64):
            with self.subTest(value=value), self.assertRaises(AssertionError):
                self.check(dict(self.forward, matches=[dict(self.match, nodeId=value)]),
                           dict(self.reverse, sceneNodes=[dict(self.node, nodeId=value)]))
        with self.assertRaises(AssertionError):
            self.check(back=dict(self.reverse, sceneNodes=[dict(self.node, nodeId=7.0)]))

    def test_dynamic_declaration_and_hidden_ids_follow_the_current_mount(self):
        declaration = 'id={"title-" + i}'
        self.project.source.write_text('\nconst titles = works.map((x, i) => <label ' + declaration + ' />);\n')
        match = dict(self.match, publicId="title-1")
        forward = dict(self.forward, matches=[match])
        visible = dict(self.node, publicId="title-1")
        options = dict(name="title-1", declaration=declaration, hidden=("title-0",))
        self.assertEqual(self.check(forward, dict(self.reverse, sceneNodes=[visible]), **options), "rev-a")
        self.assertEqual(self.project.control.call_args_list, [
            call("source", "--id", "title-1"), call("source", "--file", "src/main.tsx", "--line", "2")])
        hidden = dict(publicId="title-0", nodeId=5)
        with self.assertRaisesRegex(AssertionError, "hidden"):
            self.check(forward, dict(self.reverse, sceneNodes=[visible, hidden]), **options)

    def test_reload_rechecks_the_manifest_and_caller_even_with_reused_ids(self):
        self.assertEqual(self.check(reverse=False), "rev-a")
        self.project.source.write_text('\n' + self.project.source.read_text())
        self.manifest.write_text(json.dumps({"code_revision": "rev-b"}))
        match = dict(self.match, components=[dict(source_file="src/main.tsx", source_line=3)],
                     projectSource=dict(self.owner, ownerIndex=0, line=3))
        current = dict(self.forward, matches=[match], activeCodeRevision="rev-b", sourcemapRevision="rev-b")
        back = dict(self.reverse, activeCodeRevision="rev-b", line=3)
        self.assertEqual(self.check(current, back), "rev-b")
        self.project.record.assert_called_once_with("source", id="save-note", revision="rev-b",
                                                    file="src/main.tsx", line=3, reverse=True)
        for stale in (self.forward, dict(current, matches=[self.match]), dict(current, stale=True),
                      dict(current, sourcemapRevision="rev-a")):
            with self.subTest(forward=stale), self.assertRaises(AssertionError):
                self.check(stale, back)
        for wrong in (self.reverse, dict(back, stale=True), dict(back, sourceQuery="src/other.tsx"),
                      dict(back, line=2), dict(back, line=3.0)):
            with self.subTest(reverse=wrong), self.assertRaises(AssertionError):
                self.check(current, wrong)
