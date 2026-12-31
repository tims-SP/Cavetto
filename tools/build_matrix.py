#!/usr/bin/env python3
"""Plan and run Cavetto builds across hosts and targets.

The target list lives in `tools/matrix_spec.json`; this driver turns it into a
concrete plan for the current machine and knows how to build the Android
packages from any supported host. Platform packaging itself stays with the
existing tools (`tools/linux_desktop.py`, `tools/desktop_release.py`,
`tools/package_ios.py`, `tools/package_web.py` and the Android Gradle project).

    python3 tools/build_matrix.py plan
    python3 tools/build_matrix.py toolchain --check
    python3 tools/build_matrix.py android --abi arm64-v8a --profile release
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from tools import host_toolchain  # noqa: E402
from tools.host_toolchain import Host  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[1]
MATRIX_SPEC = REPO_ROOT / "tools" / "matrix_spec.json"
ANDROID_E2E = REPO_ROOT / "tools" / "e2e" / "run-android-e2e.py"
ANDROID_PROJECT = REPO_ROOT / "platforms" / "mobile" / "cavetto-dev-host"
RUST_TOOLCHAIN = "1.100.1"
"""Rust toolchain used by every CI job; kept in sync with the workflows."""

GRADLE_MIN_VERSION = (8, 9)
"""Minimum Gradle version accepted by the Android Gradle Plugin in this repo."""

HOST_FAMILIES = {
    "linux": "linux",
    "windows": "windows",
    "macos": "macos",
    "ios": "macos",
    "android": "any",
    "web": "any",
}


@dataclass
class TargetPlan:
    """Buildability of one matrix target on the current host."""

    identifier: str
    os: str
    arch: str
    rust_target: str
    support_status: str
    status: str
    reason: str
    execution_env: str
    unsupported_reason: str = ""
    commands: list[str] = field(default_factory=list)

    @property
    def buildable(self) -> bool:
        return self.status == "buildable-here"


def load_matrix() -> dict:
    """Read the target matrix, the single source of truth for supported targets."""
    matrix = json.loads(MATRIX_SPEC.read_text(encoding="utf-8"))
    if matrix.get("schema") != "cavetto-runtime-matrix-spec/v2":
        raise RuntimeError(f"Unsupported matrix schema: {matrix.get('schema')}")
    return matrix


def required_host_family(target: dict) -> str:
    """Return the host family that builds this target natively."""
    declared = HOST_FAMILIES.get(target.get("os", ""), "unknown")
    if declared != "any":
        return declared
    # Android and Web are cross-built from any supported host.
    return "any"


def plan_targets(matrix: dict, host: Host) -> list[TargetPlan]:
    """Decide, for every matrix target, whether this host can build it."""
    plans: list[TargetPlan] = []
    for target in matrix["targets"]:
        family = required_host_family(target)
        unsupported_reason = target.get("unsupported_reason", "")
        if target.get("support_status") == "unsupported":
            status = "unsupported"
            reason = unsupported_reason or "该目标在矩阵中标记为不支持。"
        elif family == "any":
            status = "buildable-here"
            reason = "可由当前宿主交叉构建。"
        elif family == host.os:
            status = "buildable-here"
            reason = f"宿主系统匹配（{host.label}）。"
        else:
            status = "needs-other-host"
            reason = f"需要 {family} 宿主；CI 参考环境 {target.get('execution_env', '未登记')}。"

        commands: list[str] = []
        if target.get("os") == "android" and status == "buildable-here":
            commands.append(
                "python3 tools/build_matrix.py android "
                f"--abi {target['arch']} --profile release"
            )
        elif status == "buildable-here":
            commands.append(
                f"rustup target add {target['rust_target']}  # {target['execution_env']}"
            )

        plans.append(
            TargetPlan(
                identifier=target["id"],
                os=target.get("os", ""),
                arch=target.get("arch", ""),
                rust_target=target["rust_target"],
                support_status=target.get("support_status", ""),
                status=status,
                reason=reason,
                execution_env=target.get("execution_env", ""),
                unsupported_reason=unsupported_reason,
                commands=commands,
            )
        )
    return plans


def format_plan(plans: list[TargetPlan], host: Host, strategy: host_toolchain.ExecutionStrategy) -> str:
    """Render the plan as an aligned, human readable table."""
    lines = [
        f"宿主：{host.label}（{host.release}）",
        f"Android SDK 工具执行方式：{strategy.name}（保真度 {strategy.fidelity}）",
        f"说明：{strategy.notes}",
        "",
        f"{'目标':<24}{'状态':<20}{'rust target':<32}说明",
        "-" * 120,
    ]
    for plan in plans:
        lines.append(
            f"{plan.identifier:<24}{plan.status:<20}{plan.rust_target:<32}{plan.reason}"
        )
    return "\n".join(lines)


def android_gradle_plugin_version() -> str:
    """Read the Android Gradle Plugin version from the mobile host project."""
    text = (ANDROID_PROJECT / "build.gradle.kts").read_text(encoding="utf-8")
    match = re.search(r'com\.android\.application"\)\s*version\s*"([^"]+)"', text)
    if not match:
        raise RuntimeError(f"cannot read the Android Gradle Plugin version from {ANDROID_PROJECT}")
    return match.group(1)


def find_sdk_root() -> Path | None:
    """Locate the Android SDK installation."""
    for variable in ("ANDROID_SDK_ROOT", "ANDROID_HOME", "CAVETTO_ANDROID_SDK"):
        value = os.environ.get(variable)
        if value and Path(value).is_dir():
            return Path(value)
    for candidate in (Path.home() / "Android" / "Sdk", Path("/opt/android-sdk")):
        if candidate.is_dir():
            return candidate
    return None


def find_ndk(sdk_root: Path, version: str) -> Path | None:
    """Locate the pinned NDK inside the SDK."""
    ndk = sdk_root / "ndk" / version
    return ndk if ndk.is_dir() else None


ANDROID_ABI_RUST_TARGETS = {
    "arm64-v8a": "aarch64-linux-android",
    "x86_64": "x86_64-linux-android",
    "armeabi-v7a": "armv7-linux-androideabi",
}
"""Android ABI to Rust target mapping used by the cross build."""


def rust_targets_for(abis: list[str]) -> list[str]:
    """Map Android ABIs to the Rust targets that build them."""
    return [ANDROID_ABI_RUST_TARGETS[abi] for abi in abis if abi in ANDROID_ABI_RUST_TARGETS]


def gradle_version(executable: str) -> tuple[int, int] | None:
    """Return the major/minor version of a Gradle launcher."""
    try:
        result = subprocess.run(
            [executable, "-v"], capture_output=True, text=True, timeout=180
        )
    except (OSError, subprocess.SubprocessError):
        return None
    for line in result.stdout.splitlines():
        stripped = line.strip()
        if stripped.startswith("Gradle "):
            parts = stripped.split()[1].split(".")
            try:
                return int(parts[0]), int(parts[1])
            except (IndexError, ValueError):
                return None
    return None


def gradle_executable() -> str | None:
    """Locate a Gradle launcher new enough for the project's Android plugin."""
    candidates = [shutil.which("gradle")]
    candidates += sorted(str(path) for path in Path("/opt").glob("gradle-*/bin/gradle"))
    candidates += sorted(
        str(path) for path in (Path.home() / ".gradle").glob("gradle-*/bin/gradle")
    )
    fallback: str | None = None
    for candidate in candidates:
        if not candidate or not Path(candidate).is_file():
            continue
        version = gradle_version(candidate)
        if version is None:
            continue
        if version >= GRADLE_MIN_VERSION:
            return candidate
        fallback = fallback or candidate
    return fallback


def toolchain_report(matrix: dict, host: Host) -> list[tuple[str, bool, str]]:
    """Report whether the prerequisites for this host are in place."""
    report: list[tuple[str, bool, str]] = []

    rustc = shutil.which("rustc")
    version = ""
    if rustc:
        result = subprocess.run([rustc, "-V"], capture_output=True, text=True)
        version = result.stdout.split()[1] if result.stdout else ""
    report.append(
        (
            f"Rust {RUST_TOOLCHAIN}",
            bool(rustc) and version.startswith(RUST_TOOLCHAIN),
            f"当前 {version or '未安装'}；安装：rustup toolchain install {RUST_TOOLCHAIN}",
        )
    )

    sdk_root = find_sdk_root()
    report.append(
        (
            "Android SDK",
            sdk_root is not None,
            f"{sdk_root or '未找到'}；设置 ANDROID_SDK_ROOT 或 ANDROID_HOME",
        )
    )

    ndk_version = matrix.get("android_ndk_version", "")
    ndk = find_ndk(sdk_root, ndk_version) if sdk_root else None
    report.append(
        (
            f"Android NDK {ndk_version}",
            ndk is not None,
            f"{ndk or '未找到'}；安装：sdkmanager --install \"ndk;{ndk_version}\"",
        )
    )

    gradle = gradle_executable()
    gradle_version_found = gradle_version(gradle) if gradle else None
    gradle_ready = bool(
        gradle_version_found and gradle_version_found >= GRADLE_MIN_VERSION
    )
    required = f"Gradle {GRADLE_MIN_VERSION[0]}.{GRADLE_MIN_VERSION[1]}+"
    report.append(
        (
            required,
            gradle_ready,
            f"{gradle or '未找到'}；AGP {android_gradle_plugin_version()} 需要 Gradle 8.9 以上",
        )
    )

    cargo_ndk = shutil.which("cargo-ndk")
    report.append(
        (
            "cargo-ndk",
            cargo_ndk is not None,
            f"{cargo_ndk or '未找到'}；安装：cargo install cargo-ndk --locked",
        )
    )

    java = shutil.which("java")
    report.append(("JDK 17", java is not None, f"{java or '未找到'}"))

    node = shutil.which("node")
    report.append(("Node.js", node is not None, f"{node or '未找到'}"))

    python = android_e2e_python()
    pillow = subprocess.run(
        [python, "-c", "import PIL"], capture_output=True, text=True
    ).returncode == 0
    report.append(
        (
            "Python + Pillow（Android e2e 脚本）",
            pillow,
            f"{python}；安装：python3 -m venv .venv-android && .venv-android/bin/pip install Pillow",
        )
    )

    strategy = host_toolchain.strategy_for(host)
    if not strategy.runs_sdk_tools:
        clang = host_toolchain.find_host_clang()
        report.append(
            (
                "宿主编译器（替代 NDK clang）",
                clang is not None,
                f"{clang or '未找到'}；安装 clang 与 lld",
            )
        )
        aapt2, _ = host_toolchain.prepare_aapt2_override(
            host, REPO_ROOT / "target" / "xplat-build", android_gradle_plugin_version()
        )
        report.append(
            (
                "x86_64 仿真（aapt2）",
                aapt2 is not None,
                f"{aapt2 or '未找到 qemu-user'}；安装 qemu-user-static 与 amd64 运行库，"
                "或用 CAVETTO_X86_64_SYSROOT / QEMU_LD_PREFIX 指定 x86_64 sysroot",
            )
        )
    return report


def android_e2e_python() -> str:
    """Return the interpreter used for the Android e2e packaging script.

    CI runs that script with a dedicated virtual environment that carries the
    Pillow dependency; the same variable is honoured here so a host can point
    at its own environment.
    """
    configured = os.environ.get("CAVETTO_ANDROID_PYTHON")
    if configured and Path(configured).is_file():
        return configured
    return sys.executable


def run_android_build(
    matrix: dict,
    host: Host,
    abis: list[str],
    profile: str,
    work_dir: Path,
    dry_run: bool,
) -> int:
    """Build the Android packages for the requested ABIs."""
    sdk_root = find_sdk_root()
    if sdk_root is None:
        print("找不到 Android SDK，请设置 ANDROID_SDK_ROOT 或 ANDROID_HOME。", file=sys.stderr)
        return 2
    ndk_version = matrix.get("android_ndk_version", "")
    ndk = find_ndk(sdk_root, ndk_version)
    if ndk is None:
        print(
            f"找不到固定版本 NDK {ndk_version}，请执行 sdkmanager --install \"ndk;{ndk_version}\"。",
            file=sys.stderr,
        )
        return 2

    work_dir.mkdir(parents=True, exist_ok=True)
    shim = host_toolchain.prepare_android_shim(host, ndk, work_dir, sdk_root)
    aapt2, aapt2_warnings = host_toolchain.prepare_aapt2_override(
        host, work_dir, android_gradle_plugin_version()
    )
    for warning in shim.warnings + aapt2_warnings:
        print(f"注意：{warning}", file=sys.stderr)

    env = dict(os.environ)
    env.update(shim.env)
    env["ANDROID_HOME"] = str(sdk_root)
    env["ANDROID_SDK_ROOT"] = str(sdk_root)
    gradle = gradle_executable()
    if gradle:
        env["PATH"] = f"{Path(gradle).parent}{os.pathsep}{env.get('PATH', '')}"

    command = [
        android_e2e_python(),
        str(ANDROID_E2E),
        "--all",
        "--abi",
        abis[0],
        "--package-abis",
        ",".join(abis),
        "--profile",
        profile,
        "--build-only",
    ]
    if aapt2 is not None:
        command += ["--gradle-property", f"android.aapt2FromMavenOverride={aapt2}"]

    if dry_run:
        print(" ".join(command))
        return 0
    return subprocess.call(command, cwd=REPO_ROOT, env=env)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)

    plan_parser = subparsers.add_parser("plan", help="列出各目标在当前宿主的可构建性")
    plan_parser.add_argument("--json", action="store_true", help="以 JSON 输出")

    toolchain_parser = subparsers.add_parser("toolchain", help="检查宿主构建前置条件")
    toolchain_parser.add_argument("--check", action="store_true", help="只检查，不安装")

    android_parser = subparsers.add_parser("android", help="构建 Android APK")
    android_parser.add_argument(
        "--abi",
        default="arm64-v8a",
        help="主 ABI（运行与校验用），逗号分隔可指定多个打进 APK",
    )
    android_parser.add_argument("--profile", default="release", choices=["debug", "release"])
    android_parser.add_argument("--dry-run", action="store_true", help="只打印命令")
    android_parser.add_argument(
        "--work-dir",
        default=None,
        help="宿主适配层输出目录，默认 target/xplat-build",
    )

    args = parser.parse_args(argv)
    host = host_toolchain.detect_host()
    matrix = load_matrix()

    if args.command == "plan":
        plans = plan_targets(matrix, host)
        strategy = host_toolchain.strategy_for(host)
        if args.json:
            print(
                json.dumps(
                    {
                        "host": {"os": host.os, "arch": host.arch, "label": host.label},
                        "strategy": {
                            "name": strategy.name,
                            "fidelity": strategy.fidelity,
                            "notes": strategy.notes,
                        },
                        "targets": [vars(plan) for plan in plans],
                    },
                    ensure_ascii=False,
                    indent=2,
                )
            )
            return 0
        print(format_plan(plans, host, strategy))
        return 0

    if args.command == "toolchain":
        report = toolchain_report(matrix, host)
        missing = 0
        for name, ready, detail in report:
            mark = "OK  " if ready else "缺失"
            print(f"[{mark}] {name:<34}{detail}")
            missing += 0 if ready else 1
        return 0 if missing == 0 else 1

    if args.command == "android":
        abis = [item.strip() for item in args.abi.split(",") if item.strip()]
        unsupported = [abi for abi in abis if abi not in ANDROID_ABI_RUST_TARGETS]
        if unsupported:
            print(f"不支持的 ABI：{unsupported}", file=sys.stderr)
            return 2
        work_dir = Path(args.work_dir) if args.work_dir else REPO_ROOT / "target" / "xplat-build"
        return run_android_build(matrix, host, abis, args.profile, work_dir, args.dry_run)

    return 2


if __name__ == "__main__":
    raise SystemExit(main())
