#!/usr/bin/env python3
"""Build the offline Cavetto iOS app without development control or distribution credentials."""
import argparse
import hashlib
import json
import mmap
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

if __package__:
    from .e2e import ios_bundle, ios_spidermonkey
    from .package_core import verified_bundle
    from .verify_package import inspect_macho, verify_ios_archive
else:
    from e2e import ios_bundle, ios_spidermonkey
    from package_core import verified_bundle
    from verify_package import inspect_macho, verify_ios_archive

ROOT = Path(__file__).resolve().parents[1]
BUNDLE_ID = "app.cavetto.mobile"
ROLES = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
         "home", "images", "books", "video")
TARGETS = {t["id"]: t for t in json.loads((ROOT / "tools/matrix_spec.json").read_bytes())["targets"]
           if t["os"] == "ios"}


def release_inputs(root: Path) -> list[Path]:
    """Validate every slot consumed by the shared bundled release loader."""
    files = [root / "apps/foundation/welcome.xml"]
    for role in ROLES:
        script = root / "dist" / f"{role}.js"
        manifest, info = verified_bundle(script)
        if (info.get("artifact_id") != f"{role}:release" or info.get("framework") != role
                or info.get("build_profile") != "release" or info.get("artifact_format") != "source_js"
                or info.get("sourcemap_file") is not None):
            raise ValueError(f"Expected release source for {role}")
        files.extend((script, manifest))
    for path in files:
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"Invalid iOS input: {path.name}")
    return files


def verify_payload(binary: Path, arch: str, assets: list[Path]) -> None:
    with binary.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as image:
        if inspect_macho(image[:256]) != [arch]:
            raise ValueError("Unexpected iOS architecture")
        for marker in (b"cavetto-debugger-inspector.js", b"__cavettoDebugEvalWithPermit",
                       b"CAVETTO_DEV_HOST_READY:"):
            if image.find(marker) >= 0:
                raise ValueError("Development control in iOS product")
        for path in assets:
            if image.find(path.read_bytes()) < 0:
                raise ValueError(f"Missing embedded iOS asset: {path.name}")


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
    verify_ios_archive(path, [arch], BUNDLE_ID)
    return path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("--out", type=Path, help="New output directory for this build")
    parser.add_argument("--assets-only", action="store_true", help="Build and check release JS only")
    parser.add_argument("--smoke", action="store_true",
                        help="Install and check the ARM64 Simulator archive on a disposable iPhone")
    args = parser.parse_args()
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
