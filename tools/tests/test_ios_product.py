"""Host-side iOS package tests. Fixtures do not execute iOS code."""
import hashlib
import json
from pathlib import Path
import plistlib
import struct
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from tools import package_ios as product
from tools.e2e import ios_spidermonkey as ios


class ProductInputs(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        feed = self.root / "apps/foundation/welcome.xml"
        feed.parent.mkdir(parents=True)
        feed.write_text("<feed/>")
        self.dist = self.root / "dist"
        self.dist.mkdir()
        for role in product.ROLES:
            script = self.dist / f"{role}.js"
            script.write_text(f"// {role}")
            script.with_suffix(".js.manifest.json").write_text(json.dumps({
                "framework": role, "artifact_format": "source_js", "build_profile": "release",
                "artifact_id": role + ":release",
                "artifact_digest": hashlib.sha256(script.read_bytes()).hexdigest(),
            }))
        self.assets = product.release_inputs(self.root)
        self.exe = self.root / "macho-fixture"
        self.exe.write_bytes(struct.pack("<II", 0xFEEDFACF, 0x0100000C) + bytes(24)
                             + b"".join(path.read_bytes() for path in self.assets))
        self.exe.chmod(0o755)

    def test_release_roles_include_skin_and_reject_debug_or_mutated_bundles(self):
        self.assertEqual(len(self.assets), 19)
        skin = self.dist / "shell-deck.js.manifest.json"
        original = skin.read_text()
        skin.write_text(original.replace("shell-deck:release", "shell-deck:debug"))
        with self.assertRaisesRegex(ValueError, "shell-deck"):
            product.release_inputs(self.root)
        skin.write_text(original)
        (self.dist / "video.js").write_text("changed")
        with self.assertRaisesRegex(ValueError, "digest"):
            product.release_inputs(self.root)

    def test_device_layout_does_not_sign_or_include_development_settings(self):
        with patch("subprocess.run") as signing:
            path = product.package(self.exe, product.TARGETS["ios-arm64-device"], self.root, self.assets)
            signing.assert_not_called()
        self.assertTrue(path.name.endswith("-unsigned.ipa"))
        with zipfile.ZipFile(path) as archive:
            self.assertEqual(set(archive.namelist()),
                             {"Payload/Cavetto.app/Cavetto", "Payload/Cavetto.app/Info.plist"})
            info = plistlib.loads(archive.read("Payload/Cavetto.app/Info.plist"))
            self.assertEqual(info["CFBundleSupportedPlatforms"], ["iPhoneOS"])
            self.assertEqual(info["CFBundleExecutable"], "Cavetto")
            self.assertEqual(info["CFBundleIdentifier"], product.BUNDLE_ID)
            self.assertNotEqual(info["CFBundleIdentifier"], "app.cavetto.devhost")
        with self.assertRaises(FileExistsError):
            product.package(self.exe, product.TARGETS["ios-arm64-device"], self.root, self.assets)

    def test_simulator_layout_signs_ad_hoc_and_checks_signature(self):
        with patch("subprocess.run") as signing:
            path = product.package(self.exe, product.TARGETS["ios-arm64-sim"], self.root, self.assets)
        self.assertEqual(signing.call_args_list[0].args[0][:4], ["codesign", "--force", "--sign", "-"])
        self.assertEqual(signing.call_args_list[1].args[0][:3], ["codesign", "--verify", "--strict"])
        with zipfile.ZipFile(path) as archive:
            info = plistlib.loads(archive.read("Cavetto.app/Info.plist"))
            self.assertEqual(info["CFBundleSupportedPlatforms"], ["iPhoneSimulator"])

    def test_reject_unexpected_architecture_debug_and_missing_release_inputs(self):
        with self.assertRaisesRegex(ValueError, "architecture"):
            product.verify_payload(self.exe, "x86_64", self.assets)
        original = self.exe.read_bytes()
        self.exe.write_bytes(original + b"CAVETTO_DEV_HOST_READY:")
        with self.assertRaisesRegex(ValueError, "Development control"):
            product.verify_payload(self.exe, "arm64", self.assets)
        self.exe.write_bytes(original[:-1])
        with self.assertRaisesRegex(ValueError, "video.js.manifest"):
            product.verify_payload(self.exe, "arm64", self.assets)

    def test_product_checks_actual_cargo_features_before_packaging(self):
        target = "aarch64-apple-ios-sim"
        library = {"reason": "build-script-executed", "package_id": "mozjs_sys", "out_dir": str(self.root)}
        binary = {"reason": "compiler-artifact", "target": {"name": "cavetto-dev-host-ios"},
                  "features": ["bundled-desktop"], "executable": str(self.exe)}
        with patch("subprocess.check_output") as build, patch.object(ios, "verify_build") as verify:
            build.return_value = json.dumps(library) + "\n" + json.dumps(binary)
            self.assertEqual(ios.build_executable(target, "paths=[]", {}, self.root, "release",
                                                  product=True), self.exe)
            cmd = build.call_args.args[0]
            self.assertIn("--no-default-features", cmd)
            self.assertIn("--locked", cmd)
            self.assertIn("--release", cmd)
            verify.assert_called_once_with(self.exe, self.root, target, self.root / f"{target}-build.json")
            for features in ([], ["bundled-desktop", "control-server"], ["bundled-desktop", "devtools"]):
                binary["features"] = features
                build.return_value = json.dumps(library) + "\n" + json.dumps(binary)
                with self.assertRaisesRegex(RuntimeError, "product features"):
                    ios.build_executable(target, "paths=[]", {}, self.root, "release", product=True)
            with self.assertRaisesRegex(ValueError, "release build"):
                ios.build_executable(target, "paths=[]", {}, self.root, "debug", product=True)
