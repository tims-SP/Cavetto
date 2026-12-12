"""Collect the tested Core host and first-party JS bundles for a local development run."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import tarfile
import tempfile
import zipfile

DESKTOP = ("windows", "linux", "macos")
WEB_ASSETS = ("foundation.js", "web-runtime.html", "web-runtime.js", "spidermonkey.js",
              "spidermonkey-worker.js", "wasi.js")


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
setlocal
set "feed=%~f1"
if not defined feed set "feed=%~dp0apps\\foundation\\welcome.xml"
set "data=%LOCALAPPDATA%\\Cavetto-Core-Dev\\{key}"
if not exist "%data%" mkdir "%data%"
cd /d "%~dp0"
echo Ready file in "%data%\\ready.json"
bin\\{host}.exe --listen 127.0.0.1:0 --ready-file "%data%\\ready.json" --data-dir "%data%" --profile release {flags.removeprefix("--profile release ")}{feed}
'''.replace("\n", "\r\n")
    if target == "macos":
        name += ".command"
    if not motion:
        flags += ' --feed "$feed"'
        flags += " --profile release" if desktop else " --web-listen 127.0.0.1:8788"
    return name, f'''#!/bin/sh
set -eu
umask 077
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
data="${{XDG_DATA_HOME:-$HOME/.local/share}}/cavetto-core-dev/{key}"
feed=${{1:-"$base/apps/foundation/welcome.xml"}}
case "$feed" in /*) ;; *) feed="$PWD/$feed" ;; esac
mkdir -p "$data"
echo "Ready file in $data/ready.json"
cd "$base"
exec ./bin/{host} --listen 127.0.0.1:0 --ready-file "$data/ready.json" --data-dir "$data" {flags}
'''


def stage(root, target, *, with_workspace=False):
    def copy(source, dest=None):
        path = root / (dest if dest else source)
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, path)

    extension = ".exe" if target == "windows" else ""
    host = "cavetto-web-bridge" if target == "web" else "cavetto-dev-host"
    for binary in ("cavetto-dev", host):
        file = binary + extension
        copy("target/debug/" + file, "bin/" + file)
    if with_workspace:
        if target != "linux":
            raise ValueError("The additional native workspace is tested on Linux only")
        copy("target/debug/cavetto-desktop", "bin/cavetto-desktop")
        workspace = root / "workspace"
        workspace.write_text('''#!/bin/sh
set -eu
umask 077
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
data="${XDG_DATA_HOME:-$HOME/.local/share}/cavetto-workspace"
exec "$base/bin/cavetto-desktop" "$data/state" "${1:-$data/library}" "${2:-}"
''', encoding="utf-8")
        workspace.chmod(0o755)
    copy("apps/foundation/welcome.xml")
    for app in ("shell", "feed-reader", "staging-board", "file-manager", "uikit-showcase"):
        source = Path(f"dist/{app}.js")
        manifest = Path(str(source) + ".manifest.json")
        metadata = json.loads(manifest.read_bytes())
        if metadata["artifact_digest"] != hashlib.sha256(source.read_bytes()).hexdigest():
            raise ValueError(f"Invalid bundle digest for {app}")
        copy(source)
        copy(manifest)
    if target == "web":
        for name in WEB_ASSETS:
            copy("platforms/web/cavetto-" + name)
        for name in ("gpui_web_host.js", "gpui_web_host_bg.wasm", "spidermonkey.wasm"):
            copy("pkg/cavetto_" + name)
    for motion in ([False, True] if target in DESKTOP else [False]):
        name, text = launcher(target, motion)
        path = root / name
        path.write_bytes(text.encode())
        path.chmod(0o755)
    hint = ("After startup open http://127.0.0.1:8788/ in a WebGL browser on this computer."
            if target == "web" else "Use the motion launcher for the UI Kit and animation lab.")
    if with_workspace:
        hint += ("\nRun ./workspace for the separate native Rust desktop with six apps. "
                 "Pass a trusted library directory and optionally an app name, e.g. ./workspace /path/to/books books. "
                 "Video playback needs mpv. This launcher has its own state and library.")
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


def package(target, out, *, with_workspace=False):
    out.mkdir(parents=True, exist_ok=True)
    name = "Cavetto-" + target + "-dev"
    if target == "android-emulator":
        path = out / (name + ".apk")
        shutil.copyfile("platforms/mobile/cavetto-dev-host/app/build/outputs/apk/debug/app-debug.apk", path)
    elif target == "ios-simulator":
        path = out / (name + ".tar.gz")
        with tarfile.open(path, "w:gz", compresslevel=1) as archive:
            archive.add("target/ios-dev-app/CavettoDevHost.app", "CavettoDevHost.app")
    else:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / name
            stage(root, target, with_workspace=with_workspace)
            if target == "windows":
                path = out / (name + ".zip")
                with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
                    for file in root.rglob("*"):
                        if file.is_file():
                            archive.write(file, file.relative_to(directory))
            else:
                path = out / (name + ".tar.gz")
                with tarfile.open(path, "w:gz", compresslevel=1) as archive:
                    archive.add(root, name)
    with path.open("rb") as file:
        digest = hashlib.file_digest(file, "sha256").hexdigest()
    (out / "SHA256SUMS").write_text(f"{digest}  {path.name}\n", encoding="ascii")
    print(path, digest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("target", choices=(*DESKTOP, "web", "android-emulator", "ios-simulator"))
    parser.add_argument("--out", type=Path, default=Path("target/core-distribution"))
    parser.add_argument("--with-workspace", action="store_true", help="Also include the native Linux desktop")
    args = parser.parse_args()
    if args.with_workspace and args.target != "linux":
        parser.error("--with-workspace is for Linux")
    package(args.target, args.out, with_workspace=args.with_workspace)
