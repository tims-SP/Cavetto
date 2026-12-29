"""Host-side iOS package tests. Fixtures do not execute iOS code."""
import hashlib
import json
from pathlib import Path
import plistlib
import struct
import subprocess
import sys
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
            script.write_text(f'void "{role}";')
            script.with_suffix(".js.manifest.json").write_text(json.dumps({
                "framework": role, "artifact_format": "source_js", "build_profile": "release",
                "artifact_id": role + ":release",
                "artifact_digest": hashlib.sha256(script.read_bytes()).hexdigest(),
            }))
        self.assets = product.release_inputs(self.root)
        self.exe = self.root / "Cavetto"
        self.exe.write_bytes(self.image())
        self.exe.chmod(0o755)

    def image(self, platform=2, cpu=0x0100000C, omit=None, library=None, minimum=16):
        commands = struct.pack("<6I", 0x32, 24, platform, minimum << 16, 18 << 16, 0)
        if library:
            name = library + bytes(8 - len(library) % 8)
            commands += struct.pack("<6I", 0xC, 24 + len(name), 24, 0, 0, 0) + name
        header = struct.pack("<8I", 0xFEEDFACF, cpu, 0, 2, 1 + bool(library), len(commands), 0, 0)
        return header + commands + b"".join(p.read_bytes() for p in self.assets if p.name != omit)

    def archive(self, image, *, device=True, entry="Cavetto", extra=None, delegate=None, metadata=None):
        app = "Payload/Cavetto.app/" if device else "Cavetto.app/"
        product.ios_bundle.write_plist(self.root, "Cavetto", product.BUNDLE_ID,
                                       "Cavetto", "Cavetto", device=device)
        info = plistlib.loads((self.root / "Info.plist").read_bytes())
        if metadata is not None:
            info.update(metadata)
        if delegate:
            configs = info["UIApplicationSceneManifest"]["UISceneConfigurations"]
            configs["UIWindowSceneSessionRoleApplication"][0]["UISceneDelegateClassName"] = delegate
        self.exe.write_bytes(image)
        path = self.root / ("sample.ipa" if device else "sample.zip")
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            archive.writestr(app + "Info.plist", plistlib.dumps(info))
            archive.write(self.exe, app + entry)
            if extra:
                archive.writestr(app + extra, b"data")
        return path

    def test_verify_archive_cli_minimal_and_missing_deck_with_manifest(self):
        for missing in (None, "shell-deck.js"):
            with self.subTest(missing=missing):
                path = self.archive(self.image(omit=missing, library=b"/usr/lib/libSystem.B.dylib"))
                result = subprocess.run([sys.executable, "-B", str(product.__file__), "ios-arm64-device",
                                         "--verify-archive", path.name, "--assets-root", "."],
                                        cwd=self.root, capture_output=True, text=True)
                self.assertEqual(result.returncode, int(bool(missing)), result.stderr)
                if missing:
                    self.assertIn("CAVETTO_IOS_ARCHIVE_REJECTED:Missing embedded iOS asset: shell-deck.js",
                                  result.stderr)
                    self.assertNotIn("VERIFIED", result.stdout)
                else:
                    self.assertIn("CAVETTO_IOS_ARCHIVE_VERIFIED:ios-arm64-device", result.stdout)

    def test_archive_checks_explicit_icon_file(self):
        target = product.TARGETS["ios-arm64-device"]
        icon = {"CFBundleIconFiles": ["AppIcon60x60.png"]}
        path = self.archive(self.image(), metadata={"CFBundleIcons": {"CFBundlePrimaryIcon": icon}})
        with self.assertRaisesRegex(ValueError, "Missing iOS icon resource: AppIcon60x60.png"):
            product.verify_product_archive(path, target, self.assets)
        product.verify_product_archive(self.archive(self.image()), target, self.assets)

    def test_explicit_icon_file_resolves_scaled_root_member(self):
        info = {"CFBundleIcons~ipad": {"CFBundlePrimaryIcon": {"CFBundleIconFiles": ["AppIcon"]}}}
        product.check_icon_files(info, {"AppIcon@2x~ipad.png"})
        with self.assertRaisesRegex(ValueError, "Missing iOS icon resource"):
            product.check_icon_files(info, {"AppIcon@2x~iphone.png", "Resources/AppIcon.png"})
        with self.assertRaisesRegex(ValueError, "Missing iOS icon resource"):
            product.check_icon_files({"CFBundleIconFiles": ["AppIcon.png"]}, {"AppIcon@2x.png"})
        with self.assertRaisesRegex(ValueError, "Invalid iOS icon filename"):
            product.check_icon_files({"CFBundleIconFiles": ["../AppIcon.png"]}, {"../AppIcon.png"})
        product.check_icon_files({"CFBundleIcons": {"CFBundlePrimaryIcon": {"CFBundleIconName": "AppIcon"}}}, set())

    def test_archive_rejects_mismatched_shell_inputs(self):
        manifest = self.dist / "shell.js.manifest.json"
        shell = json.loads(manifest.read_bytes())
        shell["modules"] = [{"module_id": "apps/foundation/shell-deck.tsx"}]
        wrong = json.dumps(shell)
        shell["modules"].append({"module_id": "apps/foundation/shell.tsx"})
        valid = json.dumps(shell)
        duplicate = '{"artifact_id":"shell-deck:release",' + valid[1:]
        for data, error in ((wrong, "Missing iOS entry module: apps/foundation/shell.tsx"),
                            (duplicate, "Duplicate iOS manifest field"), (valid, None)):
            with self.subTest(error=error):
                manifest.write_text(data)
                # Embed the same manifest as the reference, isolating input validation.
                path = self.archive(self.image())
                result = subprocess.run([sys.executable, "-B", str(product.__file__), "ios-arm64-device",
                                         "--verify-archive", path.name, "--assets-root", "."],
                                        cwd=self.root, capture_output=True, text=True)
                self.assertEqual(result.returncode, int(error is not None), result.stderr)
                if error:
                    self.assertIn("CAVETTO_IOS_ARCHIVE_REJECTED:" + error, result.stderr)
                    self.assertNotIn("VERIFIED", result.stdout)
                else:
                    self.assertIn("CAVETTO_IOS_ARCHIVE_VERIFIED", result.stdout)

    def test_release_inputs_bind_the_manifest_seen_by_the_ios_loader(self):
        verify = product.verified_bundle
        manifest = self.dist / "shell.js.manifest.json"

        def replaced(script, **checks):
            # A byte change matters even if the two parsed objects compare equal.
            manifest.write_bytes(manifest.read_bytes() + b"\n")
            return verify(script, **checks)

        with patch.object(product, "verified_bundle", replaced):
            with self.assertRaisesRegex(ValueError, "Changed bundle manifest"):
                product.release_inputs(self.root)

    def test_release_inputs_reject_redirected_dist(self):
        other = self.dist.rename(self.root / "other")
        try:
            self.dist.symlink_to(other, target_is_directory=True)
        except (OSError, NotImplementedError) as error:
            self.skipTest(f"Directory symlinks unavailable: {error}")
        with self.assertRaisesRegex(ValueError, "real iOS dist directory"):
            product.release_inputs(self.root)

    def test_archive_matches_platform_cpu_and_minimum(self):
        self.assertEqual(product.ios_bundle.MIN_IOS, ios.MIN_IOS)
        for cpu, target in ((0x0100000C, "ios-arm64-sim"), (0x01000007, "ios-x86_64-sim")):
            path = self.archive(self.image(platform=7, cpu=cpu), device=False)
            product.verify_product_archive(path, product.TARGETS[target], self.assets)
        device = product.TARGETS["ios-arm64-device"]
        for image, reason in ((self.image(platform=7), "build target"),
                              (self.image(cpu=0x01000007), "architecture"),
                              (self.image(minimum=17), "minimum OS"),
                              (self.image()[:36] + bytes(4) + self.image()[40:], "command length"),
                              (self.image() + b"CAVETTO_DEV_HOST_READY:", "Development control"),
                              (self.image(library=b"@executable_path/Frameworks/Required.dylib"), "library")):
            with self.subTest(reason=reason), self.assertRaisesRegex(ValueError, reason):
                product.verify_product_archive(self.archive(image), device, self.assets)

    def test_archive_requires_unambiguous_executable_and_scene(self):
        target = product.TARGETS["ios-arm64-device"]
        for options in (dict(entry="other/Cavetto"), dict(delegate="OtherDelegate"),
                        dict(device=False), dict(extra="../other"), dict(extra="Cavetto/child")):
            with self.subTest(options=options), self.assertRaises(ValueError):
                product.verify_product_archive(self.archive(self.image(), **options), target, self.assets)
        self.exe.chmod(0o644)
        with self.assertRaisesRegex(ValueError, "not executable"):
            product.verify_product_archive(self.archive(self.image()), target, self.assets)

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
        self.exe.write_bytes(self.image(platform=7))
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
