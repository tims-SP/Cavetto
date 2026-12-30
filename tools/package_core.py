"""Package the development host or build the self-contained desktop."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile
import zipfile

if __package__:
    from . import desktop_assets
    from .package_web import MODULES as WEB_MODULES, stage_runtime_assets, unique_fields
    from .rune_web_assets import video_assets
else:
    import desktop_assets
    from package_web import MODULES as WEB_MODULES, stage_runtime_assets, unique_fields
    from rune_web_assets import video_assets

DESKTOP = ("windows", "linux", "macos")
IOS_SIMULATOR_APP = Path("target/ios-dev-app/CavettoDevHost.app")
# The Preview runtime also loads its drop adapter on the first authorized bind.
WEB_ASSETS = tuple(name + ".js" for name in WEB_MODULES) + (
    "web-runtime.html", "web-runtime.js", "file-drop.js",
)


def _bundle_bytes(path: Path, kind: str) -> bytes:
    try:
        required_size(path)
    except ValueError as error:
        raise ValueError(f"Invalid {kind} for {path}") from error
    return path.read_bytes()


def verified_bundle(source: Path, *, manifest_digest: str | None = None) -> tuple[Path, dict]:
    """Check the exact JS and optional external source map before packaging."""
    manifest = source.with_name(source.name + ".manifest.json")
    try:
        raw = _bundle_bytes(manifest, "bundle manifest")
        if manifest_digest is not None and hashlib.sha256(raw).hexdigest() != manifest_digest:
            raise ValueError(f"Changed bundle manifest for {source}")
        metadata = json.loads(raw, object_pairs_hook=unique_fields)
        if not isinstance(metadata, dict):
            raise ValueError(f"Invalid JavaScript bundle or manifest for {source}")
        if metadata.get("artifact_digest") != hashlib.sha256(_bundle_bytes(source, "JavaScript bundle")).hexdigest():
            raise ValueError(f"Invalid bundle digest for {source}")
        map_name = metadata.get("sourcemap_file")
        if map_name is not None:
            if map_name != source.name + ".map":
                raise ValueError(f"Unexpected source map path for {source}")
            source_map = _bundle_bytes(source.with_name(map_name), "source map")
            if metadata.get("sourcemap_digest") != hashlib.sha256(source_map).hexdigest():
                raise ValueError(f"Invalid source map digest for {source}")
        elif metadata.get("sourcemap_digest") is not None:
            raise ValueError(f"Missing source map path for {source}")
    except (OSError, UnicodeError, json.JSONDecodeError) as exc:
        raise ValueError(f"Cannot read bundle assets for {source}: {exc}") from exc
    return manifest, metadata


def standalone_bundle(source: Path, *, manifest_digest: str | None = None) -> tuple[Path, dict]:
    """Neither the package launchers nor bundled desktops select Node or an SDK project."""
    manifest, info = verified_bundle(source, manifest_digest=manifest_digest)
    if info.get("node_compat", False) is not False:
        raise ValueError(f"Rebuild {source.name} without Node compatibility")
    if "installation" in info or "capabilities" in info:
        raise ValueError(f"Expected standalone application metadata for {source.name}")
    if "code_revision" in info and info["code_revision"] != "rev-" + info["artifact_digest"][:12]:
        raise ValueError(f"Stale build revision for {source.name}")
    return manifest, info


def required_size(source: Path) -> int:
    info = source.lstat()
    if not stat.S_ISREG(info.st_mode) or not info.st_size:
        raise ValueError(f"Expected a regular non-empty file: {source}")
    return info.st_size


def copy_required(source: Path, destination: Path, *, executable: bool = False) -> None:
    size = required_size(source)
    staged = Path(shutil.copy2(source, destination)).stat()
    if staged.st_size != size:
        raise ValueError(f"Incomplete staged file: {source}")
    if executable and os.name != "nt" and not (staged.st_mode & stat.S_IXUSR):
        raise ValueError(f"Expected an executable file on Unix: {source}")


def stage_bundle(source: Path, dist: Path, app: str, *, debug: bool) -> None:
    """Stage the exact files selected by the launchers, then check the staged bytes."""
    profile = "debug" if debug else "release"
    name = app + (".debug.js" if debug else ".js")
    if source.is_symlink() or not source.is_dir():
        raise ValueError(f"Expected a real bundle input directory for {name}: {source}")
    if dist.is_symlink():
        raise ValueError(f"Redirected bundle staging directory: {dist}")
    dist.mkdir(parents=True, exist_ok=True)
    try:
        manifest = name + ".manifest.json"
        selected = hashlib.sha256(_bundle_bytes(source / manifest, "bundle manifest")).hexdigest()
        files = [name, manifest]
        if debug:
            files.append(name + ".map")
        for filename in files:
            destination = dist / filename
            if destination.is_symlink():
                raise ValueError(f"Redirected bundle staging file: {filename}")
            if destination.exists():
                raise ValueError(f"Occupied bundle staging file: {filename}")
        for filename in files:
            copy_required(source / filename, dist)
    except OSError as error:
        raise ValueError(f"Cannot stage bundle assets for {name}: {error}") from error

    # The build can replace the script, sidecar and map between copies.
    _, info = standalone_bundle(dist / name, manifest_digest=selected)
    framework = app.removeprefix("settings-")
    if (info.get("artifact_id") != f"{app}:{profile}" or info.get("build_profile") != profile
            or info.get("sourcemap_file") != (name + ".map" if debug else None)
            or info.get("framework") != framework or info.get("artifact_format") != "source_js"):
        raise ValueError(f"Expected a standalone {profile} bundle for {app}")


def launcher(target, motion=False):
    desktop = target != "web"
    host = "cavetto-dev-host" if desktop else "cavetto-web-bridge"
    flags = ("--profile release --framework uikit --bundle dist/uikit-showcase.js --width 1024 --height 768"
             if motion else "--framework foundation --bundle dist/shell.js")
    name = "motion" if motion else "start"
    key = "motion" if motion else target
    if target == "windows":
        feed = '' if motion else ' --feed "%feed%"'
        return name + ".cmd", f'''@echo off
setlocal DisableDelayedExpansion
if not defined LOCALAPPDATA exit /b 1
set "feed=%~f1"
if not defined feed set "feed=%~dp0apps\\foundation\\welcome.xml"
set "data=%LOCALAPPDATA%\\Cavetto-Core-Dev\\{key}"
if not exist "%data%" mkdir "%data%"
if errorlevel 1 exit /b 1
cd /d "%~dp0"
if errorlevel 1 exit /b 1
if not exist "bin\\{host}.exe" (
  >&2 echo Missing host executable bin\\{host}.exe
  exit /b 9009
)
echo Ready file in "%data%\\ready.json"
bin\\{host}.exe --listen 127.0.0.1:0 --ready-file "%data%\\ready.json" --data-dir "%data%" --profile release {flags.removeprefix("--profile release ")}{feed}
exit /b %errorlevel%
'''.replace("\n", "\r\n")
    if target == "macos":
        name += ".command"
    select_feed = '''feed=${1:-"$base/apps/foundation/welcome.xml"}
case "$feed" in /*) ;; *) feed="$PWD/$feed" ;; esac'''
    if not motion:
        if desktop:
            flags += ' --feed "$feed" --profile release'
        else:
            # No argument means use Reader's saved source. An explicit file
            # must stay one argument after changing to the package directory.
            select_feed = '''if [ "$#" -gt 1 ] || { [ "$#" -eq 1 ] && [ -z "$1" ]; }; then
  echo "Usage: $0 [local-feed.xml]" >&2
  exit 2
fi
if [ "$#" -eq 1 ]; then
  case "$1" in /*) feed=$1 ;; *) feed=$PWD/$1 ;; esac
  set -- --feed "$feed"
fi'''
            flags += ' --web-listen 127.0.0.1:8788 "$@"'
    return name, f'''#!/bin/sh
set -eu
umask 077
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
data="${{XDG_DATA_HOME:-$HOME/.local/share}}/cavetto-core-dev/{key}"
{select_feed}
mkdir -p "$data"
echo "Ready file in $data/ready.json"
cd "$base"
exec ./bin/{host} --listen 127.0.0.1:0 --ready-file "$data/ready.json" --data-dir "$data" {flags}
'''


def _require_video(root: Path) -> None:
    if not video_assets(root):
        raise ValueError("Missing Web video reactor. Run python3 tools/build_media.py wasm "
                         "--out pkg/cavetto_video.wasm before packaging")


def stage_web_assets(source: Path, root: Path) -> None:
    """Publish only a matching host, runtime and static video module."""
    web = root / "platforms/web"
    web.mkdir(parents=True, exist_ok=True)
    for name in WEB_ASSETS:
        file = source / "platforms/web" / ("cavetto-" + name)
        if file.is_symlink() or not file.is_file() or file.stat().st_size == 0:
            raise ValueError(f"Missing or invalid Web runtime asset: {file.name}")
        shutil.copy2(file, web)
    pkg = root / "pkg"
    stage_runtime_assets(source / "pkg", pkg)
    _require_video(pkg)
    # Inspect the staged bytes. Do not assume CI ran, execute the WASM or
    # require Node for desktop packaging and the browser benchmark.
    command = ["node", str(Path(__file__).resolve().with_name("verify-web-abi.mjs")),
               f"--wasm={pkg / 'cavetto_rune_web_host_bg.wasm'}",
               f"--binding={pkg / 'cavetto_rune_web_host.js'}",
               f"--video={pkg / 'cavetto_video.wasm'}",
               f"--runtime={web / 'cavetto-web-runtime.js'}"]
    try:
        check = subprocess.run(command, capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise ValueError(f"Cannot verify the Web ABI with Node.js: {error}") from error
    if check.returncode:
        raise ValueError(f"Invalid Web package ABI: {check.stderr.strip()}")

    if __package__:
        from . import build_han
    else:
        import build_han

    fonts = root / "assets/fonts"
    fonts.mkdir(parents=True)
    for name, expected in ((build_han.FONT, build_han.OTF), ("OFL.txt", build_han.OFL)):
        destination = fonts / name
        copy_required(build_han.asset(name), destination)
        if hashlib.sha256(destination.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Invalid staged Web font asset: {destination}")


def web_bridge_platform(bridge: Path) -> str:
    """Describe the bundled executable, independent of the packaging machine."""
    if __package__:
        from .verify_package import inspect_elf
    else:
        from verify_package import inspect_elf

    with bridge.open("rb") as source:
        header = source.read(20)
    try:
        return "Linux " + inspect_elf(header)
    except ValueError:
        # The label is advisory. Keep the existing staging requirements.
        return "Linux"


def stage_linux_han(root: Path) -> None:
    if __package__:
        from . import build_han
    else:
        import build_han

    build_han.asset(build_han.FONT)
    notice = root / "CavettoHan.LICENSE.txt"
    copy_required(build_han.asset("OFL.txt"), notice)
    if hashlib.sha256(notice.read_bytes()).hexdigest() != build_han.OFL:
        raise ValueError(f"Invalid staged license: {notice}")


def stage(root, target):
    if target == "web":
        _require_video(Path("pkg"))

    extension = ".exe" if target == "windows" else ""
    host = "cavetto-web-bridge" if target == "web" else "cavetto-dev-host"
    (root / "bin").mkdir(parents=True, exist_ok=True)
    debug = Path(os.environ.get("CARGO_TARGET_DIR") or "target") / "debug"
    for binary in ("cavetto-dev", host):
        copy_required(debug / (binary + extension), root / "bin", executable=target != "windows")
    (root / "apps/foundation").mkdir(parents=True, exist_ok=True)
    copy_required(Path("apps/foundation/welcome.xml"), root / "apps/foundation")
    for app in ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video", "uikit-showcase"):
        stage_bundle(Path("dist"), root / "dist", app, debug=False)
    if target == "linux":
        stage_linux_han(root)
    if target == "web":
        stage_web_assets(Path("."), root)
    for motion in ([False, True] if target in DESKTOP else [False]):
        name, text = launcher(target, motion)
        path = root / name
        path.write_bytes(text.encode())
        path.chmod(0o755)
    hint = ("After startup open http://127.0.0.1:8788/ in a local browser. "
            f"Keep the {web_bridge_platform(root / 'bin' / host)} bridge running.\n"
            "In Files, import a local movie and optional SRT or VTT. Open Video, add it and select Play.\n"
            "The video decoder uses FFmpeg. See pkg/cavetto_video.LICENSE.txt and pkg/cavetto_video.RELINK.txt."
            if target == "web" else "Use the motion launcher for the UI Kit and animation lab.")
    (root / "README.txt").write_text(
        f"Cavetto Core  |  SpiderMonkey  |  {target} development build\n\n"
        "Extract the entire package. Run the start launcher from a terminal.\n"
        "Optionally pass a local RSS or Atom XML file as its first argument.\n"
        "In Reader choose Add to board, then Save as and Documents or Archive.\n"
        "Files are stored in this app's library. The browser library belongs to its origin.\n"
        f"{hint}\nUse bin/cavetto-dev --ready-file PATH debug targets with the printed ready path.\n"
        "This is a local development server with debugging enabled. Keep it on loopback.\n"
        "Use only in a trusted development session. Platform distribution signing is pending.\n",
        encoding="utf-8")


def _ios_member(member):
    if not (member.isfile() or member.isdir()):
        raise ValueError(f"Unexpected iOS simulator application member: {member.name}")
    return member


def _development_archive(target, out):
    name = "Cavetto-" + target + "-dev"
    if target == "android-emulator":
        path = out / (name + ".apk")
        copy_required(Path("platforms/mobile/cavetto-dev-host/app/build/outputs/apk/debug/app-debug.apk"), path)
    elif target == "ios-simulator":
        path = out / (name + ".tar.gz")
        app = IOS_SIMULATOR_APP
        if app.is_symlink() or not app.is_dir():
            raise ValueError(f"Expected an iOS simulator application directory: {app}")
        required_size(app / "Info.plist")
        required_size(app / "cavetto_dev_host_ios")
        with tarfile.open(path, "w:gz", compresslevel=1) as archive:
            archive.add(app, app.name, filter=_ios_member)
    else:
        root = out / name
        stage(root, target)
        if target == "windows":
            path = out / (name + ".zip")
            with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
                for file in root.rglob("*"):
                    if file.is_file():
                        archive.write(file, file.relative_to(out))
        else:
            path = out / (name + ".tar.gz")
            with tarfile.open(path, "w:gz", compresslevel=1) as archive:
                archive.add(root, name)
    return path


def _check_output(out):
    # A later simulator archive includes the whole .app, even artifacts from other targets.
    desktop_assets.check_overlap(out, [IOS_SIMULATOR_APP], "iOS simulator application", allow_parent=True)


def package(target, out):
    _check_output(out)
    destination = desktop_assets.development_output(out)
    with tempfile.TemporaryDirectory(dir=destination) as directory:
        archive = _development_archive(target, Path(directory))
        digest = desktop_assets.digest(archive)
        # Allow rerunning this target, without trusting another distribution's receipt.
        desktop_assets.publish_packages(destination, archive.parent, {archive.name: digest},
                                        allowed=re.escape(archive.name))
        print(out / archive.name, digest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("target", choices=(*DESKTOP, "web", "android-emulator", "ios-simulator"))
    parser.add_argument("--out", type=Path, default=Path("target/core-distribution"))
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--dev-kit", action="store_true",
                       help="Pack the SDK, native development host and Web Preview together on Linux")
    modes.add_argument("--release", action="store_true",
                        help="Build a self-contained desktop with embedded release assets")
    parser.add_argument("--universal", action="store_true",
                        help="Build and check both macOS architectures on Apple Silicon")
    parser.add_argument("--signed-from", type=Path,
                        help="Package an externally signed Cavetto directory or Cavetto.app")
    parser.add_argument("--signer", help="Trusted Windows certificate SHA-256 or Apple Team ID")
    parser.add_argument("--deb", action="store_true",
                        help="Also build and verify a native Debian package (requires --release)")
    args = parser.parse_args()
    if args.signed_from is not None or args.signer is not None:
        if (not args.release or args.target not in ("windows", "macos")
                or args.signed_from is None or not args.signer):
            parser.error("--signed-from and --signer require each other and windows or macos --release")
    if args.universal and (not args.release or args.target != "macos"):
        parser.error("--universal requires macos --release")
    if args.dev_kit and (args.target != "linux" or args.deb):
        parser.error("--dev-kit requires linux without --deb")
    if args.dev_kit or args.release:
        _check_output(args.out)
    if args.dev_kit or (args.release and args.target == "linux"):
        if __package__:
            from . import linux_desktop
        else:
            import linux_desktop
        if args.dev_kit:
            linux_desktop.package_devkit(args.out, stage_web_assets)
        else:
            linux_desktop.package(args.out, args.deb, standalone_bundle)
    elif args.release:
        if args.target not in ("windows", "macos"):
            parser.error("--release requires a desktop target")
        if args.deb:
            parser.error("--deb requires linux --release")
        if __package__:
            from . import desktop_release
        else:
            import desktop_release
        desktop_release.package(args.target, args.out, standalone_bundle, args.universal,
                                args.signed_from, args.signer)
    elif args.deb:
        parser.error("--deb requires linux --release")
    else:
        package(args.target, args.out)
