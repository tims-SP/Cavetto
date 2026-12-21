"""Offline Web assembly/activation checks. No build command or browser is substituted."""

import errno
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from tools import rune_web_assets as assets


def fixture(pkg, generation):
    modules = pkg / "snippets/rune-0123456789abcdef"
    modules.mkdir(parents=True)
    (modules / "main.js").write_text("export const generation = " + str(generation))
    (pkg / (assets.HOST + ".js")).write_text("import './snippets/rune-0123456789abcdef/main.js';")
    for name in (assets.HOST + "_bg.wasm", "cavetto_spidermonkey.wasm"):
        (pkg / name).write_bytes(b"\0asm\1\0\0\0")
    for name in assets.FONTS:
        (pkg / name).write_text(str(generation))


def snapshot(pkg):
    return {p.relative_to(pkg): p.read_bytes() for p in pkg.rglob("*") if p.is_file()}


class TestPreviewAssets(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.stage = self.root / ".cavetto/web-build-123abc"
        self.live = self.root / "pkg"
        self.candidate = self.stage / "pkg"
        self.previous = self.root / ".cavetto/web-binding-previous"
        fixture(self.live, 1)
        fixture(self.candidate, 2)
        (self.live / "note.txt").write_bytes(b"preserve unrelated data")
        self.original = snapshot(self.live)
        self.fresh = {**snapshot(self.candidate), Path("note.txt"): b"preserve unrelated data"}

    def publish(self):
        assets.publish_binding(self.root, self.stage, assets.RUNE_UNUSED_REVISION)

    def test_video_and_redistribution_notices_are_an_indivisible_set(self):
        reactor, license_file, relink = assets.VIDEO
        files = {reactor: b"\0asm\1\0\0\0", license_file: b"license", relink: b"instructions"}
        for name, data in files.items():
            (self.candidate / name).write_bytes(data)
        for name, data in files.items():
            for content in (None, b" ", b""):
                with self.subTest(name=name, content=content):
                    path = self.candidate / name
                    if content is None:
                        path.unlink()
                    else:
                        path.write_bytes(content)
                    with self.assertRaises(ValueError):
                        self.publish()
                    with self.assertRaises(ValueError):
                        assets.copy_rune_assets(self.candidate, self.root / "incomplete")
                    self.assertEqual(snapshot(self.live), self.original)
                    path.write_bytes(data)
        self.publish()
        packed = self.root / "kit/pkg"
        assets.copy_rune_assets(self.live, packed)
        for name, data in files.items():
            self.assertEqual((packed / name).read_bytes(), data)
        (packed / license_file).unlink()
        (packed / license_file).symlink_to(self.live / license_file)
        with self.assertRaises(ValueError):
            assets.video_assets(packed)

    def test_missing_decoder_cannot_silently_switch_the_active_engine(self):
        (self.live / assets.VIDEO[0]).write_bytes(b"\0asm\1\0\0\0")
        previous = snapshot(self.live)
        with self.assertRaisesRegex(ValueError, "Rebuild the video"):
            self.publish()
        self.assertEqual(snapshot(self.live), previous)

    def test_real_directory_replacement_preserves_other_files_and_open_handles(self):
        with (self.live / assets.FONTS[0]).open("rb") as opened:
            self.publish()
            self.assertEqual(opened.read(), b"1")
        self.assertEqual(snapshot(self.live), self.fresh)
        assets.verify_binding(self.live, assets.RUNE_UNUSED_REVISION)

    def test_empty_generation_can_be_repaired_without_reading_as_code(self):
        (self.live / (assets.HOST + ".js")).write_bytes(b"")
        (self.live / (assets.HOST + "_bg.wasm")).write_bytes(b"")
        (self.live / "cavetto_spidermonkey.wasm").write_bytes(b"")
        self.publish()
        self.assertEqual(snapshot(self.live), self.fresh)

    def test_bad_candidate_leaves_complete_previous_generation(self):
        binding = assets.HOST + ".js"
        for name, data in [
            (binding, b""),
            (binding, b"export {}"),
            (binding, b"import './snippets/missing.js'"),
            (binding, b"import './snippets/../other.js'"),
            ("extra.js", b"export {}"),
            ("snippets/rune-0123456789abcdef/src/platform/web/wasm_worker.js", b"wrong digest"),
            ("cavetto_spidermonkey.wasm", b"truncated"),
            ("Inter-LICENSE.txt", b""),
        ]:
            with self.subTest(name=name, data=data):
                target = self.candidate / name
                target.parent.mkdir(parents=True, exist_ok=True)
                before = target.read_bytes() if target.exists() else None
                target.write_bytes(data)
                with self.assertRaises(ValueError):
                    self.publish()
                self.assertEqual(snapshot(self.live), self.original)
                if before is None:
                    target.unlink()
                else:
                    target.write_bytes(before)

    def test_links_cannot_publish_or_modify_external_files(self):
        outside = self.root / "outside"
        outside.mkdir()
        (outside / "data").write_bytes(b"unrelated")
        for location in (self.live / "snippets", self.candidate, self.stage, self.previous, self.live):
            with self.subTest(location=location):
                saved = location.with_name(location.name + "-saved")
                if location.exists():
                    location.rename(saved)
                location.symlink_to(outside, target_is_directory=True)
                with self.assertRaises(ValueError):
                    self.publish()
                location.unlink()
                if saved.exists():
                    saved.rename(location)
                self.assertEqual(snapshot(self.live), self.original)
                self.assertEqual(snapshot(outside), {Path("data"): b"unrelated"})

    def test_exchange_failure_cannot_fall_back_across_filesystems(self):
        with patch.object(assets, "_exchange", side_effect=OSError(errno.EXDEV, "different devices")):
            with self.assertRaises(OSError):
                self.publish()
        self.assertEqual(snapshot(self.live), self.original)

    def test_interrupted_two_move_install_recovers_before_the_next_build(self):
        self.live.rename(self.previous)
        assets.recover_binding(self.root)
        self.assertEqual(snapshot(self.live), self.original)
        with patch.object(assets, "_exchange", return_value=False):
            self.publish()
        self.assertEqual(snapshot(self.previous), self.original)
        self.assertEqual(snapshot(self.live), self.fresh)
        assets.recover_binding(self.root)
        self.assertEqual(snapshot(self.live), self.fresh)

    def test_failure_of_second_move_restores_previous_immediately(self):
        rename = Path.rename

        def fail_on_install(path, target):
            if path == self.candidate:
                raise OSError(errno.ENOSPC, "full")
            return rename(path, target)

        with patch.object(assets, "_exchange", return_value=False), patch.object(Path, "rename", fail_on_install):
            with self.assertRaises(OSError):
                self.publish()
        self.assertEqual(snapshot(self.live), self.original)
        self.assertFalse(self.previous.exists())


if __name__ == "__main__":
    unittest.main()
