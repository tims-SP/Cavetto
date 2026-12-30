"""Negative controls for Linux process interruption and fresh CLI observations."""
import importlib
import json
from pathlib import Path
import signal
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

if sys.platform == "linux":
    with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
        recovery = importlib.import_module("run-install-recovery")


@unittest.skipUnless(sys.platform == "linux", "Linux install recovery")
class RecoveryChecks(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.profile = self.root / "profile"
        self.profile.mkdir()
        self.release = self.profile / "release-1.bin"
        self.src = self.root / "sample"
        self.src.write_bytes(b"abcdefgh")
        self.partial = self.profile / ".pending"
        self.partial.write_bytes(b"abcd")

    def cut(self, code=None, stdout=b""):
        result = SimpleNamespace(returncode=-signal.SIGXFSZ if code is None else code, stdout=stdout)
        return recovery.check_cut(result, self.profile, 1, self.src, 4)

    def test_signal_alone_cannot_prove_a_partially_written_release(self):
        self.assertEqual(self.cut(), self.partial)
        for code in (0, 1, -signal.SIGTERM):
            with self.subTest(code=code), self.assertRaises(AssertionError):
                self.cut(code)
        with self.assertRaises(AssertionError):
            self.cut(stdout=b"success")
        for data in (b"", b"abc", b"xxxx", b"abcdefgh"):
            self.partial.write_bytes(data)
            with self.subTest(data=data), self.assertRaises(AssertionError):
                self.cut()
        self.partial.unlink()
        with self.assertRaises(AssertionError):
            self.cut()

    def test_rejects_ambiguous_stage_or_publication_before_retry(self):
        stage = self.profile / "another"
        stage.mkdir()
        (stage / ".pending").write_bytes(b"abcd")
        with self.assertRaises(AssertionError):
            self.cut()
        (stage / ".pending").unlink()
        self.release.write_bytes(self.src.read_bytes())
        with self.assertRaises(AssertionError):
            self.cut()

    def test_interrupted_record_requires_old_selection_and_new_prefix(self):
        record = self.profile / "record.json"
        old, new = b"abcefg", b"abcdgh"
        record.write_bytes(old)
        result = SimpleNamespace(returncode=-signal.SIGXFSZ, stdout=b"")

        def check():
            prefix = recovery.check_record_cut(result, self.profile, record, old, 4)
            recovery.check_retry(prefix, new)

        check()
        for content in (old[:4], new[:3], new[:5], b"abcdgh"):
            self.partial.write_bytes(content)
            with self.subTest(content=content), self.assertRaises(AssertionError):
                check()
        self.partial.write_bytes(new[:4])
        record.write_bytes(new)
        with self.assertRaises(AssertionError):
            check()
        record.write_bytes(old)
        self.partial.rename(self.root / "other")
        self.partial.symlink_to(self.root / "other")
        with self.assertRaises(AssertionError):
            check()

    def test_cut_before_the_first_changed_byte_is_inconclusive(self):
        record = self.profile / "record.json"
        old = b"abcdef"
        record.write_bytes(old)
        result = SimpleNamespace(returncode=-signal.SIGXFSZ, stdout=b"")
        with self.assertRaises(AssertionError):
            recovery.check_record_cut(result, self.profile, record, old, 4)

    def test_record_retry_requires_an_exact_proper_prefix(self):
        recovery.check_retry(b"abc", b"abcd")
        for prefix in (b"", b"acd", b"abcd", b"abcde"):
            with self.subTest(prefix=prefix), self.assertRaises(AssertionError):
                recovery.check_retry(prefix, b"abcd")

    def test_selection_must_be_unlaunched_and_match_the_original_bytes(self):
        self.release.write_bytes(self.src.read_bytes())
        digest = recovery.sha256(self.src)
        state = dict(id=recovery.registry.APP, publisher="fixture", digest=digest,
                     version=1, highest=1, installed=True, enabled=True,
                     needs_confirmation=True, previous=None)

        def check():
            recovery.check_selected(self.profile, state, 1, "fixture", digest)

        check()
        for key, value in (("publisher", "another"), ("digest", "different"), ("id", "other"),
                           ("version", True), ("highest", 3), ("enabled", False),
                           ("installed", False), ("previous", 1), ("needs_confirmation", False)):
            with self.subTest(key=key), patch.dict(state, {key: value}), self.assertRaises(AssertionError):
                check()
        self.release.write_bytes(b"abcdEfgh")
        with self.assertRaises(AssertionError):
            check()

    def test_verification_failure_stops_before_install_without_private_diagnostics(self):
        exe = self.root / "kit/bin/cavetto-dev"
        exe.parent.mkdir(parents=True)
        exe.touch()
        (self.profile / "summary.json").write_text("{}")
        out = self.root / "out"
        argv = ["driver", "--dev-home", str(self.root / "kit"), "--ecosystem", str(self.profile), "--out", str(out)]
        error = RuntimeError(f"private data in {self.root}")
        with patch.object(sys, "argv", argv), patch.object(recovery, "exercise") as attempt, \
                patch.object(recovery.signed_notes, "verified", side_effect=error) as verify, \
                self.assertRaises(SystemExit) as failed:
            recovery.main()
        attempt.assert_not_called()
        self.assertEqual(verify.call_args.args[1].cli, exe)
        self.assertTrue(verify.call_args.kwargs["upgrade"])
        result = (out / "summary.json").read_text()
        self.assertEqual(json.loads(result)["events"], [{"event": "failure", "kind": "RuntimeError"}])
        self.assertNotIn(str(self.root), result + str(failed.exception))


if __name__ == "__main__":
    unittest.main()
