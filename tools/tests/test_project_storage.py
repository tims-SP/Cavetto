"""Offline checks for SDK storage acceptance. No running host or browser."""

from importlib import import_module
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    sdk = import_module("project_sdk")
    suite = import_module("run-project-storage")


class StorageBuild(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name)
        source = root / "src/main.tsx"
        source.parent.mkdir()
        source.write_text("export {};")
        bundle = root / "dist/app.debug.js"
        bundle.parent.mkdir()
        bundle.write_text("compiled")
        self.project = SimpleNamespace(root=root, source=source, bundle=bundle)

    def build(self, version, *, config_version=None):
        project = self.project
        config = project.root / "cavetto.json"
        config.write_text(json.dumps(dict(id="org.example.notes", name="Notes", permissions=["storage.app"],
                                          version=version if config_version is None else config_version)))
        mapping = project.bundle.with_suffix(".js.map")
        mapping.write_text("{}")
        digest = sdk.sha256(project.bundle)
        manifest = dict(artifact_id="org.example.notes", name="Notes", capabilities=["storage.app"],
                        version=version, framework="solid", build_profile="debug", artifact_digest=digest,
                        modules=[dict(module_id=str(path.relative_to(project.root)), digest=sdk.sha256(path))
                                 for path in [project.source, config]],
                        sourcemap_file=mapping.name, sourcemap_digest=sdk.sha256(mapping),
                        code_revision="rev-" + digest[:12])
        project.bundle.with_suffix(".js.manifest.json").write_text(json.dumps(manifest))

    def test_versions_are_integers_even_if_numerically_equal(self):
        for bad in (True, 1.0):
            with self.subTest(manifest=bad), self.assertRaises(AssertionError):
                self.build(bad)
                sdk.project_artifact(self.project, "debug")
            with self.subTest(config=bad), self.assertRaises(AssertionError):
                self.build(1, config_version=bad)
                sdk.project_artifact(self.project, "debug", guide=True)

    def test_default_still_requires_v1_and_a_real_update_must_match(self):
        self.build(1)
        initial = sdk.project_artifact(self.project, "debug")
        self.assertEqual(initial, sdk.project_artifact(self.project, "debug", version=1))
        for bad in (True, 1.0, 2):
            with self.subTest(expected=bad), self.assertRaises(AssertionError):
                sdk.project_artifact(self.project, "debug", version=bad)
        self.build(2)
        with self.assertRaises(AssertionError):
            sdk.project_artifact(self.project, "debug")
        update = sdk.project_artifact(self.project, "debug", guide=True, version=2)
        self.assertNotEqual(initial["config_sha256"], update["config_sha256"])
        self.build(2, config_version=1)
        with self.assertRaises(AssertionError):
            sdk.project_artifact(self.project, "debug", guide=True, version=2)


class StorageChecks(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.app = Mock(target="web", root=root, output=root, source=root / "notes.tsx")
        self.app.source.write_text("mount(Notes);")
        self.app.check_capabilities.return_value = {"app_id": suite.A, "code_revision": "v1"}
        self.app.check_map.return_value = "v1"

    def test_wrong_subject_or_stale_source_cannot_justify_a_read(self):
        with patch.object(suite, "project_artifact", return_value={"revision": "v1"}):
            suite.active(self.app, "initial", suite.A, 1)
            with self.assertRaises(AssertionError):
                suite.active(self.app, "wrong-subject", suite.B, 1)
            self.app.check_map.return_value = "another-build"
            with self.assertRaises(AssertionError):
                suite.active(self.app, "stale", suite.A, 1)
        self.app.record.assert_called_once()

    def test_no_saved_screenshot_or_success_on_wrong_value_or_partial_status(self):
        denied = "Storage unavailable · DENIED"
        for status, value, expected_status, expected in [
            ("Restored", "other subject", "Restored", "our note"),
            ("Restored", "uncommitted", "Restored", "our note"),
            (denied, "must be hidden", denied, ""),
            ("Storage unavailable · STORAGE_ERROR", "", denied, ""),
            ("Saved with warnings", "our note", "Saved", "our note"),
        ]:
            self.app.node.side_effect = lambda key: {"note-status": {"name": status},
                                                      "note-input": {"value": value}}[key]
            with self.subTest(status=status), self.assertRaises(AssertionError):
                suite.note(self.app, "check", expected_status, expected, enabled=expected_status != denied)
        self.app.record.assert_not_called()
        self.app.page.screenshot.assert_not_called()

    def test_only_a_host_rejection_retaining_the_same_generation_and_build_counts(self):
        initial = {"revision": "v1", "config_sha256": "a"}
        candidate = {"revision": "trial", "config_sha256": "a"}
        for code, generation, revision in [("PERMISSION_DENIED", 1, "v1"), ("HOST_ERROR", 2, "v1"),
                                           ("HOST_ERROR", 1, "trial")]:
            self.app.source.write_text("mount(Notes);")
            self.app.control.return_value = {"code": code}
            self.app.check_capabilities.return_value = {"code_revision": revision}
            with (self.subTest(code=code, generation=generation, revision=revision),
                  patch.object(suite, "project_artifact", return_value=candidate),
                  patch.object(suite.sessions, "identity", side_effect=[("page", 1), ("page", generation)]),
                  self.assertRaises(AssertionError)):
                suite.reject_candidate(self.app, initial, "note")
        self.app.record.assert_not_called()

    def test_reloads_must_advance_exactly_one_generation(self):
        (self.app.root / "cavetto.json").write_text("{}")
        for old, new in [(1, 1), (1, 3), (0, 2)]:
            self.app.control.return_value = {"old_generation": f"gen-{old}", "new_generation": f"gen-{new}"}
            with (self.subTest(old=old, new=new),
                  patch.object(suite.sessions, "identity", return_value=("page", object(), 1)),
                  self.assertRaises(AssertionError)):
                suite.reload_project(self.app, [], "undeclared")
        self.app.next_generation.assert_not_called()
