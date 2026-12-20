"""Test fail-closed evidence checks. Real hosts are exercised by run-ecosystem.py."""

import importlib
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parents[1]
with patch.object(sys, "path", [str(TOOLS / "e2e"), *sys.path]):
    suite = importlib.import_module("run-ecosystem")
    from project_sdk import NotesProject, project_artifact, sha256


class ProjectChecks(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name)
        source = root / "src/main.tsx"
        source.parent.mkdir()
        source.write_text(suite.changed_template((TOOLS / "templates/notes.tsx").read_text()))
        self.config = root / "cavetto.json"
        self.config.write_text('{"version":1}')
        bundle = root / "dist/app.debug.js"
        bundle.parent.mkdir()
        bundle.write_text("example")
        self.project = SimpleNamespace(root=root, source=source, bundle=bundle)
        self.sidecar = bundle.with_name(bundle.name + ".manifest.json")
        self.manifest = {
            "artifact_id": "org.example.notes", "version": 1, "build_profile": "debug",
            "framework": "solid", "artifact_digest": sha256(bundle), "code_revision": "rev-example",
            "modules": [{"module_id": str(file.relative_to(root)), "digest": sha256(file)}
                        for file in (source, self.config)],
        }
        self.sidecar.write_text(json.dumps(self.manifest))

    def test_rejects_source_config_or_bundle_change_even_if_version_does_not_change(self):
        self.assertEqual(suite.artifact(self.project, "debug")["source_sha256"], sha256(self.project.source))
        for path in (self.config, self.project.source, self.project.bundle):
            with self.subTest(file=path.name):
                original = path.read_text()
                path.write_text(original + "\n")
                with self.assertRaises(AssertionError):
                    suite.artifact(self.project, "debug")
                path.write_text(original)

    def test_no_duplicate_module_or_identity_substitution(self):
        modules = self.manifest["modules"]
        for change in ({"modules": modules + modules[:1]}, {"modules": modules[:1]},
                       {"artifact_id": "org.other.notes"}, {"build_profile": "release"}, {"version": 2}):
            with self.subTest(field=list(change)):
                self.sidecar.write_text(json.dumps({**self.manifest, **change}))
                with self.assertRaises(AssertionError):
                    suite.artifact(self.project, "debug")

    def test_guide_verifies_source_maps_and_config_without_a_json_import(self):
        self.config.write_text(json.dumps(dict(id="org.example.notes", name="Guide", version=1, permissions=[])))
        mapping = self.project.bundle.with_suffix(".js.map")
        mapping.write_text("{}")
        modules = self.manifest["modules"][:1]
        debug = dict(self.manifest, name="Guide", capabilities=[], modules=modules,
                     code_revision="rev-" + sha256(self.project.bundle)[:12],
                     sourcemap_file=mapping.name, sourcemap_digest=sha256(mapping))
        self.sidecar.write_text(json.dumps(debug))
        self.assertEqual(project_artifact(self.project, "debug", guide=True)["config_sha256"], sha256(self.config))
        with self.assertRaisesRegex(AssertionError, "cavetto.json"):
            suite.artifact(self.project, "debug")  # The notes app imports its configuration.
        for change in ({"modules": []}, {"modules": self.manifest["modules"]}, {"name": "Other"},
                       {"capabilities": ["storage.app"]}, {"code_revision": "rev-old"}, {"sourcemap_digest": ""}):
            with self.subTest(field=list(change)):
                self.sidecar.write_text(json.dumps({**debug, **change}))
                with self.assertRaises(AssertionError):
                    project_artifact(self.project, "debug", guide=True)
        bundle = self.project.root / "dist/app.js"
        bundle.write_text(self.project.bundle.read_text())
        release = dict(debug, build_profile="release", sourcemap_file=None, sourcemap_digest=None)
        bundle.with_suffix(".js.manifest.json").write_text(json.dumps(release))
        self.assertEqual(project_artifact(self.project, "release", guide=True)["bundle_sha256"], sha256(bundle))
        bundle.with_suffix(".js.map").write_text("{}")
        with self.assertRaisesRegex(AssertionError, "source map"):
            project_artifact(self.project, "release", guide=True)

    def test_second_host_never_reinstalls_or_silently_switches_packages(self):
        root = self.project.root
        sdk = root / "sdk.tgz"
        sdk.write_bytes(b"first")
        args = SimpleNamespace(sdk=sdk, dev_home=root, out=root)
        first = SimpleNamespace(root=root / "notes", home=root, output=root, env={"a": "1"},
                                report={"versions": {sdk.name: sha256(sdk)}, "events": []})
        with patch.object(NotesProject, "run", side_effect=AssertionError("unexpected scaffold")):
            second = NotesProject(args, root, "web", [], existing=first)
            self.assertIs(first.report, second.report)
            self.assertIsNot(first.env, second.env)
            sdk.write_bytes(b"second")
            with self.assertRaisesRegex(AssertionError, "SDK changed"):
                NotesProject(args, root, "web", [], existing=first)
            with self.assertRaisesRegex(AssertionError, "share one"):
                NotesProject(args, root / "copy", "web", [], existing=first)


class ReceiptChecks(unittest.TestCase):
    """An archived, complete run is the input to the offline verifier only."""

    def setUp(self):
        self.root = TOOLS.parent / "docs/evidence/rune-linux-2026-12-19/ecosystem"
        self.events = json.loads((self.root / "summary.json").read_text())["events"]

    def test_every_recorded_frame_matches_its_receipt(self):
        suite.verify_recipients(self.events)
        seen = set()
        for row in self.events:
            name = "blank-trial.png" if row["event"] == "trial-timeout" else row.get("image")
            if name:
                self.assertEqual(Path(name).name, name)
                self.assertNotIn(name, seen)
                seen.add(name)
                self.assertEqual(sha256(self.root / name), row.get("screenshot_sha256", row.get("sha256")))
        self.assertEqual(len(seen), 54)

    def test_rejects_wrong_key_duplicated_download_changed_package_and_missing_shutdown(self):
        for event, field in (("trusted-fingerprint", "sha256"), ("download-verified", "signed_sha256"),
                             ("opened-selection", "digest"), ("desktop-closed", "exit"),
                             ("downloaded-app-complete", "private_data_removed")):
            index = max(i for i, item in enumerate(self.events) if item["event"] == event)
            before, row, after = self.events[:index], self.events[index], self.events[index + 1:]
            for replacement in ([], [row, row], [{**row, field: "0" * 64}]):
                with self.subTest(event=event, count=len(replacement)):
                    with self.assertRaises(AssertionError):
                        suite.verify_recipients(before + replacement + after)


if __name__ == "__main__":
    unittest.main()
