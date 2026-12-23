"""iOS-only source build for mozjs_sys 153.9, based on #46 (2133ab6e).

Use a Cargo paths override for this invocation. The registry, shared lockfile
and prebuilt desktop/mobile packages must not be mutated by the iOS build.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile

CRATE = "mozjs_sys-153.9.0-0"
SHA256 = "19b4ff0a56583210227c1f036bea7101d4c0d11f3b1c18281ed5f0df8a90abde"
MIN_IOS = "16.0"


def patch_source(source: Path) -> None:
    def change(file, before, after):
        path = source / file
        text = path.read_text(encoding="utf-8")
        if text.count(before) != 1:
            raise ValueError(f"Unexpected {CRATE} source in {file}")
        path.write_text(text.replace(before, after), encoding="utf-8")

    # Otherwise a JIT-less build still references Apple's JIT-only symbols.
    change("mozjs/js/moz.configure",
           '@depends(target)\ndef has_apple_fast_wx(target):\n    return target.kernel',
           '@depends(target, "--enable-jit")\ndef has_apple_fast_wx(target, jit_enabled):\n'
           '    if not jit_enabled:\n        return False\n    return target.kernel')
    # Cargo treats the local override as a first-party crate. Keep the exception
    # for bindgen's derived PartialEq confined to both generated modules.
    for file in ("src/lib.rs", "src/glue.rs"):
        change(file, "#![allow(unnecessary_transmutes)]",
               "#![allow(unnecessary_transmutes, unpredictable_function_pointer_comparisons)]")
    # make also compiles host tools that run on macOS during the build.
    change("build.rs", 'let mut cmd = Command::new(&make);',
           'let mut cmd = Command::new(&make);\n    cmd.env_remove("IPHONEOS_DEPLOYMENT_TARGET");')


def prepare(directory: Path) -> str:
    cache = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/cache"
    archive = next(cache.glob(f"*/{CRATE}.crate"), None)
    if not archive:
        archive = directory / f"{CRATE}.crate"
        subprocess.check_call(["curl", "-fsSL", "--retry", "3",
                               f"https://static.crates.io/crates/mozjs_sys/{archive.name}",
                               "-o", str(archive)])
    if hashlib.sha256(archive.read_bytes()).hexdigest() != SHA256:
        raise ValueError(f"Unexpected SHA-256 for {CRATE}")
    with tarfile.open(archive) as package:
        package.extractall(directory, filter="data")
    source = directory / CRATE
    patch_source(source)
    return "paths=" + json.dumps([str(source.resolve())])


def target_environment(env: dict, target: str = "aarch64-apple-ios") -> dict:
    """Preserve the original deployment flags for callers that omit the target."""
    if target == "aarch64-apple-ios":
        minimum = f"-mios-version-min={MIN_IOS}"
    elif target in ("aarch64-apple-ios-sim", "x86_64-apple-ios"):
        minimum = f"-mios-simulator-version-min={MIN_IOS}"
    else:
        raise ValueError("Unsupported iOS target")
    developer = subprocess.check_output(["xcode-select", "-p"], text=True).strip()
    result = dict(env, MOZJS_FROM_SOURCE="1", TARGET_CC="clang", TARGET_CXX="clang++", TARGET_AR="ar",
                  IPHONEOS_DEPLOYMENT_TARGET=MIN_IOS,
                  HOST_CFLAGS="-mmacosx-version-min=14.0", HOST_CXXFLAGS="-mmacosx-version-min=14.0",
                  TARGET_CFLAGS=minimum, TARGET_CXXFLAGS=minimum,
                  LIBCLANG_PATH=str(Path(developer) / "Toolchains/XcodeDefault.xctoolchain/usr/lib"))
    result.pop("SDKROOT", None)
    return result


def verify_build(executable: Path, out_dir: Path, target: str, report: Path) -> None:
    # Use the current Cargo build-script output, never a stale target glob.
    header = (out_dir / "build/js/src/js-confdefs.h").read_text(encoding="utf-8")
    defines = dict(re.findall(r"^#define\s+(JS_CODEGEN_\w+|JS_USE_APPLE_FAST_WX|ENABLE_PORTABLE_BASELINE_INTERP)\s+(\d+)\b",
                              header, re.MULTILINE))
    if defines.get("JS_CODEGEN_NONE") != "1" or any(
            value != "0" for name, value in defines.items() if name != "JS_CODEGEN_NONE"):
        raise RuntimeError(f"Unexpected iOS SpiderMonkey compiler configuration: {defines}")
    info = subprocess.check_output(["xcrun", "vtool", "-show-build", str(executable)], text=True)
    platform = "IOS" if target == "aarch64-apple-ios" else "IOSSIMULATOR"
    if not re.search(rf"\bplatform\s+{platform}\b", info):
        raise RuntimeError(f"Unexpected Mach-O platform for {target}: {info}")
    with executable.open("rb") as binary:
        digest = hashlib.file_digest(binary, "sha256").hexdigest()
    report.write_text(json.dumps({"target":target, "platform":platform, "vtool":info,
                                  "mozjs_sys_source_sha256":SHA256, "compiler_defines":defines,
                                  "executable_sha256_before_packaging":digest}, indent=2) + "\n")


def build_executable(target: str, source_override: str, env: dict, reports: Path,
                     profile: str, *, product: bool = False) -> Path:
    """Use this invocation's executable and build-script output for both iOS hosts."""
    if profile not in ("debug", "release") or product and profile != "release":
        raise ValueError("The iOS product requires a release build")
    name = "cavetto-dev-host-ios"
    command = ["cargo", "build", "--locked", "--config", source_override,
               "-p", "cavetto-dev-host", "--bin", name, "--target", target,
               "--message-format=json-render-diagnostics"]
    if profile == "release":
        command.append("--release")
    if product:
        # This feature owns the release scripts, manifests, Deck and welcome feed.
        command.extend(["--no-default-features", "--features", "bundled-desktop"])
    output = subprocess.check_output(command, env=target_environment(env, target), text=True)
    executable = mozjs_out = None
    for line in output.splitlines():
        if not line.strip().startswith("{"):
            continue
        event = json.loads(line)
        if event.get("reason") == "build-script-executed" and "mozjs_sys" in event["package_id"]:
            mozjs_out = Path(event["out_dir"])
        if (event.get("reason") == "compiler-artifact"
                and event["target"]["name"] == name and event.get("executable")):
            features = set(event.get("features", []))
            if product and ("bundled-desktop" not in features or
                            features.intersection({"control-server", "devtools"})):
                raise RuntimeError("Unexpected iOS product features")
            executable = Path(event["executable"])
    if not executable or not executable.is_file() or not mozjs_out:
        raise RuntimeError(f"Missing iOS executable or SpiderMonkey build output for {target}")
    verify_build(executable, mozjs_out, target, reports / f"{target}-build.json")
    return executable
