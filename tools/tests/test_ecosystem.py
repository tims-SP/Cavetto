"""Test fail-closed evidence checks. Real hosts are exercised by run-ecosystem.py."""

import importlib
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from PIL import Image

TOOLS = Path(__file__).resolve().parents[1]
with patch.object(sys, "path", [str(TOOLS / "e2e"), *sys.path]):
    suite = importlib.import_module("run-ecosystem")
    from manager_title import glyphs, readable
    from project_sdk import NotesProject, engine_version, project_artifact, sha256


class EngineChecks(unittest.TestCase):
    def setUp(self):
        pin = json.loads((TOOLS / "mozjs_prebuilt_manifest.json").read_text())["version"]
        self.version = "JavaScript-C" + pin.partition("-")[0]
        self.native = dict(event="started", target="native", engine=self.version, generation=1,
                           backend="rune", execution_mode="native-window")
        self.web = dict(event="started", target="web", backend="rune", renderer="cpu",
                        generation=1, frame=3, proof=dict(engine=self.version, instances=1, nodes=43, revision=1))

    def test_live_hosts_can_start_in_either_order_and_restart(self):
        for renderer in ("cpu", "webgpu"):
            web = dict(self.web, renderer=renderer)
            for starts in ([web, self.native], [self.native, web]):
                reload = dict(web, event="reloaded", generation=2, frame=41,
                              proof=dict(web["proof"], revision=4, nodes=12))
                events = [*starts, dict(web, event="refreshed"), reload, self.native]
                self.assertEqual(engine_version(events, paired=True), self.version)

    def test_missing_hosts_and_simulated_or_empty_frames_fail(self):
        for events in ([], [self.web] * 2, [self.native], [dict(self.web, event="reloaded"), self.web]):
            with self.assertRaises(AssertionError):
                engine_version(events, paired=True)
        for host, fields in (
                (self.native, dict(execution_mode="headless", backend="other", engine="JavaScript-C")),
                (self.web, dict(proof=None, renderer="", generation=False, frame=0, backend=None))):
            for name, value in fields.items():
                with self.subTest(field=name), self.assertRaises(AssertionError):
                    engine_version([{**host, name: value}])
        for name, value in (("instances", True), ("instances", 2), ("nodes", 0),
                            ("revision", -1), ("engine", "v8")):
            with self.subTest(field=name), self.assertRaises(AssertionError):
                engine_version([dict(self.web, proof={**self.web["proof"], name: value})])

    def test_reloads_must_advance_their_own_host(self):
        for host in (self.native, self.web):
            with self.subTest(host=host["target"]), self.assertRaisesRegex(AssertionError, "advance"):
                engine_version([self.native, self.web, dict(host, event="reloaded")], paired=True)

        with self.assertRaisesRegex(AssertionError, "advance"):
            engine_version([self.native, dict(self.native, event="reloaded", generation=3)])
        with self.assertRaisesRegex(AssertionError, "refresh"):
            engine_version([self.web, dict(self.web, event="refreshed", generation=2)])

    def test_equal_but_obsolete_hosts_are_not_the_pinned_engine(self):
        other = "JavaScript-C1.0.0"
        with self.assertRaisesRegex(AssertionError, "pinned"):
            engine_version([dict(self.native, engine=other),
                            dict(self.web, proof=dict(self.web["proof"], engine=other))], paired=True)

    def test_no_engine_drift_on_start_reload_or_refresh(self):
        other = "JavaScript-C1.0.0"
        for event in ("started", "reloaded", "refreshed"):
            changed = dict(self.web, event=event, proof=dict(self.web["proof"], engine=other))
            with self.subTest(event=event), self.assertRaisesRegex(AssertionError, "engine changed"):
                engine_version([self.native, self.web, changed], paired=True)
        with self.assertRaisesRegex(AssertionError, "engine changed"):
            engine_version([self.native, dict(self.native, event="reloaded", engine=other)])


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

    def check_frames(self, root, events):
        suite.verify_recipients(events)
        seen = set()
        for row in events:
            name = "blank-trial.png" if row["event"] == "trial-timeout" else row.get("image")
            if name:
                self.assertEqual(Path(name).name, name)
                self.assertNotIn(name, seen)
                seen.add(name)
                self.assertEqual(sha256(root / name), row.get("screenshot_sha256", row.get("sha256")))
        return seen

    def test_every_recorded_frame_matches_its_receipt(self):
        self.assertEqual(len(self.check_frames(self.root, self.events)), 54)

    def test_cold_review_titles_and_every_developer_and_recipient_capture(self):
        # Preserve the earlier first-frame failure above as a separate run.
        for name in ("ecosystem-verified", "ecosystem-0442"):
            with self.subTest(run=name):
                self.check_complete(self.root.with_name(name))

    def test_latest_release_uses_the_tested_desktop_and_same_developer_tools(self):
        def read(path):
            return json.loads((self.root.parent / path).read_bytes())

        run = read("ecosystem-0442/summary.json")
        self.assertEqual(run["versions"], read("sdk-0426/calendar.json")["versions"])
        self.assertEqual(run["desktop_sha256"], read("installation-0442/installed/report.json")["elf_sha256"])
        self.assertEqual(run["desktop_sha256"], read("media-0442/installed/report.json")["desktop_sha256"])
        revisions = [row for row in run["events"] if row["event"] == "shared-revision"]
        self.assertEqual([row["engine"] for row in revisions], ["JavaScript-C153.9.0"] * 2)

    def check_complete(self, root):
        events = json.loads((root / "summary.json").read_bytes())["events"]
        captures = self.check_frames(root, events)
        self.assertEqual(len(captures), 58)
        titles = [row for row in events if row["event"] == "title-rendering"]
        self.assertEqual([item["version"] for item in titles], [1, 3])
        for record, prefix in zip(titles, ("recipient-1-download", "recipient-2-update")):
            self.assertIsNone(record["invalid_at_ms"])
            self.assertGreaterEqual(record["span_ms"], 4000)
            self.assertGreater(record["frames"], 1)
            for stage in ("first", "last"):
                name = f"{prefix}-title-{stage}.png"
                self.assertIn(name, captures)
                with Image.open(root / name) as image:
                    rgb = image.convert("RGB")
                    self.assertTrue(readable(rgb))
                    self.assertEqual(glyphs(rgb), record[stage + "_widths"])
        complete = events[-1]
        self.assertEqual(complete["event"], "ecosystem-complete")
        revisions = [row for row in events if row["event"] == "shared-revision"]
        self.assertEqual(len(revisions), 2)
        self.assertEqual(revisions[0]["config_sha256"], revisions[1]["config_sha256"])
        self.assertNotEqual(revisions[0]["source_sha256"], revisions[1]["source_sha256"])
        self.assertNotEqual(revisions[0]["bundle_sha256"], revisions[1]["bundle_sha256"])
        self.assertEqual(revisions[1]["revision"], complete["debug_revision"])
        developer = complete["developer_captures"]
        self.assertEqual(set(developer), {"linux", "linux-saved", "linux-reopened",
                                         "web-validation", "web-restored"})
        for stem, digest in developer.items():
            name = stem + ".png"
            self.assertEqual(sha256(root / name), digest)
            captures.add(name)
        self.assertEqual({p.name for p in root.glob("*.png")}, captures)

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
