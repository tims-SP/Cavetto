import hashlib
import json
import os
from pathlib import Path
import tempfile
import tomllib
import unittest
from unittest.mock import patch

from tools.e2e import ios_spidermonkey as ios


class IosSpiderMonkeyBuildTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_locked_version_and_source_digest(self):
        lock = tomllib.loads((Path(__file__).resolve().parents[2] / "Cargo.lock").read_text())
        source, = [p for p in lock["package"] if p["name"] == "mozjs_sys"]
        self.assertEqual(ios.CRATE, f'mozjs_sys-{source["version"]}')
        self.assertEqual(ios.SHA256, source["checksum"])

    def test_reject_bad_cache_before_extracting(self):
        cache = self.root / "registry/cache/local"
        cache.mkdir(parents=True)
        (cache / f"{ios.CRATE}.crate").write_bytes(b"corrupt")
        with patch.dict(os.environ, CARGO_HOME=str(self.root)), patch("subprocess.check_call") as fetch:
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                ios.prepare(self.root)
            fetch.assert_not_called()
        self.assertFalse((self.root / ios.CRATE).exists())

    def test_patch_excludes_host_and_jit_without_changing_unknown_versions(self):
        source = self.root / "mozjs/js/moz.configure"
        source.parent.mkdir(parents=True)
        source.write_text('@depends(target)\ndef has_apple_fast_wx(target):\n    return target.kernel == "Darwin"')
        build = self.root / "build.rs"
        build.write_text("let mut cmd = Command::new(&make);")
        bindings = self.root / "src/lib.rs"
        bindings.parent.mkdir()
        generated = (bindings, bindings.with_name("glue.rs"))
        for module in generated:
            module.write_text("#![allow(unnecessary_transmutes)]")
        ios.patch_source(self.root)
        for module in generated:
            self.assertIn("unpredictable_function_pointer_comparisons", module.read_text())
        self.assertIn("if not jit_enabled:\n        return False", source.read_text())
        self.assertIn('cmd.env_remove("IPHONEOS_DEPLOYMENT_TARGET")', build.read_text())
        with self.assertRaisesRegex(ValueError, "Unexpected"):
            ios.patch_source(self.root)

    def test_deployment_flags_and_host_are_separate(self):
        original = {"SDKROOT":"/old/path", "CAVETTO_DEV_FEED_XML":"foo.xml"}
        with patch("subprocess.check_output", return_value="/Applications/Xcode.app/Contents/Developer\n"):
            env = ios.target_environment(original, "aarch64-apple-ios")
        self.assertNotIn("SDKROOT", env)
        self.assertEqual(original["SDKROOT"], "/old/path")
        self.assertEqual(env["CAVETTO_DEV_FEED_XML"], "foo.xml")
        self.assertEqual(env["MOZJS_FROM_SOURCE"], "1")
        self.assertEqual(env["TARGET_CC"], "clang")
        self.assertIn("macosx", env["HOST_CXXFLAGS"])
        self.assertIn("ios", env["TARGET_CXXFLAGS"])

    @patch.dict(os.environ, {"SDKROOT": "/old/sdk"}, clear=True)
    @patch("subprocess.check_output", return_value="/mock/Xcode")
    def test_legacy_environment_survives_explicit_simulator_build(self, xcode):
        # The Node compatibility workflow still calls this with os.environ alone.
        legacy = ios.target_environment(os.environ)
        simulator = ios.target_environment(os.environ, "aarch64-apple-ios-sim")
        for key in ("TARGET_CFLAGS", "TARGET_CXXFLAGS"):
            self.assertEqual(legacy[key], f"-mios-version-min={ios.MIN_IOS}")
            self.assertEqual(simulator[key], f"-mios-simulator-version-min={ios.MIN_IOS}")
        self.assertEqual(ios.target_environment(os.environ), legacy)
        self.assertNotIn("SDKROOT", legacy)
        self.assertEqual(dict(os.environ), {"SDKROOT": "/old/sdk"})
        xcode.assert_called_with(["xcode-select", "-p"], text=True)
        with self.assertRaisesRegex(ValueError, "Unsupported"):
            ios.target_environment(os.environ, "")

    def test_deployment_flags_follow_each_target_in_the_same_build(self):
        original = {"SDKROOT": "/old/path"}
        with patch("subprocess.check_output", return_value="/Applications/Xcode.app/Contents/Developer\n"):
            for target, flag in (("aarch64-apple-ios", "-mios-version-min"),
                                 ("aarch64-apple-ios-sim", "-mios-simulator-version-min"),
                                 ("x86_64-apple-ios", "-mios-simulator-version-min")):
                with self.subTest(target=target):
                    env = ios.target_environment(original, target)
                    for key in ("TARGET_CFLAGS", "TARGET_CXXFLAGS"):
                        self.assertEqual(env[key], f"{flag}={ios.MIN_IOS}")
                    self.assertEqual(env["HOST_CFLAGS"], env["HOST_CXXFLAGS"])
                    self.assertIn("macosx", env["HOST_CXXFLAGS"])
                    self.assertEqual(env["IPHONEOS_DEPLOYMENT_TARGET"], ios.MIN_IOS)
            self.assertNotIn("TARGET_CFLAGS", original)
            with self.assertRaisesRegex(ValueError, "Unsupported"):
                ios.target_environment(original, "aarch64-apple-darwin")

    def test_record_only_jitless_expected_platform(self):
        header = self.root / "build/js/src/js-confdefs.h"
        header.parent.mkdir(parents=True)
        binary = self.root / "app"
        binary.write_bytes(b"test fixture")
        report = self.root / "build.json"
        target = "aarch64-apple-ios-sim"
        header.write_text("#define JS_CODEGEN_NONE 1\n#define JS_USE_APPLE_FAST_WX 1\n")
        with self.assertRaisesRegex(RuntimeError, "compiler configuration"):
            ios.verify_build(binary, self.root, target, report)
        header.write_text("#define JS_CODEGEN_NONE 1\n")
        with patch("subprocess.check_output", return_value="    platform IOS\n"):
            with self.assertRaisesRegex(RuntimeError, "platform"):
                ios.verify_build(binary, self.root, target, report)
        self.assertFalse(report.exists())
        with patch("subprocess.check_output", return_value="    platform IOSSIMULATOR\n"):
            ios.verify_build(binary, self.root, target, report)
        with patch("subprocess.check_output", return_value="    platform IOSSIMULATOR\n"):
            ios.verify_build(binary, self.root, "x86_64-apple-ios", report)
            with self.assertRaisesRegex(RuntimeError, "platform"):
                ios.verify_build(binary, self.root, "aarch64-apple-ios", report)
        data = json.loads(report.read_bytes())
        self.assertEqual(data["platform"], "IOSSIMULATOR")
        self.assertEqual(data["executable_sha256_before_packaging"], hashlib.sha256(binary.read_bytes()).hexdigest())
