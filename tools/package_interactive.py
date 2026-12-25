"""Stage the standard suite's interactive Settings/UI Kit packages from a release build."""
import argparse
import os
from pathlib import Path
import shutil
import stat
import tempfile

if __package__:
    from .package_core import DESKTOP, WEB_ASSETS, stage_web_assets, verified_bundle, web_bridge_platform
else:
    from package_core import DESKTOP, WEB_ASSETS, stage_web_assets, verified_bundle, web_bridge_platform


# Only these bundles start independently. Foundation components run together
# with a feed in the separate Core package, not as individual HUD entries.
APPS = ("settings-solid", "settings-redux", "uikit-showcase")

UNIX = '''#!/bin/sh
set -eu
cd "$(dirname "$0")"
case "${1:-solid}" in
  solid) bundle=settings-solid ;;
  redux) bundle=settings-redux ;;
  uikit) bundle=uikit-showcase ;;
  *) echo "Usage: $0 [solid|redux|uikit]" >&2; exit 2 ;;
esac
exec ./cavetto-dev-host --bundle "dist/$bundle.debug.js" --framework solid --profile release
'''
WINDOWS = r'''@echo off
setlocal DisableDelayedExpansion
set "bundle=settings-solid"
if "%~1"=="" goto launch
if /i "%~1"=="solid" goto launch
if /i "%~1"=="redux" (
  set "bundle=settings-redux"
  goto launch
)
if /i "%~1"=="uikit" (
  set "bundle=uikit-showcase"
  goto launch
)
echo Usage: %~nx0 [solid^|redux^|uikit] 1>&2
exit /b 2
:launch
"%~dp0cavetto-dev-host.exe" --bundle "%~dp0dist\%bundle%.debug.js" --framework solid --profile release
exit /b %errorlevel%
'''
WEB = '''#!/usr/bin/env python3
"""Run the @PLATFORM@ Web Preview bridge on loopback."""
import argparse
import os
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("port", nargs="?", type=int, default=8080)
args = parser.parse_args()
if not 1 <= args.port <= 65535:
    parser.error("Expected a port between 1 and 65535")
os.chdir(Path(__file__).resolve().parent)
print(f"Open http://127.0.0.1:{args.port}/", flush=True)
os.execl("./cavetto-web-bridge", "cavetto-web-bridge", "--web-listen", f"127.0.0.1:{args.port}",
         "--bundle", "dist/settings-solid.debug.js")
'''


def _required_file(path: Path, executable: bool = False) -> None:
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode):
        raise ValueError(f"Expected a regular non-empty file: {path}")
    if info.st_size == 0:
        raise ValueError(f"Expected a non-empty regular file: {path}")
    if executable and os.name != "nt" and not (info.st_mode & 0o111):
        raise ValueError(f"Expected an executable file on Unix: {path}")


def stage(target: str, dest: Path, source: Path = Path(".")) -> None:
    """Publish the directory only after all required assets have been checked."""
    if dest.exists():
        raise FileExistsError(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        root = Path(tmp) / "package"
        (root / "dist").mkdir(parents=True)
        for app in APPS:
            js = source / "dist" / f"{app}.debug.js"
            manifest, metadata = verified_bundle(js)
            if (metadata.get("build_profile") != "debug" or metadata.get("artifact_id") != f"{app}:debug"
                    or not metadata.get("sourcemap_file")):
                raise ValueError(f"Expected a debug bundle with a source map for {js}")
            for asset in (js, manifest, js.with_name(metadata["sourcemap_file"])):
                shutil.copy2(asset, root / "dist")
        if target == "web":
            names = ["cavetto-web-bridge"]
            stage_web_assets(source, root)
        elif target in DESKTOP:
            ext = ".exe" if target == "windows" else ""
            names = ["cavetto-dev-host" + ext, "cavetto-dev" + ext]
            filename = "run-interactive." + {"windows": "bat", "linux": "sh", "macos": "command"}[target]
            text = WINDOWS.replace("\n", "\r\n") if target == "windows" else UNIX
            hint = f"Run {filename} [solid|redux|uikit] from a terminal. Defaults to Solid Settings.\n"
        else:
            raise ValueError(f"Unknown target {target}")
        for name in names:
            binary = source / "target/release" / name
            _required_file(binary, executable=target != "windows")
            shutil.copy2(binary, root)
        if target == "web":
            platform = web_bridge_platform(root / "cavetto-web-bridge")
            filename, text = "serve-web.py", WEB.replace("@PLATFORM@", platform)
            hint = (f"Web Preview for {platform}. Run python3 serve-web.py [port] and open the printed URL.\n"
                    "Keep the local bridge running. Static file hosting alone cannot serve this preview.\n")
        launcher = root / filename
        launcher.write_bytes(text.encode("utf-8"))
        launcher.chmod(0o755)
        (root / "README.txt").write_text(
            "Cavetto interactive development samples. Extract the entire package.\n"
            "Release host with debug JavaScript, manifests and source maps.\n" + hint, encoding="utf-8")
        root.rename(dest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=(*DESKTOP, "web"))
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    stage(args.target, args.dest)
