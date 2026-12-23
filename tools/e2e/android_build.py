"""Read-only prerequisites and fresh APK checks for the local Android E2E build."""
from dataclasses import dataclass
import json
import os
import platform
from pathlib import Path
import re
import shutil
import subprocess

TARGETS = {"arm64-v8a": "aarch64-linux-android", "x86_64": "x86_64-linux-android"}
MATRIX = Path(__file__).resolve().parents[1] / "matrix_spec.json"
NDK_VERSION = json.loads(MATRIX.read_text(encoding="utf-8"))["android_ndk_version"]


@dataclass(frozen=True)
class BuildTools:
    cargo: str
    gradle: str
    libcxx: dict[str, Path]


def executable(name: str, hint: str = "") -> str:
    path = shutil.which(name)
    if path is None:
        raise RuntimeError(f"missing executable {name}{hint}")
    return path


def sdk_root(project: Path, env: dict[str, str]) -> Path:
    home, legacy_root = env.get("ANDROID_HOME"), env.get("ANDROID_SDK_ROOT")
    if home and legacy_root and Path(home).resolve() != Path(legacy_root).resolve():
        raise RuntimeError("ANDROID_HOME and ANDROID_SDK_ROOT point to different SDKs")
    properties = project / "local.properties"
    if properties.is_file():
        match = re.search(r"^\s*sdk\.dir\s*[=:]\s*(.+)$", properties.read_text(encoding="utf-8"), re.M)
        if match:
            return project / match[1].strip().replace(r"\ ", " ")
    if home or legacy_root:
        return Path(home or legacy_root)
    raise RuntimeError("Android SDK location missing; set ANDROID_HOME or sdk.dir in local.properties")


def check_local_build(project: Path, abis: list[str], env: dict[str, str]) -> BuildTools:
    cargo = executable("cargo")
    cargo_home = Path(env.get("CARGO_HOME") or Path.home() / ".cargo")
    cargo_path = os.pathsep.join((str(cargo_home / "bin"), env.get("PATH", os.defpath)))
    if not shutil.which("cargo-ndk", path=cargo_path):
        raise RuntimeError("missing executable cargo-ndk (required by cargo ndk)")
    root = env.get("ANDROID_NDK_HOME")
    if not root:
        raise RuntimeError(f"ANDROID_NDK_HOME is unset; point it to the installed NDK {NDK_VERSION}")
    ndk = Path(root)
    metadata = ndk / "source.properties"
    if not metadata.is_file():
        raise RuntimeError(f"ANDROID_NDK_HOME lacks source.properties for NDK {NDK_VERSION}")
    revision = None
    for line in metadata.read_text(encoding="utf-8").splitlines():
        key, _, value = line.partition("=")
        if key.strip() == "Pkg.Revision":
            revision = value.strip()
            break
    if revision != NDK_VERSION:
        raise RuntimeError(f"expected Android NDK {NDK_VERSION}, found {revision or 'unknown revision'}")
    host = platform.system()
    tag = {"Darwin": "darwin-x86_64", "Linux": "linux-x86_64"}.get(host)
    if tag is None:
        raise RuntimeError(f"unsupported Android NDK host: {host}")
    toolchain = ndk / "toolchains/llvm/prebuilt" / tag
    libcxx = {}
    for abi in abis:
        triple = TARGETS[abi]
        compiler = toolchain / "bin" / f"{triple}31-clang"
        if not compiler.is_file() or not os.access(compiler, os.X_OK):
            raise RuntimeError(f"missing executable API 31 NDK Clang for {abi}")
        library = toolchain / "sysroot/usr/lib" / triple / "libc++_shared.so"
        if not library.is_file():
            raise RuntimeError(f"missing NDK libc++_shared.so for {abi}")
        libcxx[abi] = library

    if not (sdk_root(project, env) / "platforms/android-35/android.jar").is_file():
        raise RuntimeError("Android SDK Platform 35 android.jar is missing")
    gradle = shutil.which("gradle")
    if gradle is None:
        wrapper = project / "gradlew"
        if not wrapper.is_file() or not os.access(wrapper, os.X_OK):
            raise RuntimeError("missing Gradle and no executable Android gradlew")
        gradle = str(wrapper.resolve())
    java_home = env.get("JAVA_HOME")
    for tool in ("java", "javac"):
        executable(str(Path(java_home) / "bin" / tool) if java_home else tool,
                   " (Android Gradle build requires a JDK)")

    rustc = executable(env.get("RUSTC") or env.get("CARGO_BUILD_RUSTC") or "rustc")
    for abi in abis:
        triple = TARGETS[abi]
        try:
            libdir = subprocess.check_output(
                [rustc, "--print", "target-libdir", "--target", triple],
                text=True, stderr=subprocess.PIPE,
                env={**env, "RUSTUP_AUTO_INSTALL": "0"}, timeout=15,
            ).strip()
        except (OSError, subprocess.SubprocessError) as error:
            raise RuntimeError(f"could not query Rust target {triple} for {abi}") from error
        if not libdir or not any(Path(libdir).glob("libstd-*.rlib")):
            raise RuntimeError(f"missing Rust standard library for {abi} ({triple})")

    node = executable("node")
    try:
        subprocess.run(
            [node, "--input-type=module", "-e",
             'import "@babel/core"; import "@babel/plugin-transform-typescript"; '
             'import "@solidjs/babel-plugin"; import "@solidjs/universal"; import "solid-js"; '
             'import { transformSync } from "esbuild"; transformSync("void 0");'],
            check=True, capture_output=True, env=env, timeout=15,
        )
    except (OSError, subprocess.SubprocessError) as error:
        raise RuntimeError("Android App bundler dependencies unavailable; install the workspace lockfile dependencies") from error
    return BuildTools(cargo, os.path.abspath(gradle), libcxx)


def apk_state(path: Path) -> tuple[int, ...] | None:
    try:
        stat = path.stat()
    except FileNotFoundError:
        return None
    return stat.st_dev, stat.st_ino, stat.st_size, stat.st_mtime_ns, stat.st_ctime_ns


def check_new_apks(previous: dict[Path, tuple[int, ...] | None]) -> None:
    for path, before in previous.items():
        after = apk_state(path)
        if after is None:
            raise RuntimeError(f"Gradle did not produce {path}")
        if after == before:
            raise RuntimeError(f"Gradle did not refresh {path}; use --apk or --release-apk to check existing APKs")
