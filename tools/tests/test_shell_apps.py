"""Guard the Shell's application selection checks independently of an X server."""
import hashlib
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

DRIVERS = Path(__file__).resolve().parents[1] / "e2e"
with patch.object(sys, "path", [str(DRIVERS), *sys.path]):
    import shell_x11


class ShellSelectionTests(unittest.TestCase):
    def test_child_must_match_one_complete_pair_of_arguments(self):
        app = "org.example.notes"
        digest = "f" * 64
        good = ["cavetto", "--app", app, "--expect-digest", digest]
        def read(args):
            return b"\0".join(value.encode() for value in args) + b"\0"

        with patch.object(Path, "read_bytes", return_value=read(good)) as cmdline:
            shell_x11.selected_command(19, app, digest)
            for args in (good + ["--app", app], good + ["--expect-digest", digest],
                         good[:-1], good[:-1] + [digest[:-1] + "e"],
                         good[:2] + [app + ".copy"] + good[3:]):
                cmdline.return_value = read(args)
                with self.assertRaisesRegex(AssertionError, "exact displayed"):
                    shell_x11.selected_command(19, app, digest)

    def test_fault_injection_rejects_links_ambiguous_matches_and_wrong_release(self):
        content = b"independent archive"
        digest = hashlib.sha256(content).hexdigest()
        with tempfile.TemporaryDirectory() as root:
            files = Path(root).resolve()
            installs = files / "profile" / "installed-apps" / "system" / "installs"
            path = installs / "journal" / "release-1.bin"
            twin = installs / "notes" / "release-1.bin"
            path.parent.mkdir(parents=True)
            twin.parent.mkdir()
            outside = files / "keep"
            outside.write_bytes(content)
            for link in (path.hardlink_to, path.symlink_to):
                link(outside)
                with self.assertRaisesRegex(AssertionError, "exactly one"):
                    shell_x11.corrupt_archive(files, digest)
                path.unlink()
                self.assertEqual(outside.read_bytes(), content)
            path.write_bytes(content)
            twin.write_bytes(content)
            with self.assertRaisesRegex(AssertionError, "exactly one"):
                shell_x11.corrupt_archive(files, digest)
            self.assertEqual(twin.read_bytes(), content)
            twin.write_bytes(b"another release")
            with self.assertRaisesRegex(AssertionError, "exactly one"):
                shell_x11.corrupt_archive(files, "f" * 64)
            self.assertEqual(path.read_bytes(), content)
            record = path.with_name("record.json")
            record.write_bytes(b"unmodified")
            target, altered = shell_x11.corrupt_archive(files, digest)
            self.assertEqual(target, path)
            self.assertEqual(path.read_bytes(), altered)
            self.assertNotEqual(path.read_bytes(), content)
            self.assertEqual(record.read_bytes(), b"unmodified")
            self.assertEqual(twin.read_bytes(), b"another release")
