import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

REPO_ROOT = Path(__file__).resolve().parents[2]
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from tools import build_matrix, host_toolchain


class TestMatrixPlan(unittest.TestCase):
    def setUp(self):
        self.matrix = build_matrix.load_matrix()
        self.targets = {target["id"]: target for target in self.matrix["targets"]}

    def plan_for(self, host):
        return {plan.identifier: plan for plan in build_matrix.plan_targets(self.matrix, host)}

    def test_matrix_is_the_single_source_of_supported_targets(self):
        self.assertEqual(self.matrix["schema"], "cavetto-runtime-matrix-spec/v2")
        self.assertIn("android-arm64-v8a", self.targets)
        self.assertIn("windows-arm64", self.targets)
        self.assertTrue(self.matrix["android_ndk_version"])

    def test_unsupported_targets_keep_their_recorded_reason(self):
        plan = self.plan_for(host_toolchain.Host("linux", "x86_64"))
        self.assertEqual(plan["windows-arm64"].status, "unsupported")
        self.assertIn("SpiderMonkey", plan["windows-arm64"].reason)
        self.assertEqual(plan["android-armeabi-v7a"].status, "unsupported")

    def test_android_targets_cross_build_from_every_host_family(self):
        for os_name in ("linux", "macos", "windows"):
            plan = self.plan_for(host_toolchain.Host(os_name, "x86_64"))
            self.assertEqual(plan["android-arm64-v8a"].status, "buildable-here")
            self.assertEqual(plan["android-x86_64"].status, "buildable-here")

    def test_desktop_targets_require_their_own_host_family(self):
        linux = self.plan_for(host_toolchain.Host("linux", "x86_64"))
        self.assertEqual(linux["windows-x86_64"].status, "needs-other-host")
        self.assertEqual(linux["macos-arm64"].status, "needs-other-host")
        self.assertEqual(linux["ios-arm64-sim"].status, "needs-other-host")
        self.assertEqual(linux["linux-x86_64"].status, "buildable-here")

        macos = self.plan_for(host_toolchain.Host("macos", "aarch64"))
        self.assertEqual(macos["macos-arm64"].status, "buildable-here")
        self.assertEqual(macos["ios-arm64-sim"].status, "buildable-here")
        self.assertEqual(macos["windows-x86_64"].status, "needs-other-host")

        windows = self.plan_for(host_toolchain.Host("windows", "x86_64"))
        self.assertEqual(windows["windows-x86_64"].status, "buildable-here")
        self.assertEqual(windows["linux-x86_64"].status, "needs-other-host")

    def test_ios_targets_are_built_on_macos_hosts(self):
        self.assertEqual(build_matrix.required_host_family(self.targets["ios-arm64-sim"]), "macos")
        self.assertEqual(build_matrix.required_host_family(self.targets["ios-arm64-device"]), "macos")

    def test_plan_reports_the_rust_target_for_each_entry(self):
        plan = self.plan_for(host_toolchain.Host("linux", "aarch64"))
        self.assertEqual(plan["android-arm64-v8a"].rust_target, "aarch64-linux-android")
        self.assertEqual(plan["android-x86_64"].rust_target, "x86_64-linux-android")

    def test_android_plan_lists_the_driver_command(self):
        plan = self.plan_for(host_toolchain.Host("linux", "aarch64"))
        self.assertTrue(plan["android-arm64-v8a"].commands)
        self.assertIn("tools/build_matrix.py android", plan["android-arm64-v8a"].commands[0])


class TestHostStrategy(unittest.TestCase):
    def test_x86_64_hosts_run_the_sdk_tools_natively(self):
        for os_name in ("linux", "macos", "windows"):
            strategy = host_toolchain.strategy_for(host_toolchain.Host(os_name, "x86_64"))
            self.assertTrue(strategy.runs_sdk_tools)
            self.assertEqual(strategy.fidelity, "exact")

    def test_apple_silicon_and_windows_arm_keep_the_ndk_authoritative(self):
        rosetta = host_toolchain.strategy_for(host_toolchain.Host("macos", "aarch64"))
        self.assertTrue(rosetta.runs_sdk_tools)
        self.assertEqual(rosetta.fidelity, "exact")
        emulation = host_toolchain.strategy_for(host_toolchain.Host("windows", "aarch64"))
        self.assertTrue(emulation.runs_sdk_tools)
        self.assertEqual(emulation.fidelity, "exact")

    def test_linux_aarch64_without_binfmt_substitutes_the_compiler(self):
        with patch.object(host_toolchain, "binfmt_misc_available", return_value=False):
            strategy = host_toolchain.strategy_for(host_toolchain.Host("linux", "aarch64"))
        self.assertFalse(strategy.runs_sdk_tools)
        self.assertEqual(strategy.fidelity, "compiler-substitute")
        self.assertIn("host-clang", strategy.requires)

    def test_linux_aarch64_with_binfmt_keeps_the_ndk_authoritative(self):
        with patch.object(host_toolchain, "binfmt_misc_available", return_value=True):
            strategy = host_toolchain.strategy_for(host_toolchain.Host("linux", "aarch64"))
        self.assertTrue(strategy.runs_sdk_tools)
        self.assertEqual(strategy.fidelity, "exact")

    def test_detect_host_reports_a_known_family(self):
        host = host_toolchain.detect_host()
        self.assertIn(host.os, ("linux", "macos", "windows"))
        self.assertIn(host.arch, ("x86_64", "aarch64"))
        self.assertTrue(host.label)

    def test_detect_host_normalizes_platform_machine_names(self):
        with patch.object(host_toolchain.platform, "system", return_value="Windows"), \
                patch.object(host_toolchain.platform, "machine", return_value="AMD64"):
            host = host_toolchain.detect_host()
        self.assertEqual(host.os, "windows")
        self.assertEqual(host.arch, "x86_64")

        with patch.object(host_toolchain.platform, "system", return_value="Darwin"), \
                patch.object(host_toolchain.platform, "machine", return_value="arm64"):
            host = host_toolchain.detect_host()
        self.assertEqual(host.os, "macos")
        self.assertEqual(host.arch, "aarch64")

    def test_windows_arm_uses_the_builtin_emulation(self):
        strategy = host_toolchain.strategy_for(host_toolchain.Host("windows", "aarch64"))
        self.assertTrue(strategy.runs_sdk_tools)
        self.assertEqual(strategy.fidelity, "exact")
        self.assertIn("Windows on ARM", strategy.notes)

    def test_clang_driver_names_are_recognised(self):
        for name in ("clang", "clang++", "clang-21", "clang++-18"):
            self.assertTrue(host_toolchain.is_clang_driver(name), name)
        for name in ("clang-format", "clang-tidy", "aarch64-linux-android31-clang"):
            self.assertFalse(host_toolchain.is_clang_driver(name), name)

    def test_qemu_sysroot_honours_the_environment_override(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "lib64").mkdir()
            (root / "lib64" / "ld-linux-x86-64.so.2").write_bytes(b"")
            with patch.dict(
                "os.environ", {"CAVETTO_X86_64_SYSROOT": str(root)}, clear=False
            ), patch.object(host_toolchain, "QEMU_SYSROOT_CANDIDATES", ()):
                self.assertEqual(host_toolchain.find_qemu_sysroot(), root)


class TestAbiMapping(unittest.TestCase):
    def test_android_abis_map_to_rust_targets(self):
        self.assertEqual(
            build_matrix.rust_targets_for(["arm64-v8a", "x86_64"]),
            ["aarch64-linux-android", "x86_64-linux-android"],
        )
        self.assertEqual(build_matrix.rust_targets_for(["armeabi-v7a"]), ["armv7-linux-androideabi"])
        self.assertEqual(build_matrix.rust_targets_for([]), [])


class TestToolchainReport(unittest.TestCase):
    def test_report_lists_the_android_prerequisites(self):
        matrix = build_matrix.load_matrix()
        report = build_matrix.toolchain_report(matrix, host_toolchain.Host("linux", "x86_64"))
        names = [name for name, _, _ in report]
        self.assertIn(f"Android NDK {matrix['android_ndk_version']}", names)
        self.assertIn("cargo-ndk", names)
        self.assertIn("Gradle 8.9+", names)
        self.assertIn(f"Rust {build_matrix.RUST_TOOLCHAIN}", names)

    def test_rust_toolchain_matches_the_workflows(self):
        workflows = list((REPO_ROOT / ".github" / "workflows").glob("*.yml"))
        versions = set()
        for workflow in workflows:
            for line in workflow.read_text(encoding="utf-8").splitlines():
                if "toolchain:" in line:
                    versions.add(line.split("toolchain:")[1].strip().strip("'\""))
        self.assertEqual(versions, {build_matrix.RUST_TOOLCHAIN})


if __name__ == "__main__":
    unittest.main()
