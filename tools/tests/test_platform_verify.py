"""Shared desktop target inspection using existing portable file fixtures."""
import struct
import unittest
from tools.tests import test_macos_package as fixtures
from tools import verify_package, verify_macos_package

class PlatformVerifyTests(unittest.TestCase):
    def test_desktop_and_native_inspection_agree_on_macos_target(self):
        fixture = fixtures.MacOSPackageTests()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        root = fixture.roots["app"]
        for platform in (1, 2, 7):
            with self.subTest(platform=platform):
                fixture.put(root / "Contents/MacOS/Cavetto",
                            fixtures.macho(0x0100000C, fixtures.build_version(platform)), 0o755)
                for inspect in (
                    lambda: verify_package.verify_desktop_dir(root, "macos", ["arm64"]),
                    lambda: verify_macos_package.verify(root, "app", ["arm64"]),
                ):
                    if platform == 1:
                        self.assertEqual(inspect()["platform"], "macos")
                    else:
                        with self.assertRaisesRegex(ValueError, "macOS build version"):
                            inspect()

    def test_legacy_and_each_universal_slice_keep_the_same_platform_rules(self):
        fixture = fixtures.MacOSPackageTests()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        root = fixture.roots["app"]
        legacy = fixtures.macho(0x01000007, struct.pack("<4I", 0x24, 16, 0x0A0E00, 0x0B0000))
        for data, arches, valid in (
                (legacy, ["x86_64"], True),
                (fixtures.universal(1), ["arm64", "x86_64"], True),
                (fixtures.universal(2), ["arm64", "x86_64"], False),
                (fixtures.universal(7, wide=True), ["arm64", "x86_64"], False)):
            with self.subTest(arches=arches, valid=valid, size=len(data)):
                fixture.put(root / "Contents/MacOS/Cavetto", data, 0o755)
                for inspect in (
                    lambda: verify_package.verify_desktop_dir(root, "macos", arches),
                    lambda: verify_macos_package.verify(root, "app", arches),
                ):
                    if valid:
                        self.assertEqual(inspect()["platform"], "macos")
                    else:
                        with self.assertRaisesRegex(ValueError, "macOS build version"):
                            inspect()
