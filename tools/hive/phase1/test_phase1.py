import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import engine
import swarm
from tasks import ANDROID, AT, MOBILE, RUST, SDK, TASKS, WEB


class EngineTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        guard = patch.object(engine.capacity, "WINDOW", engine.capacity.ProviderWindow(folder.name))
        guard.start()
        self.addCleanup(guard.stop)

    def test_nonempty_blocking_cannot_pass(self):
        msg = {"reason": "test", "verdict": "pass", "limits": [], "blocking": []}
        self.assertTrue(swarm.valid_review(msg))
        for k, v in [("verdict", "repair"), ("reason", ""), ("blocking", ["fix"]), ("limits", None)]:
            self.assertFalse(swarm.valid_review({**msg, k: v}))
        self.assertTrue(swarm.valid_review({**msg, "verdict": "repair", "blocking": ["fix"]}))

    def test_approved_material_has_single_destination(self):
        for path in (AT, ANDROID, RUST):
            source = engine.approved(path)
            self.assertEqual(source.count("diff --git "), 1)
            self.assertIn("+++ b/" + path, source)
        with self.assertRaises(engine.Invalid):
            engine.approved(SDK)

    def test_untrusted_answer_or_wrong_path_cannot_write(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(engine, "ensure_paths"):
            wd = Path(tmp)
            for path in (MOBILE, SDK):
                (wd / path).parent.mkdir(exist_ok=True, parents=True)
                (wd / path).write_text("untouched")
            for f, old in (("../x", "untouched"), (SDK, "wrong context"), (MOBILE, "")):
                obj = {"edits": [{"file": f, "old": old, "new": "abc"}]}
                with self.assertRaises(engine.Invalid):
                    engine.edits(wd, TASKS["paths"], "abc", obj)
                self.assertEqual((wd / SDK).read_text(), "untouched")

    def test_existing_assertions_cannot_be_removed(self):
        src = "class T:\n    def test_ok(self):\n        self.assertTrue(flag)\n"
        for change in (src.replace("self.assertTrue(flag)", "pass"), src.replace("test_ok", "not_a_test")):
            with self.assertRaises(engine.Invalid):
                engine.check_python(SDK, src, change)

    def test_modified_test_can_strengthen_checks_without_skips(self):
        src = """class ProjectChecks:
    def test_second_host_never_reinstalls_or_silently_switches_packages(self):
        self.assertEqual(actual, expected)
    def test_other(self):
        self.skipTest("unrelated fixture")
"""
        strong = src.replace("self.assertEqual", "self.assertTrue(ready)\n        self.assertEqual")
        engine.check_python(SDK, src, strong)
        for modified in (
            strong.replace("self.assertTrue(ready)", 'self.skipTest("unrelated fixture")'),
            strong.replace("self.assertEqual(actual, expected)", "pass"),
            strong.replace("unrelated fixture", "different"),
            "import sys\n" + strong,
        ):
            with self.assertRaises(engine.Invalid):
                engine.check_python(SDK, src, modified)

    def test_review_requires_exact_findings_and_reasons(self):
        finding = "review REVIEW-LOGIC something"
        msg = {"reason": "test", "verdict": "pass", "limits": [], "blocking": []}
        for r in (None, {}, {finding: ""}, {finding[7:]: "fine"}, {finding: "结论和理由"}):
            self.assertFalse(swarm.valid_review(dict(msg, rulings=r), [finding]))
        self.assertTrue(swarm.valid_review(dict(msg, rulings={finding: "type-only fix"}), [finding]))

    def test_gate_forwards_only_identified_review_items(self):
        for rc, line in [
            (0, ""),
            (2, "review REVIEW-ASSERT test.py"),
            (2, ""),
            (1, "review x"),
            (3, "review y"),
        ]:
            with patch.object(swarm, "logged", side_effect=[(0, ""), (rc, line)]):
                if rc and not (rc == 2 and line):
                    with self.assertRaises(RuntimeError):
                        swarm.gate(Path("."), TASKS["paths"], Path("check"))
                else:
                    self.assertEqual(swarm.gate(Path("."), TASKS["paths"], Path("check")), line.splitlines())

    def test_production_change_preserves_android_checks(self):
        src = 'import subprocess\ndef check_local_build():\n    toolchain = ndk / "toolchains/llvm/prebuilt/linux-x86_64"\n    check(toolchain)'
        fixed = src.replace("import subprocess", "import subprocess\nimport sys").replace(
            'toolchain = ndk / "toolchains/llvm/prebuilt/linux-x86_64"',
            'host_tag = "darwin-x86_64" if sys.platform == "darwin" else "linux-x86_64"\n    toolchain = ndk / "toolchains/llvm/prebuilt" / host_tag',
        )
        engine.check_android(src, fixed)
        for bad in (
            fixed.replace("check(toolchain)", "pass"),
            fixed.replace("darwin-x86_64", "linux-x86_64"),
        ):
            with self.assertRaises(engine.Invalid):
                engine.check_android(src, bad)

    def test_only_web_fixture_root_can_change(self):
        src = "root = Path(temp)\nverify(root)\n"
        changed = src.replace("Path(temp)", "Path(temp).resolve()")
        engine.check_python(WEB, src, changed)
        with self.assertRaises(engine.Invalid):
            engine.check_python(WEB, src, changed.replace("verify(root)", "pass"))

    def test_acceptance_returns_green_but_incomplete_candidate(self):
        test = """class MobileSourceTest:
    def test_missing_explicit_feed_cannot_become_a_default_on_rebuild(self):
        expected = str(Path(missing).resolve())
        self.assertEqual(rebuilt["CAVETTO_DEV_FEED_XML"], expected)
"""
        self.assertIn("explicit 返回值", engine.acceptance(test)[0])
        self.assertEqual(
            engine.acceptance(
                test + '        self.assertEqual(explicit["CAVETTO_DEV_FEED_XML"], expected)\n'
            ),
            [],
        )
        self.assertTrue(
            engine.acceptance(test + '        self.assertEqual(explicit["CAVETTO_DEV_FEED_XML"], actual)\n')
        )

    def test_failed_acceptance_reopens_reviewed_item(self):
        state = {"state": "reviewed", "head": "old", "note": "ref"}
        with (
            patch.object(swarm, "row", return_value=state),
            patch.object(swarm, "git", return_value="old"),
            patch.object(swarm, "gaps", return_value=["missing check"]),
            patch.object(swarm, "event") as event,
        ):
            self.assertTrue(swarm.needs_work("paths", False))
            self.assertEqual(event.call_args.args[:2], ("paths", "changes_requested"))
            with patch.object(swarm, "gaps", return_value=[]):
                self.assertFalse(swarm.needs_work("paths", False))
            with patch.object(swarm, "git", return_value="moved"), self.assertRaises(engine.Invalid):
                swarm.needs_work("paths", False)

    def test_large_review_has_a_bounded_extra_budget(self):
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(engine, "run", return_value=(0, "{}", "")) as invoke,
        ):
            wd = Path(tmp)
            for role, size, expected in [("review", 20000, 420), ("review", 32, 180), ("develop", 20000, 180)]:
                engine.provider_call(wd, "x" * size, wd / "answer.json", role)
                self.assertEqual(invoke.call_args.kwargs["timeout"], expected)

    def test_stderr_not_persisted(self):
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(engine, "run", return_value=(1, "", "429 PRIVATE")),
        ):
            wd = Path(tmp)
            with self.assertRaisesRegex(RuntimeError, "rate limited"):
                engine.ask(wd, "prompt", wd / "out.json", "review")
            self.assertTrue(all("PRIVATE" not in f.read_text() for f in wd.iterdir()))

    def test_malformed_output_fails_closed(self):
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(engine, "run", return_value=(0, "bad answer", "")),
            self.assertRaises(engine.Invalid),
        ):
            engine.ask(Path(tmp), "prompt", Path(tmp) / "out.json", "review")

    def test_queue_persists_and_preserves_finished_work(self):
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(swarm, "ROOT", Path(tmp)),
            patch.object(swarm, "DB", Path(tmp) / "test.db"),
        ):
            swarm.setup(["android", "rust"])
            swarm.event("android", "reviewed", "done", "abc", 1)
            swarm.setup(["android", "rust"])
            with patch.object(swarm, "prepare", side_effect=AssertionError("unexpected redispatch")):
                swarm.work("android")
            self.assertEqual(swarm.row("android")["state"], "reviewed")
            self.assertEqual(swarm.row("android")["attempt"], 1)
            self.assertEqual(swarm.row("rust")["state"], "queued")
            with sqlite3.connect(swarm.DB) as conn:
                self.assertEqual(conn.execute("pragma journal_mode").fetchone()[0], "wal")

    def test_overlapping_ownership_is_rejected(self):
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(swarm, "ROOT", Path(tmp)),
            patch.object(swarm, "DB", Path(tmp) / "test.db"),
            self.assertRaises(engine.Invalid),
        ):
            swarm.setup(["paths", "paths"])


if __name__ == "__main__":
    unittest.main()
