"""Installer behavior with isolated users, fixture executables and a real Desktop Entry parser."""
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

if sys.platform == "linux":
    with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1]), *sys.path]):
        import linux_desktop as desktop


@unittest.skipUnless(sys.platform == "linux", "Linux user installation")
class DesktopInstallerTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.work = Path(temp.name)
        self.home = self.work / '用户 path %40 $user "quotes" \x60tick\x60 \\test'
        self.home.mkdir()
        self.data = self.home / "other data"
        self.env = {**os.environ, "HOME": str(self.home), "XDG_DATA_HOME": str(self.data)}
        with patch.dict(os.environ, self.env):
            self.manager = desktop.installer.Installation()
        self.root = self.manager.base
        self.launcher = self.manager.command
        self.manage = self.launcher.with_name("cavetto-manage")
        self.desktop = self.data / "applications" / desktop.installer.ENTRY
        self.note = self.data / "cavetto/home/Documents/note.txt"
        self.note.parent.mkdir(parents=True)
        self.note.write_text("keep me")
        self.v1 = self.package("one")

    def package(self, name, code=0):
        binary = self.work / ("fixture-" + name)
        binary.write_text(
            '#!/bin/sh\n'
            f'if [ "$1" = --check ]; then exit {code}; fi\n'
            f'echo {name} > "$HOME/launched"\necho {name}\n'
        )
        root = self.work / name
        desktop.stage(root, binary)
        return root

    def invoke(self, *args, failure=None):
        # CI may run as root in a container. Run only the test in a mocked user
        # context there and leave the real installer's root check in place.
        if os.geteuid() == 0 and Path(args[0]).name in ("install", "cavetto-manage"):
            args = (sys.executable, "-I", "-c",
                    "import os,runpy,sys; os.geteuid=lambda: 1; sys.argv=sys.argv[1:]; "
                    "runpy.run_path(sys.argv[0],run_name='__main__')", *args)
        result = subprocess.run(args, cwd=self.work, env=self.env, text=True,
                                capture_output=True, timeout=15)
        if failure:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(failure, result.stderr)
        else:
            self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout.strip()

    def install(self, package, **kwargs):
        return self.invoke(package / "install", **kwargs)

    def test_first_install_update_switch_back_and_remove_only_owned_files(self):
        self.install(self.v1)
        self.assertEqual(self.invoke(self.launcher), "one")
        self.assertIn("Previous: none", self.invoke(self.manage))
        self.invoke(self.manage, "--rollback", failure="No previous version")
        self.install(self.v1)
        self.assertIn("Previous: none", self.invoke(self.manage, "--status"))
        self.install(self.package("two"))
        self.assertEqual(self.invoke(self.launcher), "two")
        self.invoke(self.manage, "--rollback")
        self.assertEqual(self.invoke(self.launcher), "one")
        self.install(self.package("three"))
        self.assertEqual(self.invoke(self.launcher), "three")
        self.assertEqual(sum(p.is_dir() and not p.is_symlink() for p in self.root.iterdir()), 2)
        self.invoke(self.manage, "--uninstall")
        for path in [self.launcher, self.manage, self.desktop, self.root, *self.manager.links]:
            self.assertFalse(os.path.lexists(path), path)
        self.assertEqual(self.note.read_text(), "keep me")

    def test_existing_launcher_and_broken_symlinks_are_never_replaced(self):
        self.launcher.parent.mkdir(parents=True)
        self.launcher.write_text("owned by someone else")
        self.install(self.v1, failure="Another file owns")
        self.assertEqual(self.launcher.read_text(), "owned by someone else")
        self.launcher.unlink()
        self.launcher.symlink_to("other")
        self.install(self.v1, failure="Another file owns")
        self.assertEqual(os.readlink(self.launcher), "other")

    def test_repair_recovers_only_missing_entries_and_preserves_rollback(self):
        self.install(self.v1)
        self.install(self.package("two"))
        before = self.invoke(self.manage, "--status")
        self.desktop.unlink()
        self.invoke(self.manage, "--status", failure="--repair")
        self.invoke(self.manage, "--repair")
        self.assertTrue(self.desktop.is_file())
        self.assertEqual(self.invoke(self.manage), before)
        for link in self.manager.links:
            link.unlink()
        for target in (self.manager.current, self.manager.previous):
            (target / desktop.installer.ENTRY).unlink()
        self.invoke(self.v1 / "install", "--repair")
        self.assertEqual(self.invoke(self.manage), before)
        self.assertEqual(self.invoke(self.launcher), "two")
        self.assertTrue(all(path.is_file() for path in self.manager.links))
        self.invoke(self.manage, "--rollback")
        self.assertEqual(self.invoke(self.launcher), "one")
        self.assertTrue(self.desktop.is_file())
        self.assertEqual(self.note.read_text(), "keep me")

    def test_status_and_repair_reject_non_executable_current_manager(self):
        self.install(self.v1)
        self.install(self.package("two"))
        current = self.manager.current
        previous = self.manager.previous
        manager = current / "install"
        manager.chmod(0o600)
        pointers = (current.readlink(), previous.readlink())
        for action in ("--status", "--repair"):
            with self.subTest(action=action):
                self.invoke(self.v1 / "install", action, failure="cavetto-manage is not executable")
                self.assertEqual(manager.stat().st_mode & 0o777, 0o600)
                self.assertEqual((current.readlink(), previous.readlink()), pointers)
                self.assertEqual(self.invoke(self.launcher), "two")
                self.assertEqual(self.note.read_text(), "keep me")

        # A verified download can still switch back to the healthy version.
        self.invoke(self.v1 / "install", "--rollback")
        self.assertEqual(self.invoke(self.launcher), "one")
        self.invoke(self.manage, "--status")
        self.invoke(self.manage, "--uninstall")
        self.assertEqual(self.note.read_text(), "keep me")

    def test_repair_refuses_replaced_launchers_entries_or_content(self):
        self.install(self.v1)
        self.desktop.unlink()
        self.desktop.write_text("my launcher")
        self.invoke(self.manage, "--repair", failure="Another file owns")
        self.assertEqual(self.desktop.read_text(), "my launcher")
        self.desktop.unlink()
        generated = self.manager.current / desktop.installer.ENTRY
        generated.write_text("custom")
        self.invoke(self.manage, "--repair", failure="Unexpected desktop entry")
        self.assertEqual(generated.read_text(), "custom")
        generated.unlink()
        generated.symlink_to(self.note)
        self.invoke(self.manage, "--repair", failure="Unexpected desktop entry")
        self.assertEqual(self.note.read_text(), "keep me")
        generated.unlink()
        (self.manager.current / "cavetto.svg").write_text("damaged")
        self.invoke(self.manage, "--repair", failure="Checksum mismatch")
        self.assertFalse(generated.exists())
        self.assertFalse(os.path.lexists(self.desktop))

    def test_reinstall_with_missing_generated_entry_validates_the_download_first(self):
        self.install(self.v1)
        generated = self.manager.current / desktop.installer.ENTRY
        generated.unlink()
        damaged = self.package("two")
        (damaged / "README.txt").write_text("bad file")
        self.install(damaged, failure="Checksum mismatch")
        self.assertFalse(generated.exists())
        self.install(self.v1)
        self.assertTrue(self.desktop.is_file())
        self.assertEqual(self.invoke(self.launcher), "one")

    def test_staging_recovery_after_kill_does_not_block_uninstall_and_reinstall(self):
        self.install(self.v1)
        second = self.package("two")
        code = """
import os, runpy, sys
from pathlib import Path
os.umask(0o077)
installation = runpy.run_path(sys.argv[1])["Installation"]
scope = installation.stage.__globals__
copy = scope["shutil"].copyfile
def interrupted(source, destination, **kwargs):
    copy(source, destination, **kwargs)
    os._exit(75)
scope["shutil"].copyfile = interrupted
installation().run("install", Path(sys.argv[1]).parent)
"""
        result = subprocess.run([sys.executable, "-I", "-c", code, second / "install"],
                                cwd=self.work, env=self.env, text=True, capture_output=True, timeout=15)
        self.assertEqual(result.returncode, 75, result.stderr)
        pending = self.root / os.readlink(self.manager.preparing)
        self.assertTrue((pending / "payload/cavetto").is_file())
        self.assertEqual(self.invoke(self.launcher), "one")
        self.invoke(self.manage, "--status")
        self.assertFalse(pending.exists())
        self.assertFalse(os.path.lexists(self.manager.preparing))
        self.install(second)
        self.invoke(self.manage, "--uninstall")
        self.assertFalse(self.root.exists())
        self.install(self.v1)
        self.assertEqual(self.invoke(self.launcher), "one")
        self.assertEqual(self.note.read_text(), "keep me")

    def test_stage_recovery_never_follows_links_or_removes_unrecognized_files(self):
        self.install(self.v1)
        marker = self.manager.preparing
        marker.symlink_to(self.note.parent)
        self.invoke(self.manage, "--status", failure="Conflicting Cavetto staging")
        marker.unlink()
        target = self.root / (".stage-" + "a" * 32)
        marker.symlink_to(target.name)
        target.symlink_to(self.note.parent)
        self.invoke(self.manage, "--uninstall", failure="Conflicting Cavetto staging")
        target.unlink()
        target.mkdir(mode=0o700)
        self.invoke(self.manage, "--status", failure="Conflicting Cavetto staging")
        self.assertTrue(target.is_dir())
        (target / "payload").mkdir(mode=0o700)
        self.invoke(self.manage, "--status", failure="Conflicting Cavetto staging")
        self.assertTrue((target / "payload").is_dir())
        os.link(self.manager.marker, target / desktop.installer.MARKER)
        target = target / "payload"
        (target / "cavetto").write_text("partial")
        (target / "cavetto").chmod(0o600)
        (target / "unrelated").write_text("mine")
        self.invoke(self.manage, "--repair", failure="Conflicting Cavetto staging")
        self.assertEqual((target / "unrelated").read_text(), "mine")
        (target / "unrelated").unlink()
        (target / "install").symlink_to(self.note)
        self.invoke(self.manage, "--status", failure="Conflicting Cavetto staging")
        self.assertEqual((target / "cavetto").read_text(), "partial")
        self.assertEqual(self.note.read_text(), "keep me")
        self.assertEqual(self.invoke(self.launcher), "one")

    def test_untracked_legacy_temporary_files_survive_uninstall_and_allow_reinstall(self):
        self.install(self.v1)
        legacy = self.root / ".stage-z008ad1e"
        legacy.mkdir(mode=0o700)
        file = legacy / "cavetto"
        file.write_text("unknown")
        self.assertIn("Other files remain", self.invoke(self.manage, "--uninstall"))
        self.assertTrue(self.manager.marker.is_file())
        self.install(self.v1)
        self.assertEqual(file.read_text(), "unknown")
        self.assertEqual(self.note.read_text(), "keep me")

    def test_tampering_and_failure_to_start_leave_the_current_build_active(self):
        self.install(self.v1)
        bad = self.package("bad", code=1)
        self.install(bad, failure="non-zero exit")
        self.assertEqual(self.invoke(self.launcher), "one")
        self.assertFalse((self.root / desktop.installer.verify(bad)).exists())
        self.assertFalse(self.manager.previous.is_symlink())
        (bad / "cavetto").write_text("tampered")
        self.install(bad, failure="Checksum mismatch")
        self.assertEqual(self.invoke(self.launcher), "one")
        (bad / "cavetto").unlink()
        (bad / "cavetto").symlink_to(self.v1 / "cavetto")
        self.install(bad, failure="regular file")
        self.invoke(self.manage, "--uninstall")
        self.assertEqual(self.note.read_text(), "keep me")

    def test_failed_update_keeps_the_last_two_working_builds(self):
        self.install(self.v1)
        self.install(self.package("two"))
        self.install(self.package("broken", code=42), failure="non-zero exit")
        self.assertEqual(self.invoke(self.launcher), "two")
        self.invoke(self.manage, "--rollback")
        self.assertEqual(self.invoke(self.launcher), "one")
        self.assertEqual(sum(p.is_dir() and not p.is_symlink() for p in self.root.iterdir()), 2)

    def interrupt(self, source, step, action="install"):
        # Run the packaged installer in a child and exit after the actual
        # durable replace, skipping Python cleanup handlers just like a kill.
        code = """
import os, runpy, sys
from pathlib import Path
install = runpy.run_path(sys.argv[1])["Installation"]
scope = install.activate.__globals__
swap = scope["swap_link"]
def killed(link, target):
    swap(link, target)
    if link.name == sys.argv[2]:
        os._exit(76)
scope["swap_link"] = killed
install().run(sys.argv[3], Path(sys.argv[1]).parent)
"""
        result = subprocess.run([sys.executable, "-I", "-c", code, source / "install", step, action],
                                cwd=self.work, env=self.env, text=True, capture_output=True, timeout=15)
        self.assertEqual(result.returncode, 76, result.stderr)
        self.assertTrue(self.manager.journal.is_file())

    def test_kill_after_previous_restores_original_rollback_choice_and_allows_retry(self):
        self.install(self.v1)
        self.install(self.package("two"))
        third = self.package("three")
        before = self.invoke(self.manage, "--status")
        self.interrupt(third, "previous")
        self.assertEqual(self.invoke(self.launcher), "two")
        self.assertEqual(self.invoke(self.manage, "--status"), before)
        self.assertEqual(self.invoke(self.manage, "--status"), before)
        self.assertFalse(self.manager.journal.exists())
        self.assertFalse((self.root / desktop.installer.verify(third)).exists())
        self.invoke(self.manage, "--rollback")
        self.assertEqual(self.invoke(self.launcher), "one")
        self.install(third)
        self.assertEqual(self.invoke(self.launcher), "three")
        self.assertEqual(self.note.read_text(), "keep me")

    def test_kill_after_current_preserves_committed_build_and_can_roll_back(self):
        self.install(self.v1)
        second = self.package("two")
        self.install(second)
        self.interrupt(self.package("three"), "current")
        self.assertEqual(self.invoke(self.launcher), "three")
        status = self.invoke(self.manage, "--status")
        self.assertIn("Previous: " + desktop.installer.verify(second), status)
        self.assertFalse((self.root / desktop.installer.verify(self.v1)).exists())
        self.assertFalse(self.manager.journal.exists())
        self.invoke(self.manage, "--rollback")
        self.assertEqual(self.invoke(self.launcher), "two")
        self.invoke(self.manage, "--uninstall")
        self.assertEqual(self.note.read_text(), "keep me")

    def test_interrupted_rollback_recovers_without_deleting_either_release(self):
        self.install(self.v1)
        second = self.package("two")
        self.install(second)
        before = self.invoke(self.manage)
        self.interrupt(second, "previous", "rollback")
        self.assertEqual(self.invoke(self.manage), before)
        self.assertEqual(self.invoke(self.launcher), "two")
        self.interrupt(second, "current", "rollback")
        self.assertIn("Previous: " + desktop.installer.verify(second), self.invoke(self.manage))
        self.assertEqual(self.invoke(self.launcher), "one")
        self.invoke(self.manage, "--rollback")
        self.assertEqual(self.invoke(self.launcher), "two")

    def test_first_upgrade_interruption_and_recovery_validate_every_retained_version(self):
        self.install(self.v1)
        second = self.package("two")
        self.interrupt(second, "previous")
        self.assertIn("Previous: none", self.invoke(self.manage))
        self.install(second)
        third = self.package("three")
        self.interrupt(third, "previous")
        prior = self.root / desktop.installer.verify(self.v1)
        (prior / "unknown").write_text("unmanaged")
        self.invoke(self.manage, failure="Unrecognized files")
        self.assertTrue(self.manager.journal.is_file())
        self.assertEqual(self.invoke(self.launcher), "two")
        self.assertEqual((prior / "unknown").read_text(), "unmanaged")
        self.assertTrue((self.root / desktop.installer.verify(third)).is_dir())

    def test_bad_and_conflicting_switch_records_cannot_change_or_delete_releases(self):
        self.install(self.v1)
        self.install(self.package("two"))
        third = self.package("three")
        self.interrupt(third, "previous")
        journal = self.manager.journal
        original = journal.read_bytes()
        journal.write_bytes(original[:-1] + b"invalid")
        self.invoke(self.manage, "--uninstall", failure="conflicting Cavetto update record")
        journal.unlink()
        journal.symlink_to(self.note)
        self.invoke(self.manage, "--rollback", failure="conflicting Cavetto update record")
        journal.unlink()
        journal.write_bytes(original)
        self.manager.previous.unlink()
        self.manager.previous.symlink_to(desktop.installer.verify(third))
        self.invoke(self.manage, "--status", failure="conflicting Cavetto update record")
        self.assertEqual(self.invoke(self.launcher), "two")
        self.assertEqual(self.note.read_text(), "keep me")
        self.assertEqual(sum(p.is_dir() and not p.is_symlink() for p in self.root.iterdir()), 3)

    def test_external_replacement_and_unrecognized_files_stop_uninstall(self):
        self.install(self.v1)
        self.desktop.unlink()
        self.desktop.write_text("custom")
        self.invoke(self.manage, "--uninstall", failure="Another file owns")
        self.assertEqual(self.desktop.read_text(), "custom")
        self.desktop.unlink()
        extra = self.manager.current / "extra"
        extra.write_text("mine")
        self.invoke(self.manage, "--uninstall", failure="Unrecognized files")
        self.assertEqual(extra.read_text(), "mine")
        self.assertEqual(self.invoke(self.launcher), "one")

    def test_previous_pointer_cannot_escape_installation(self):
        self.install(self.v1)
        self.manager.previous.symlink_to(self.note.parent)
        self.invoke(self.manage, "--rollback", failure="Invalid installed version pointer")
        self.invoke(self.manage, "--uninstall", failure="Invalid installed version pointer")
        self.assertEqual(self.note.read_text(), "keep me")

    def test_rejects_unowned_or_redirected_base(self):
        self.root.mkdir(parents=True)
        self.root.chmod(0o755)
        self.install(self.v1, failure="private to your account")
        self.root.chmod(0o700)
        existing = self.root / "unknown"
        existing.write_text("owned")
        self.install(self.v1, failure="Refusing to take over")
        self.assertEqual(existing.read_text(), "owned")
        existing.unlink()
        self.root.rmdir()
        self.root.symlink_to(self.note.parent)
        self.install(self.v1, failure="Not a directory")
        self.assertEqual(self.note.read_text(), "keep me")

    def test_installer_requires_complete_exact_file_list(self):
        sums = self.v1 / "SHA256SUMS"
        lines = sums.read_text().splitlines(True)
        for damaged in (lines[:-1], lines + lines[:1], [lines[0].split()[0] + "  ../outside\n"]):
            sums.write_text("".join(damaged))
            with self.assertRaises(ValueError):
                desktop.installer.verify(self.v1)

    @unittest.skipUnless(shutil.which("gio") and shutil.which("desktop-file-validate"),
                         "requires desktop-file-utils and GLib")
    def test_desktop_entry_roundtrip_preserves_non_ascii_and_reserved_characters(self):
        self.install(self.v1)
        self.invoke("desktop-file-validate", self.desktop)
        self.invoke("gio", "launch", self.desktop)
        marker = self.home / "launched"
        deadline = time.monotonic() + 5
        while not marker.is_file() and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertEqual(marker.read_text().strip(), "one")

    def test_no_implicit_path_or_abi_acceptance(self):
        with self.assertRaisesRegex(ValueError, "ELF"):
            desktop.verify_binary(self.v1 / "cavetto", "x86_64", "0.1.0", self.work)
        with self.assertRaisesRegex(ValueError, "control"):
            desktop.installer.desktop("Exec=@EXEC@", Path("/x\ninvalid"))
