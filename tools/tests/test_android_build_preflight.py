"""Offline checks for the Android build prerequisite and output diagnostics."""
from contextlib import redirect_stderr, redirect_stdout
from importlib import import_module
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


E2E = Path(__file__).resolve().parents[1] / "e2e"
with patch.object(sys, "path", [str(E2E), *sys.path]):
    driver = import_module("run-android-e2e")
    build = import_module("android_build")


class MobileShellBoundsTests(unittest.TestCase):
    def test_content_origin_is_not_the_window_origin(self):
        with patch.object(sys, "path", [str(E2E), *sys.path]):
            within = import_module("run-foundation-cli").within_axis
        button = {"y": 796.57, "height": 40}
        self.assertTrue(within(button, "y", 48.76, 795.81))
        self.assertFalse(within(button, "y", 0, 795.81))
        self.assertFalse(within(dict(button, y=48), "y", 48.76, 795.81))
        self.assertFalse(within(dict(button, y=805), "y", 48.76, 795.81))
        self.assertTrue(within({"x": 10, "width": 20}, "x", 10, 20))
        self.assertFalse(within({"x": 9, "width": 20}, "x", 10, 20, 1))


class AndroidEffectFrameTests(unittest.TestCase):
    def test_only_new_complete_effect_frame_qualifies(self):
        frame = dict(backend="rune", generation=1, revision=3, drawn_frames=4,
                     drawn_content_blur_nodes=1, drawn_backdrop_blur_nodes=1,
                     drawn_group_opacity_nodes=3,
                     render_path=dict(renderer="gpu", omitted_content_blurs=0, cpu_content_blurs=0))
        previous = dict(frame, drawn_frames=3)
        for bad in (previous, dict(frame, revision=2), dict(frame, generation=2),
                    dict(frame, drawn_content_blur_nodes=0), dict(frame, drawn_backdrop_blur_nodes=0),
                    dict(frame, drawn_group_opacity_nodes=0)):
            with self.subTest(bad=bad), self.assertRaises(AssertionError):
                driver.wait_effect_frame(lambda: bad, previous, 1, 0)
        samples = iter([previous, frame])
        self.assertEqual(driver.wait_effect_frame(lambda: next(samples), previous, 2, 0), frame)


class AndroidBuildPreflightTests(unittest.TestCase):
    def setUp(self):
        host = patch.object(build.platform, "system", return_value="Linux")
        self.addCleanup(host.stop)
        host.start()
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        original = Path.cwd()
        os.chdir(self.root)
        self.addCleanup(os.chdir, original)
        self.project = self.root / "platforms/mobile/cavetto-dev-host"
        self.sentinel = self.project / "app/src/main/jniLibs/sentinel.so"
        self.sentinel.parent.mkdir(parents=True)
        self.sentinel.write_bytes(b"previous input")
        self.sdk = self.root / "Android SDK"
        self.ndk = self.sdk / "ndk" / build.NDK_VERSION
        self.metadata = self.ndk / "source.properties"
        self.write(self.metadata, f"Pkg.Revision = {build.NDK_VERSION}")
        self.sdk_jar = self.sdk / "platforms/android-35/android.jar"
        self.write(self.sdk_jar)
        self.libcxx = {}
        for abi, triple in build.TARGETS.items():
            llvm = self.ndk / "toolchains/llvm/prebuilt/linux-x86_64"
            compiler = llvm / "bin" / f"{triple}31-clang"
            self.write(compiler)
            compiler.chmod(0o700)
            library = llvm / "sysroot/usr/lib" / triple / "libc++_shared.so"
            self.write(library)
            self.libcxx[abi] = library
        self.std = self.root / "target-std"
        self.write(self.std / "libstd-fixture.rlib")
        self.environment = {"ANDROID_HOME": str(self.sdk), "ANDROID_NDK_HOME": str(self.ndk)}
        self.tools = {name: f"/fixture/{name}" for name in
                      ("cargo", "cargo-ndk", "node", "rustc", "java", "javac", "gradle")}

    def write(self, path, content="fixture"):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)

    def call_driver(self, *args):
        argv = ["runner", "--all", "--package-abis", "arm64-v8a,x86_64", *args]
        with patch.object(sys, "argv", argv):
            return driver.main()

    def assert_prerequisite_error(self, message):
        stderr = io.StringIO()
        with (
            patch.dict(os.environ, self.environment, clear=True),
            patch.object(build.shutil, "which", side_effect=lambda name, **_: self.tools.get(name)),
            patch.object(driver.subprocess, "check_output") as output,
            patch.object(driver.subprocess, "check_call") as call,
            redirect_stderr(stderr),
            self.assertRaises(SystemExit) as error,
        ):
            self.call_driver("--build-only")
        self.assertEqual(error.exception.code, 2)
        self.assertIn("Android build prerequisite: " + message, stderr.getvalue())
        output.assert_not_called()
        call.assert_not_called()
        self.assertEqual(self.sentinel.read_bytes(), b"previous input")
        self.assertFalse((self.root / "results").exists())

    def test_darwin_uses_apple_ndk_even_when_linux_directory_exists(self):
        prebuilt = self.ndk / "toolchains/llvm/prebuilt"
        with patch.object(build.platform, "system", return_value="Darwin"):
            self.assert_prerequisite_error("missing executable API 31 NDK Clang for arm64-v8a")
            (prebuilt / "linux-x86_64").rename(prebuilt / "darwin-x86_64")
            (prebuilt / "linux-x86_64").mkdir()
            self.sdk_jar.unlink()
            self.assert_prerequisite_error("Android SDK Platform 35 android.jar is missing")

    def test_missing_cargo_ndk_fails_before_writes(self):
        del self.tools["cargo-ndk"]
        self.assert_prerequisite_error("missing executable cargo-ndk")

    def test_wrong_ndk_version_fails_before_writes(self):
        self.write(self.metadata, "Pkg.Revision = 27.2.12479018")
        self.assert_prerequisite_error(f"expected Android NDK {build.NDK_VERSION}, found 27.2.12479018")

    def test_sdk_path_without_gradle_configuration_is_not_inferred_from_ndk(self):
        self.environment.pop("ANDROID_HOME")
        self.assert_prerequisite_error("Android SDK location missing")

    def test_missing_sdk_platform_fails_before_writes(self):
        self.sdk_jar.unlink()
        self.assert_prerequisite_error("Android SDK Platform 35 android.jar is missing")

    def test_missing_gradle_fails_before_writes(self):
        del self.tools["gradle"]
        self.assert_prerequisite_error("missing Gradle and no executable Android gradlew")

    def test_missing_libcxx_identifies_either_abi(self):
        for abi, library in self.libcxx.items():
            with self.subTest(abi=abi):
                library.unlink()
                self.assert_prerequisite_error(f"missing NDK libc++_shared.so for {abi}")
                self.write(library)

    def test_preflight_checks_both_targets_without_starting_the_build(self):
        del self.tools["gradle"]
        wrapper = self.project / "gradlew"
        self.write(wrapper)
        wrapper.chmod(0o700)
        self.environment.pop("ANDROID_HOME")
        self.write(self.project / "local.properties", f"sdk.dir={self.sdk}\n")
        stdout = io.StringIO()
        with (
            patch.dict(os.environ, self.environment, clear=True),
            patch.object(build.shutil, "which", side_effect=lambda name, **_: self.tools.get(name)),
            patch.object(build.subprocess, "check_output", return_value=str(self.std)) as output,
            patch.object(build.subprocess, "run") as run,
            patch.object(driver.subprocess, "check_call") as build_call,
            redirect_stdout(stdout),
        ):
            self.assertEqual(self.call_driver("--preflight-only"), 0)
        self.assertEqual([call.args[0][-1] for call in output.call_args_list],
                         ["aarch64-linux-android", "x86_64-linux-android"])
        run.assert_called_once()
        build_call.assert_not_called()
        self.assertIn("ANDROID_BUILD_PREFLIGHT_OK:arm64-v8a,x86_64", stdout.getvalue())
        self.assertEqual(self.sentinel.read_bytes(), b"previous input")
        self.assertFalse((self.root / "results").exists())

    def test_prebuilt_verification_does_not_need_build_tools(self):
        debug, release = Path("debug.apk"), Path("release.apk")
        self.write(debug)
        self.write(release)
        stdout = io.StringIO()
        with (
            patch.object(driver, "check_local_build", side_effect=AssertionError("unexpected build")),
            patch.object(driver, "native_library", side_effect=lambda _, abi: abi) as inspect,
            patch.object(subprocess, "check_call", side_effect=AssertionError("unexpected command")),
            redirect_stdout(stdout),
        ):
            self.assertEqual(self.call_driver("--build-only", "--apk", str(debug), "--release-apk", str(release)), 0)
        self.assertEqual([call.args for call in inspect.call_args_list], [
            (debug, "arm64-v8a"), (debug, "x86_64"), (release, "arm64-v8a"), (release, "x86_64"),
        ])
        self.assertEqual(stdout.getvalue().count("APK_ABI_VERIFIED"), 2)
        self.assertNotIn("APK_BUILT", stdout.getvalue())
        self.assertFalse(Path("results").exists())

    def test_gradle_success_without_fresh_output_does_not_report_build(self):
        apk = self.project / "app/build/outputs/apk/debug/app-debug.apk"
        tools = build.BuildTools(self.tools["cargo"], self.tools["gradle"], {})
        for stale in (False, True):
            with self.subTest(stale=stale):
                if stale:
                    self.write(apk)
                stdout = io.StringIO()
                with (
                    patch.object(sys, "argv", ["runner", "--build-only"]),
                    patch.object(driver, "check_local_build", return_value=tools),
                    patch.object(driver.subprocess, "check_output", return_value=""),
                    patch.object(driver.subprocess, "check_call") as commands,
                    patch.object(driver, "native_library") as inspect,
                    redirect_stdout(stdout),
                    self.assertRaisesRegex(RuntimeError, "did not refresh" if stale else "did not produce"),
                ):
                    driver.main()
                ndk = commands.call_args_list[0].args[0]
                self.assertEqual(ndk[1], "ndk")
                self.assertIn("--locked", ndk[ndk.index("rustc"):ndk.index("--")])
                inspect.assert_not_called()
                self.assertNotIn("APK_BUILT", stdout.getvalue())
                self.assertFalse(Path("results").exists())

    def test_new_apk_replaces_previous_even_if_payload_is_identical(self):
        apk = self.root / "app.apk"
        self.write(apk)
        previous = {apk: build.apk_state(apk)}
        replacement = apk.with_suffix(".new")
        self.write(replacement)
        replacement.replace(apk)
        build.check_new_apks(previous)
