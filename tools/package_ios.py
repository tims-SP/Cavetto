#!/usr/bin/env python3
"""Build the offline Cavetto iOS app without development control or distribution credentials."""
import argparse
import hashlib
import json
import mmap
import os
from pathlib import Path
import plistlib
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import zipfile
import zlib

if __package__:
    from .e2e import ios_bundle, ios_spidermonkey
    from .package_core import verified_bundle
    from .verify_package import inspect_macho
else:
    from e2e import ios_bundle, ios_spidermonkey
    from package_core import verified_bundle
    from verify_package import inspect_macho

ROOT = Path(__file__).resolve().parents[1]
BUNDLE_ID = "app.cavetto.mobile"
ROLES = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
         "home", "images", "books", "video")
TARGETS = {t["id"]: t for t in json.loads((ROOT / "tools/matrix_spec.json").read_bytes())["targets"]
           if t["os"] == "ios"}


def _unique_fields(pairs):
    # Rust deserializes the embedded manifest into a struct. Do not let the
    # default JSON decoder silently replace an earlier artifact identity.
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise ValueError("Duplicate iOS manifest field")
    return fields


def release_inputs(root: Path) -> list[Path]:
    """Validate every slot consumed by the shared bundled release loader."""
    dist = root / "dist"
    # Match the real output directory required by app-build.mjs.
    if dist.is_symlink() or not dist.is_dir():
        raise ValueError("Expected a real iOS dist directory")
    files = [root / "apps/foundation/welcome.xml"]
    for role in ROLES:
        script = dist / f"{role}.js"
        # Diagnose the iOS schema first, then bind shared bundle checks to those exact bytes.
        raw = (dist / f"{role}.js.manifest.json").read_bytes()
        json.loads(raw.decode("utf-8"), object_pairs_hook=_unique_fields)
        manifest, info = verified_bundle(script, manifest_digest=hashlib.sha256(raw).hexdigest())
        # Minimal trusted manifests need no module graph. When present, it
        # must contain the exact Foundation entry used by tools/build.mjs.
        if "modules" in info:
            modules = info["modules"]
            entry = f"apps/foundation/{role}.tsx"
            if not isinstance(modules, list) or not any(
                    isinstance(module, dict) and module.get("module_id") == entry for module in modules):
                raise ValueError(f"Missing iOS entry module: {entry}")
        if (info.get("artifact_id") != f"{role}:release" or info.get("framework") != role
                or info.get("build_profile") != "release" or info.get("artifact_format") != "source_js"
                or info.get("sourcemap_file") is not None):
            raise ValueError(f"Expected release source for {role}")
        files.extend((script, manifest))
    for path in files:
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"Invalid iOS input: {path.name}")
    return files


def verify_image(image, arch: str, assets: list[Path]) -> None:
    """Apply the same release payload checks before and after compression."""
    if inspect_macho(image[:256]) != [arch]:
        raise ValueError("Unexpected iOS architecture")
    for marker in (b"cavetto-debugger-inspector.js", b"__cavettoDebugEvalWithPermit",
                   b"CAVETTO_DEV_HOST_READY:"):
        if image.find(marker) >= 0:
            raise ValueError("Development control in iOS product")
    for path in assets:
        if image.find(path.read_bytes()) < 0:
            raise ValueError(f"Missing embedded iOS asset: {path.name}")


def verify_payload(binary: Path, arch: str, assets: list[Path]) -> None:
    with binary.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as image:
        verify_image(image, arch, assets)


def check_target(image: bytes, device: bool, app: str, members: set[str]) -> None:
    # The two arm64 products share a CPU type. Match the same build platform
    # that ios_spidermonkey.verify_build checks with vtool on the build host.
    if len(image) < 32:
        raise ValueError("Missing iOS executable header")
    magic, _, _, kind, count, size = struct.unpack_from("<6I", image)
    end = 32 + size
    if magic != 0xFEEDFACF or kind != 2 or end > len(image) or count > size // 8:
        raise ValueError("Expected an iOS Mach-O executable")
    platform = 2 if device else 7  # PLATFORM_IOS / PLATFORM_IOSSIMULATOR
    major, minor = map(int, ios_spidermonkey.MIN_IOS.split("."))
    minimum = (major << 16) | (minor << 8)
    found = False
    offset = 32
    for _ in range(count):
        if offset + 8 > end:
            raise ValueError("Truncated iOS load command")
        cmd, length = struct.unpack_from("<II", image, offset)
        if length < 8 or length % 8 or offset + length > end:
            raise ValueError("Invalid iOS load command length")
        if cmd == 0x32:  # LC_BUILD_VERSION
            if length < 24 or found:
                raise ValueError("Invalid iOS build version")
            actual, min_os, _, tools = struct.unpack_from("<4I", image, offset + 8)
            if actual != platform or min_os > minimum or length != 24 + tools * 8:
                raise ValueError("Unexpected iOS build target or minimum OS")
            found = True
        elif cmd in (0xC, 0x8000001F, 0x80000023):  # required, re-exported or upward dylib
            if length < 24:
                raise ValueError("Truncated iOS library command")
            start = struct.unpack_from("<I", image, offset + 8)[0]
            if not 24 <= start < length:
                raise ValueError("Invalid iOS library name")
            name, nul, _ = image[offset + start:offset + length].partition(b"\0")
            if not name or not nul:
                raise ValueError("Invalid iOS library name")
            # Only these references are unambiguously local to the main
            # executable. System libraries and @rpath require the Apple loader.
            if name.startswith((b"@executable_path/", b"@loader_path/")):
                local = name.split(b"/", 1)[1].decode("utf-8")
                if app + local not in members:
                    raise ValueError("Missing required iOS application library")
        offset += length
    if offset != end or not found:
        raise ValueError("Missing iOS build platform")


def check_icon_files(info: dict, members: set[str]) -> None:
    """Check explicit PNG file references, leaving catalog names to Apple."""
    generic = ("", "~iphone", "~ipad")
    groups = [(info, generic)]
    for key, idioms in (
        ("CFBundleIcons", generic),
        ("CFBundleIcons~iphone", ("", "~iphone")),
        ("CFBundleIcons~ipad", ("", "~ipad")),
    ):
        if key not in info:
            continue
        icons = info[key]
        if not isinstance(icons, dict):
            raise ValueError(f"Invalid iOS {key}")
        if "CFBundlePrimaryIcon" in icons:
            groups.append((icons["CFBundlePrimaryIcon"], idioms))
        alternate = icons.get("CFBundleAlternateIcons", {})
        if not isinstance(alternate, dict):
            raise ValueError("Invalid iOS CFBundleAlternateIcons")
        groups.extend((item, idioms) for item in alternate.values())
    for icon, idioms in groups:
        if not isinstance(icon, dict):
            raise ValueError("Invalid iOS icon declaration")
        names = icon.get("CFBundleIconFiles", [])
        if not isinstance(names, list):
            raise ValueError("Invalid iOS CFBundleIconFiles")
        for name in names:
            if (not isinstance(name, str) or not name.strip() or name in (".", "..")
                    or any(char in name for char in ("/", "\\", "\0"))
                    or Path(name).suffix not in ("", ".png")):
                raise ValueError("Invalid iOS icon filename")
            stem = name.removesuffix(".png")
            if not stem:
                raise ValueError("Invalid iOS icon filename")
            if name.endswith(".png") or "@" in stem or "~" in stem:
                candidates = {stem + ".png"}
            else:
                candidates = {stem + scale + idiom + ".png"
                              for scale in ("", "@2x", "@3x") for idiom in idioms}
            if not members.intersection(candidates):
                raise ValueError(f"Missing iOS icon resource: {name}")


def verify_product_archive(path: Path, target: dict, assets: list[Path]) -> None:
    """Check the actual archived executable against trusted release inputs."""
    device = target["package_format"] == "ipa-unsigned"
    arch = target["arch"].removesuffix("-sim").removesuffix("-device")
    app = "Payload/Cavetto.app/" if device else "Cavetto.app/"
    if not path.is_file():
        raise ValueError("Missing iOS archive")
    with zipfile.ZipFile(path) as archive:
        files, directories = set(), set()
        for member in archive.infolist():
            directory = member.is_dir()
            name = member.filename.removesuffix("/")
            mode = stat.S_IFMT(member.external_attr >> 16)
            if (name in files or name in directories or "\\" in name
                    or any(part in ("", ".", "..") for part in name.split("/"))
                    or not (name.startswith(app) or (directory and app.startswith(name + "/")))):
                raise ValueError("Invalid or duplicate iOS archive member")
            if directory:
                if mode not in (0, stat.S_IFDIR) or member.file_size:
                    raise ValueError("Invalid iOS archive directory")
                directories.add(name)
            else:
                if mode not in (0, stat.S_IFREG) or not member.file_size:
                    raise ValueError("Invalid iOS archive file")
                files.add(name)
        if any(str(parent) in files for name in files | directories for parent in Path(name).parents):
            raise ValueError("Conflicting iOS archive paths")
        plist, executable = app + "Info.plist", app + "Cavetto"
        if not {plist, executable} <= files:
            raise ValueError("Missing iOS launch metadata or executable")
        if not (archive.getinfo(executable).external_attr >> 16) & 0o111:
            raise ValueError("iOS entry is not executable")
        info = archive.read(plist)
        ios_bundle.check_launch(info, "Cavetto", BUNDLE_ID, device=device)
        check_icon_files(plistlib.loads(info), {name.removeprefix(app) for name in files})
        image = archive.read(executable)
        verify_image(image, arch, assets)
        check_target(image, device, app, files)
        for name in files - {plist, executable}:
            with archive.open(name) as stream:
                while stream.read(1024 * 1024):
                    pass  # Stream through EOF to check the member CRC.


def package(executable: Path, target: dict, out: Path, assets: list[Path]) -> Path:
    device = target["package_format"] == "ipa-unsigned"
    arch = target["arch"].removesuffix("-sim").removesuffix("-device")
    app = (out / "Payload" if device else out) / "Cavetto.app"
    app.mkdir(parents=True, exist_ok=False)
    binary = app / "Cavetto"
    shutil.copy2(executable, binary)
    ios_bundle.write_plist(app, "Cavetto", BUNDLE_ID, "Cavetto", "Cavetto", device=device)
    # Only sign the Simulator bundle ad hoc. No device identity or provisioning profile is used.
    if not device:
        subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
        subprocess.run(["codesign", "--verify", "--strict", app], check=True)
    verify_payload(binary, arch, assets)
    name = "Cavetto-ios-arm64-unsigned.ipa" if device else f"Cavetto-{target['id']}.app.zip"
    path = out / name
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as archive:
        for entry in sorted(app.rglob("*")):
            if entry.is_file():
                archive.write(entry, entry.relative_to(out))
    verify_product_archive(path, target, assets)
    return path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("--out", type=Path, help="New output directory for this build")
    parser.add_argument("--assets-only", action="store_true", help="Build and check release JS only")
    parser.add_argument("--smoke", action="store_true",
                        help="Install and check the ARM64 Simulator archive on a disposable iPhone")
    parser.add_argument("--verify-archive", type=Path, metavar="ARCHIVE",
                        help="Check an existing product IPA or simulator ZIP without building or signing")
    parser.add_argument("--assets-root", type=Path, metavar="ROOT",
                        help="Trusted matching release root with dist/ and apps/foundation/ (default: repository)")
    args = parser.parse_args()
    if args.verify_archive is not None:
        if args.smoke or args.assets_only or args.out is not None:
            parser.error("--verify-archive cannot build, install or write output")
        try:
            assets = release_inputs(args.assets_root or ROOT)
            verify_product_archive(args.verify_archive, TARGETS[args.target], assets)
        except (ValueError, OSError, zipfile.BadZipFile, RuntimeError, struct.error, EOFError, zlib.error) as exc:
            parser.exit(1, f"CAVETTO_IOS_ARCHIVE_REJECTED:{exc}\n")
        print(f"CAVETTO_IOS_ARCHIVE_VERIFIED:{args.target} (structure and assets only)")
        return
    if args.assets_root is not None:
        parser.error("--assets-root requires --verify-archive")
    if args.smoke and (args.target != "ios-arm64-sim" or args.assets_only):
        parser.error("--smoke requires the full ios-arm64-sim build")
    if not args.assets_only and (sys.platform != "darwin" or not shutil.which("xcrun")):
        parser.error("An iOS package requires macOS and Xcode")
    out = (args.out or ROOT / "target" / args.target).resolve()
    if not args.assets_only and out.exists():
        parser.error("Use a new output directory")
    os.chdir(ROOT)
    subprocess.run(["node", "tools/build.mjs", "--all", "--profile=release"], check=True)
    assets = release_inputs(ROOT)
    if args.assets_only:
        print(f"Verified {len(ROLES)} release bundles and the welcome feed. No iOS binary built.")
        return
    target = TARGETS[args.target]
    out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="cavetto-ios-") as scratch:
        config = ios_spidermonkey.prepare(Path(scratch))
        env = ios_spidermonkey.target_environment(os.environ)
        # The release loader uses dist directly. Do not embed test JS from the caller's environment.
        for key in list(env):
            if key.startswith("CAVETTO_DEV_"):
                del env[key]
        exe = ios_spidermonkey.build_executable(target["rust_target"], config, env, out,
                                               "release", product=True)
        archive = package(exe, target, out, assets)
    with archive.open("rb") as stream:
        checksum = hashlib.file_digest(stream, "sha256").hexdigest()
    (out / "SHA256SUMS").write_text(f"{checksum}  {archive.name}\n")
    print(f"Built {archive}. No production signature or device execution.")
    if args.smoke:
        if __package__:
            from .e2e.ios_simulator import smoke
        else:
            from e2e.ios_simulator import smoke
        smoke(archive, BUNDLE_ID, out / "simulator")


if __name__ == "__main__":
    main()
