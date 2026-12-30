"""Offline checks for the Notes map reload driver. No hosts, builds or credentials."""

from importlib import import_module
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, call, patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    maps = import_module("run-project-maps")


class ActiveMapTests(unittest.TestCase):
    def setUp(self):
        self.a = dict(line=3, revision="rev-a")
        self.b = dict(line=6, revision="rev-b", bundle_sha256="f" * 64)
        self.node = dict(publicId="save-note", nodeId=9)
        self.owner = dict(component_name="Button", source_file="../src/main.tsx", source_line=6,
                          instance_id="mounted", node_ids=[9])
        self.match = dict(self.node, components=[self.owner],
                          projectSource=dict(path="src/main.tsx", line=6, ownerIndex=0))
        self.forward = dict(status="resolved", activeCodeRevision="rev-b", sourcemapRevision="rev-b",
                            stale=False, matches=[self.match])
        self.reverse = dict(status="resolved", activeCodeRevision="rev-b", line=6, stale=False,
                            sourceQuery="src/main.tsx", sceneNodes=[self.node], instances=[self.owner])
        self.blank = dict(self.reverse, line=3, status="unavailable", sceneNodes=[], instances=[])
        self.loaded = dict(loaded=True, codeRevision="rev-b", artifactDigest=self.b["bundle_sha256"],
                           sourceCount=1, sources=["../src/main.tsx"], mappedLines=8)

    def test_edit_moves_the_declaration_off_its_old_line_and_changes_save_behaviour(self):
        original = 'function save() { return "Saved"; }\n\n<Button id="save-note" />\n'
        edited = maps.edition_b(original)
        self.assertEqual(edited.splitlines()[2], "")
        self.assertEqual(edited.splitlines()[5], '<Button id="save-note" />')
        self.assertIn('return "Saved B"', edited)

    def load(self, *, forward=None, reverse=None, blank=None, loaded=None):
        project = Mock()
        project.control.side_effect = [self.forward, self.reverse, self.blank, {}, loaded or self.loaded,
                                       forward or self.forward, reverse or self.reverse, blank or self.blank]
        maps.accept(project, "active.map", self.b, old=self.a)
        queries = [call("source", "--id", "save-note"),
                   call("source", "--file", "src/main.tsx", "--line", "6"),
                   call("source", "--file", "src/main.tsx", "--line", "3")]
        self.assertEqual(project.control.call_args_list, [
            *queries, call("acquire", "--ttl-secs", "60"), call("source", "--load-map", "active.map"), *queries])

    def test_load_must_preserve_the_mounted_instance_even_when_both_queries_agree(self):
        self.load()
        changed = dict(self.match, components=[dict(self.owner, instance_id="replacement")])
        with self.assertRaisesRegex(AssertionError, "mounted ownership"):
            self.load(forward=dict(self.forward, matches=[changed]))
        with self.assertRaisesRegex(AssertionError, "mounted ownership"):
            self.load(forward=dict(self.forward, matches=[dict(self.match, nodeId=8)]),
                      reverse=dict(self.reverse, sceneNodes=[dict(self.node, nodeId=8)]))
        with self.assertRaisesRegex(AssertionError, "owner"):
            self.load(forward=dict(self.forward, matches=[dict(self.match, components=[], projectSource=None)]))

    def test_reverse_must_name_the_same_project_owner_even_if_the_public_id_agrees(self):
        for owners in ([], [dict(self.owner, instance_id="different")], [self.owner, self.owner]):
            with self.subTest(owners=owners), self.assertRaisesRegex(AssertionError, "reverse owner"):
                self.load(reverse=dict(self.reverse, instances=owners))

    def test_old_line_must_be_unmapped_on_the_active_build(self):
        for bad in (dict(activeCodeRevision="rev-a"), dict(stale=True), dict(status="resolved"),
                    dict(line=6), dict(instances=[self.owner]), dict(sceneNodes=[self.node])):
            with self.subTest(bad=bad), self.assertRaisesRegex(AssertionError, "old JSX line"):
                self.load(blank=dict(self.blank, **bad))

    def test_valid_looking_summary_must_be_bound_to_the_active_bundle_and_project(self):
        self.load(loaded=dict(self.loaded, artifactDigest="sha256:" + self.b["bundle_sha256"]))
        for bad in (dict(loaded=False), dict(codeRevision="rev-a"), dict(artifactDigest="0" * 64),
                    dict(sourceCount=0), dict(sourceCount=True), dict(mappedLines=True),
                    dict(sources=["../node_modules/ui/src/main.tsx"]), dict(mappedLines=0)):
            with self.subTest(bad=bad), self.assertRaisesRegex(AssertionError, "wrong active project"):
                self.load(loaded=dict(self.loaded, **bad))
