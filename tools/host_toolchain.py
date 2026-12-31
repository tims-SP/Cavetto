#!/usr/bin/env python3
"""Host detection and Android SDK/NDK host-compatibility helpers.

The Android SDK and NDK ship x86_64-host build tools only (clang, aapt2,
llvm-ar, ...). On a host that cannot execute x86_64 binaries they either run
through an emulation layer or have to be replaced by a host-native compiler
driven against the unmodified NDK sysroot.

This module keeps that knowledge in one place so the build driver and the
Android packaging path agree on the same host rules. The target list itself
stays in `tools/matrix_spec.json`.
"""

from __future__ import annotations

import os
import platform
import re
import shutil
import subprocess
import urllib.error
import urllib.request
import zipfile
from dataclasses import dataclass, field
from pathlib import Path

ANDROID_TOOL_HOST_ARCH = "linux-x86_64"
"""Prebuilt host directory shipped inside the Android NDK."""

REPO_ROOT = Path(__file__).resolve().parents[1]
"""Repository root; cache paths under ``target/`` stay out of version control."""

HOST_CLANG_CANDIDATES = ("clang",)
"""Host compilers tried when the NDK's x86_64 clang cannot run natively."""

X86_64_SYSROOT_ENV = ("CAVETTO_X86_64_SYSROOT", "QEMU_LD_PREFIX")
"""Environment variables that may point at an x86_64 runtime for qemu-user."""


def is_clang_driver(name: str) -> bool:
    """Report whether the file name is the plain clang driver or clang-<major>."""
    if name in ("clang", "clang++"):
        return True
    for prefix in ("clang-", "clang++-"):
        if name.startswith(prefix) and name[len(prefix):].isdigit():
            return True
    return False


@dataclass(frozen=True)
class Host:
    """Operating system and CPU of the machine running the build."""

    os: str
    arch: str
    release: str = ""

    @property
    def is_apple_silicon(self) -> bool:
        return self.os == "macos" and self.arch == "aarch64"

    @property
    def is_windows_arm(self) -> bool:
        return self.os == "windows" and self.arch == "aarch64"

    @property
    def label(self) -> str:
        return f"{self.os}-{self.arch}"


@dataclass(frozen=True)
class ExecutionStrategy:
    """How the Android SDK/NDK tools are executed on this host.

    `fidelity` records whether the produced artifacts are byte-identical to a
    native build (`exact`) or use a substitute compiler (`compiler-substitute`).
    """

    name: str
    runs_sdk_tools: bool
    fidelity: str
    notes: str
    requires: tuple[str, ...] = field(default_factory=tuple)


def detect_host() -> Host:
    """Detect the operating system and CPU of the current machine."""
    system = platform.system().lower()
    if system.startswith("linux"):
        os_name = "linux"
    elif system == "darwin":
        os_name = "macos"
    elif system.startswith("win") or system == "msys":
        os_name = "windows"
    else:
        os_name = system or "unknown"

    machine = platform.machine().lower()
    if machine in ("arm64", "aarch64", "armv8l"):
        arch = "aarch64"
    elif machine in ("amd64", "x86_64", "x64"):
        arch = "x86_64"
    elif machine in ("armv7l", "armv7", "arm"):
        arch = "armv7"
    else:
        arch = machine or "unknown"
    return Host(os=os_name, arch=arch, release=platform.release())


def binfmt_misc_available() -> bool:
    """Report whether the kernel can run x86_64 binaries through binfmt_misc."""
    try:
        entry = Path("/proc/sys/fs/binfmt_misc/qemu-x86_64")
        if entry.exists():
            return True
        registered = Path("/proc/sys/fs/binfmt_misc/status")
        if not registered.is_file():
            return False
        return "qemu-x86_64" in registered.read_text(encoding="utf-8")
    except OSError:
        # A masked or unmounted binfmt_misc is reported as unavailable.
        return False


def can_execute(path: Path) -> bool:
    """Report whether the current machine can actually start the given binary."""
    if not path.is_file() or not os.access(path, os.X_OK):
        return False
    try:
        result = subprocess.run(
            [str(path), "--version"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=60,
        )
    except (OSError, subprocess.SubprocessError):
        return False
    return result.returncode == 0


def strategy_for(host: Host) -> ExecutionStrategy:
    """Return how the Android SDK/NDK tools run on this host.

    macOS on Apple Silicon and Windows on ARM execute x86_64 binaries through
    the emulation built into the operating system, so the NDK stays authoritative
    there. Linux on aarch64 has no such layer, so the build either relies on
    binfmt_misc or has to drive a host-native compiler against the NDK sysroot.
    """
    if host.arch == "x86_64":
        return ExecutionStrategy(
            name="native",
            runs_sdk_tools=True,
            fidelity="exact",
            notes="宿主与 SDK 工具同为 x86_64，直接执行。",
        )
    if host.is_apple_silicon:
        return ExecutionStrategy(
            name="rosetta",
            runs_sdk_tools=True,
            fidelity="exact",
            notes="Rosetta 2 已在系统内建，NDK 的 x86_64 工具可直接执行。",
        )
    if host.is_windows_arm:
        return ExecutionStrategy(
            name="x64-emulation",
            runs_sdk_tools=True,
            fidelity="exact",
            notes="Windows on ARM 内建 x64 仿真，NDK 的 x86_64 工具可直接执行。",
        )
    if binfmt_misc_available():
        return ExecutionStrategy(
            name="binfmt",
            runs_sdk_tools=True,
            fidelity="exact",
            notes="binfmt_misc 已注册 x86_64 解释器，NDK 工具可透明执行。",
            requires=("qemu-user-static",),
        )
    return ExecutionStrategy(
        name="host-clang",
        runs_sdk_tools=False,
        fidelity="compiler-substitute",
        notes=(
            "宿主为 aarch64 且无 binfmt_misc，NDK 的 x86_64 clang 无法执行；"
            "改用宿主编译器配合未改动的 NDK sysroot，产物与 CI 不逐字节相同。"
        ),
        requires=("host-clang", "ndk-compiler-rt"),
    )


def _first_executable(candidates) -> Path | None:
    for candidate in candidates:
        if candidate is None:
            continue
        path = Path(candidate)
        if path.is_file() and os.access(path, os.X_OK):
            return path
    return None


def find_host_clang() -> Path | None:
    """Locate a host C/C++ compiler able to target the Android triples."""
    configured = os.environ.get("CAVETTO_HOST_CLANG")
    if configured:
        found = _first_executable([configured])
        if found:
            return found
    for name in HOST_CLANG_CANDIDATES:
        found = shutil.which(name)
        if found:
            return Path(found)
    for path in sorted(Path("/usr/bin").glob("clang-[0-9]*"), reverse=True):
        if path.is_file() and os.access(path, os.X_OK):
            return path
    return None


def find_host_lld() -> Path | None:
    """Locate a host linker able to link Android objects."""
    configured = os.environ.get("CAVETTO_HOST_LLD")
    if configured:
        found = _first_executable([configured])
        if found:
            return found
    for name in ("ld.lld", "lld"):
        found = shutil.which(name)
        if found:
            return Path(found)
    for path in sorted(Path("/usr/lib").glob("llvm-*/bin/ld.lld"), reverse=True):
        if path.is_file() and os.access(path, os.X_OK):
            return path
    return None


def find_host_libclang() -> Path | None:
    """Locate a host libclang, used by bindgen for the SpiderMonkey bindings."""
    configured = os.environ.get("LIBCLANG_PATH")
    if configured:
        path = Path(configured)
        if any(path.glob("libclang.so*")):
            return path
    for root in sorted(Path("/usr/lib").glob("llvm-*"), reverse=True):
        lib = root / "lib"
        if any(lib.glob("libclang.so*")):
            return lib
    for base in sorted(Path("/usr/lib").glob("*-linux-gnu"), reverse=True):
        if any(base.glob("libclang.so*")):
            return base
    return None


def ndk_prebuilt_dir(ndk_home: Path) -> Path:
    """Return the NDK's prebuilt host toolchain directory."""
    prebuilt = ndk_home / "toolchains" / "llvm" / "prebuilt"
    preferred = prebuilt / ANDROID_TOOL_HOST_ARCH
    if preferred.is_dir():
        return preferred
    if prebuilt.is_dir():
        for candidate in sorted(prebuilt.iterdir()):
            if candidate.is_dir():
                return candidate
    raise FileNotFoundError(f"NDK prebuilt toolchain directory is missing: {prebuilt}")


def ndk_runtime_root(ndk_home: Path) -> Path:
    """Return the NDK clang runtime root (lib/clang/<version>/lib/linux)."""
    clang_root = ndk_prebuilt_dir(ndk_home) / "lib" / "clang"
    versions = [path for path in sorted(clang_root.iterdir()) if path.is_dir()] if clang_root.is_dir() else []
    if not versions:
        raise FileNotFoundError(f"NDK clang runtime directory is missing: {clang_root}")
    return versions[-1] / "lib" / "linux"


@dataclass
class AndroidShim:
    """Result of preparing the Android toolchain for a specific host."""

    strategy: ExecutionStrategy
    ndk_home: Path
    sdk_root: Path | None
    gradle_properties: dict[str, str] = field(default_factory=dict)
    env: dict[str, str] = field(default_factory=dict)
    generated: list[Path] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)

    @property
    def is_native(self) -> bool:
        return self.strategy.runs_sdk_tools


def _write_executable(path: Path, content: str) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")
    path.chmod(0o755)
    return path


def build_compat_libgcc(ndk_home: Path, triple: str, out_dir: Path) -> Path:
    """Build a `libgcc.a` from the NDK compiler-rt builtins and libunwind.

    Upstream clang links `-lgcc` for Android targets while the NDK ships
    `libunwind.a` and the compiler-rt builtins instead, so the host compiler
    needs an archive under the expected name.
    """
    runtime = ndk_runtime_root(ndk_home)
    arch = "x86_64" if triple.startswith("x86_64") else "aarch64"
    builtins = runtime / f"libclang_rt.builtins-{arch}-android.a"
    unwind = runtime / arch / "libunwind.a"
    if not builtins.is_file() or not unwind.is_file():
        raise FileNotFoundError(f"NDK runtime archives are missing: {builtins}, {unwind}")

    work = out_dir / f"compat-{arch}"
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True)
    for archive in (builtins, unwind):
        subprocess.run(["ar", "x", str(archive)], cwd=work, check=True)
    objects = sorted(work.glob("*.o"))
    if not objects:
        raise RuntimeError(f"No objects extracted from {builtins}")
    target = out_dir / arch / "libgcc.a"
    target.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["ar", "rcs", str(target), *[str(item) for item in objects]], check=True)
    return target


def prepare_android_shim(
    host: Host,
    ndk_home: Path,
    out_dir: Path,
    sdk_root: Path | None = None,
) -> AndroidShim:
    """Prepare the Android toolchain for this host.

    On hosts that can run the NDK tools the toolchain is used unchanged. On
    aarch64 Linux without binfmt_misc a shadow NDK tree is generated whose
    `clang`/`llvm-ar`/`ld.lld` entry points drive the host compiler against the
    unmodified NDK sysroot, so the SDK installation itself stays untouched.
    """
    out_dir = out_dir.resolve()
    ndk_home = ndk_home.resolve()
    strategy = strategy_for(host)
    shim = AndroidShim(strategy=strategy, ndk_home=ndk_home, sdk_root=sdk_root)

    if strategy.runs_sdk_tools:
        return shim

    clang = find_host_clang()
    lld = find_host_lld()
    if clang is None or lld is None:
        raise RuntimeError(
            "宿主编译器不可用，无法替代 NDK 的 x86_64 工具；"
            "请安装 clang/lld，或在宿主上启用 binfmt_misc。"
        )

    libclang = find_host_libclang()
    if libclang is not None:
        shim.env["LIBCLANG_PATH"] = str(libclang)

    prebuilt = ndk_prebuilt_dir(ndk_home)
    sysroot = prebuilt / "sysroot"
    runtime_root = ndk_runtime_root(ndk_home)

    compat = out_dir / "compat"
    compat.mkdir(parents=True, exist_ok=True)
    for triple in ("aarch64-linux-android", "x86_64-linux-android"):
        build_compat_libgcc(ndk_home, triple, compat)

    shadow = out_dir / "ndk"
    if shadow.exists():
        shutil.rmtree(shadow)
    shadow.mkdir(parents=True)
    for item in ndk_home.iterdir():
        if item.name == "toolchains":
            continue
        (shadow / item.name).symlink_to(item)
    toolchains = shadow / "toolchains" / "llvm" / "prebuilt"
    toolchains.mkdir(parents=True)
    for item in (ndk_home / "toolchains" / "llvm" / "prebuilt").iterdir():
        if item.name == prebuilt.name:
            continue
        (toolchains / item.name).symlink_to(item)

    host_bin = toolchains / prebuilt.name
    host_bin.mkdir(parents=True)
    for item in prebuilt.iterdir():
        if item.name == "bin":
            continue
        (host_bin / item.name).symlink_to(item)

    bin_dir = host_bin / "bin"
    bin_dir.mkdir(parents=True)
    real_bin = prebuilt / "bin"

    def clang_wrapper(default_target: str) -> Path:
        body = f"""#!/bin/sh
# Generated by tools/build_matrix.py: drives the host compiler against the
# unmodified NDK sysroot because the NDK's x86_64 tools cannot run here.
set -e
SYSROOT="{sysroot}"
LLD="{lld}"
COMPAT="{compat}"
RTLIB="{runtime_root}"

target=""
for arg in "$@"; do
    case "$arg" in
        --target=*) target="${{arg#--target=}}" ;;
    esac
done
if [ -z "$target" ]; then
    target="{default_target}"
    set -- "--target=$target" "$@"
fi
case "$target" in
    aarch64-*) compat="$COMPAT/aarch64"; rtlib="$RTLIB/aarch64" ;;
    x86_64-*)  compat="$COMPAT/x86_64";  rtlib="$RTLIB/x86_64" ;;
    *)         compat="$COMPAT/aarch64"; rtlib="$RTLIB/aarch64" ;;
esac

# Android 15 devices may use 16 KiB pages, so every PT_LOAD segment must be
# 16 KiB aligned. The NDK compiler adds this itself; upstream clang does not.
link_flag="-Wl,-z,max-page-size=16384"
for arg in "$@"; do
    case "$arg" in
        -c|-S|-E) link_flag="" ;;
    esac
done

exec "{clang}" \\
    --sysroot="$SYSROOT" \\
    -fuse-ld="$LLD" \\
    -L"$compat" \\
    -L"$rtlib" \\
    "$@" \\
    $link_flag
"""
        return _write_executable(out_dir / f"ndk-host-clang-{default_target}", body)

    # Host equivalents for the binutils shipped with the NDK.
    host_tools = {
        "llvm-ar": "ar",
        "llvm-ranlib": "ranlib",
        "llvm-nm": "nm",
        "llvm-strip": "strip",
        "llvm-objcopy": "objcopy",
        "llvm-objdump": "objdump",
        "llvm-readelf": "readelf",
        "llvm-size": "size",
        "llvm-as": "as",
        "lld": None,
    }

    for item in sorted(real_bin.iterdir()):
        name = item.name
        if name.endswith(".orig") or name == "ndk-host-clang":
            continue
        resolved = item.resolve() if item.is_symlink() else item
        target = None
        if is_clang_driver(name) or is_clang_driver(resolved.name):
            target = "aarch64-linux-android31"
        elif name.endswith("-clang"):
            target = name[: -len("-clang")]
        elif name.endswith("-clang++"):
            target = name[: -len("-clang++")]
        if target is not None:
            target_path = bin_dir / name
            if target_path.exists() or target_path.is_symlink():
                target_path.unlink()
            target_path.symlink_to(clang_wrapper(target))
            continue
        host_tool = host_tools.get(name)
        if host_tool is None and name.startswith("llvm-"):
            host_tool = name[len("llvm-") :]
        if name == "lld":
            host_tool = None
        if host_tool is None:
            if name in ("lld", "ld.lld"):
                target_path = bin_dir / name
                if target_path.exists() or target_path.is_symlink():
                    target_path.unlink()
                _write_executable(target_path, f'#!/bin/sh\nexec "{lld}" "$@"\n')
            continue
        located = shutil.which(host_tool)
        if located is None:
            continue
        target_path = bin_dir / name
        if target_path.exists() or target_path.is_symlink():
            target_path.unlink()
        _write_executable(target_path, f'#!/bin/sh\nexec "{located}" "$@"\n')

    shim.ndk_home = shadow
    shim.env["ANDROID_NDK_HOME"] = str(shadow)
    shim.env["ANDROID_NDK_ROOT"] = str(shadow)
    shim.warnings.append(
        "该宿主以宿主编译器替代 NDK 的 clang 编译 C/C++ 依赖，产物与 CI 不逐字节相同。"
    )
    return shim


AAPT2_MAVEN_BASE = "https://dl.google.com/dl/android/maven2/com/android/tools/build/aapt2"
"""Maven repository that publishes the AAPT2 binaries matching the AGP version."""

QEMU_SYSROOT_CANDIDATES = (
    Path.home() / ".cache" / "cavetto" / "x86_64-sysroot",
    REPO_ROOT / "target" / "xplat-build" / "amd64-root",
    Path("/usr/amd64"),
    Path("/usr/x86_64-linux-gnu"),
)
"""Directories that may hold the x86_64 runtime used by qemu-user."""


def find_qemu_sysroot() -> Path | None:
    """Locate an x86_64 runtime tree usable as qemu-user's interpreter prefix."""
    configured = [os.environ.get(name) for name in X86_64_SYSROOT_ENV]
    for candidate in (*configured, *(str(path) for path in QEMU_SYSROOT_CANDIDATES)):
        if not candidate:
            continue
        root = Path(candidate)
        if (root / "lib64" / "ld-linux-x86-64.so.2").is_file() or (
            root / "lib" / "x86_64-linux-gnu" / "ld-linux-x86-64.so.2"
        ).is_file():
            return root
    root = Path("/")
    if (root / "lib64" / "ld-linux-x86-64.so.2").is_file():
        return root
    return None


def fetch_aapt2(agp_version: str, out_dir: Path) -> Path | None:
    """Download the AAPT2 binary that matches the Android Gradle Plugin.

    The AAPT2 artifacts are published per AGP build, so the build number is
    resolved from the Maven metadata instead of being hardcoded.
    """
    cached = out_dir / f"aapt2-{agp_version}" / "aapt2"
    if cached.is_file():
        return cached

    metadata_url = f"{AAPT2_MAVEN_BASE}/maven-metadata.xml"
    try:
        metadata = urllib.request.urlopen(metadata_url, timeout=120).read().decode("utf-8")
    except (OSError, urllib.error.URLError):
        return None

    versions = re.findall(r"<version>([^<]+)</version>", metadata)
    candidates = [item for item in versions if item.startswith(f"{agp_version}-")]
    if not candidates:
        candidates = [item for item in versions if item.startswith(f"{agp_version}")]
    if not candidates:
        return None
    build = sorted(candidates)[-1]

    jar_url = f"{AAPT2_MAVEN_BASE}/{build}/aapt2-{build}-linux.jar"
    target_dir = out_dir / f"aapt2-{agp_version}"
    target_dir.mkdir(parents=True, exist_ok=True)
    archive = target_dir / "aapt2.jar"
    try:
        with urllib.request.urlopen(jar_url, timeout=600) as response:
            archive.write_bytes(response.read())
    except (OSError, urllib.error.URLError):
        return None

    with zipfile.ZipFile(archive) as bundle:
        with bundle.open("aapt2") as source:
            cached.write_bytes(source.read())
    cached.chmod(0o755)
    archive.unlink(missing_ok=True)
    return cached


def prepare_aapt2_override(
    host: Host,
    out_dir: Path,
    agp_version: str,
) -> tuple[Path | None, list[str]]:
    """Provide an AAPT2 that this host can execute.

    The SDK and the Android Gradle Plugin both ship x86_64 AAPT2 binaries. On a
    host that cannot run them the build has to point AGP at a replacement; the
    override path has to end with `aapt2` because AGP validates the name.
    """
    out_dir = out_dir.resolve()
    warnings: list[str] = []
    if strategy_for(host).runs_sdk_tools:
        return None, warnings

    qemu = shutil.which("qemu-x86_64-static") or shutil.which("qemu-x86_64")
    sysroot = find_qemu_sysroot()
    if qemu is None or sysroot is None:
        missing = []
        if qemu is None:
            missing.append("qemu-user")
        if sysroot is None:
            missing.append("x86_64 运行库")
        warnings.append(
            f"宿主无法执行 x86_64 的 aapt2，且缺少 {'、'.join(missing)}；"
            "资源链接会失败，请补齐后重试。"
        )
        return None, warnings

    binary = fetch_aapt2(agp_version, out_dir)
    if binary is None:
        warnings.append(
            f"未能获取与 AGP {agp_version} 匹配的 aapt2，资源链接将无法执行。"
        )
        return None, warnings

    launcher_dir = out_dir / "bin"
    launcher_dir.mkdir(parents=True, exist_ok=True)
    launcher = launcher_dir / "aapt2"
    _write_executable(
        launcher,
        f"""#!/bin/sh
# Generated by tools/build_matrix.py: runs the AGP-matched x86_64 aapt2 through
# qemu-user because this host cannot execute x86_64 binaries directly.
exec "{qemu}" -L "{sysroot}" "{binary}" "$@"
""",
    )
    warnings.append("aapt2 通过 qemu-user 运行，构建速度低于原生宿主。")
    return launcher, warnings
