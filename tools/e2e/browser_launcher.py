"""Browser launchers for the Web Preview e2e harness.

Chromium is driven with explicit ANGLE/SwiftShader flags. Firefox needs a profile
with software WebRender plus forced WebGL, and WebKit is only shipped as the
Playwright build on this image, so it is started through a small Playwright driver.

Every launcher returns a real on-screen window inside Xvfb: the harness still
captures with `import` and clicks with `xdotool`, so no browser-specific
automation channel is used for input or pixels.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

CHROMIUM_FLAGS = [
    "--no-sandbox",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-dev-shm-usage",
    "--enable-webgl",
    "--ignore-gpu-blocklist",
    "--use-gl=angle",
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--window-position=0,0",
    "--window-size=1280,800",
]

FIREFOX_PREFS = {
    "webgl.force-enabled": True,
    "webgl.disabled": False,
    "webgl.disable-fail-if-major-performance-caveat": True,
    "gfx.webrender.software": True,
    "gfx.webrender.all": True,
    "layers.acceleration.force-enabled": False,
    "browser.shell.checkDefaultBrowser": False,
    "browser.startup.homepage_override.mstone": "ignore",
    "browser.startup.page": 0,
    "datareporting.policy.dataSubmissionEnabled": False,
    "toolkit.telemetry.reportingpolicy.firstRun": False,
    "devtools.console.stdout.chrome": False,
}


def resolve_browser(name: str) -> str:
    """Absolute path of the browser binary for `name`."""
    if name == "chromium":
        hit = shutil.which("google-chrome") or shutil.which("chromium") or shutil.which("chromium-browser")
        if hit:
            return hit
    elif name == "firefox":
        hit = shutil.which("firefox") or shutil.which("firefox-esr")
        if hit:
            return hit
        roots = [
            os.environ.get("PLAYWRIGHT_BROWSERS_PATH"),
            str(Path.home() / ".cache" / "ms-playwright"),
            "/opt/vm/preinstall/ms-playwright",
        ]
        for root in roots:
            if not root:
                continue
            for cand in sorted(Path(root).glob("firefox-*/firefox/firefox")):
                return str(cand)
    elif name == "webkit":
        hit = shutil.which("MiniBrowser") or shutil.which("epiphany") or shutil.which("epiphany-browser")
        if hit:
            return hit
    raise SystemExit(f"{name} is not installed locally")


def _write_firefox_profile(profile_dir: Path) -> None:
    prefs = "\n".join(
        f'user_pref("{key}", {json.dumps(val)});' for key, val in FIREFOX_PREFS.items()
    )
    profile_dir.mkdir(parents=True, exist_ok=True)
    (profile_dir / "user.js").write_text(prefs + "\n", encoding="utf-8")


def launch_browser(name: str, url: str, work_dir: Path, env: dict) -> subprocess.Popen:
    """Start the browser with `url` on screen and return the process handle."""
    binary = resolve_browser(name)
    if name == "chromium":
        profile = work_dir / "chrome-profile"
        cmd = [binary, *CHROMIUM_FLAGS, f"--user-data-dir={profile}", f"--app={url}?backend=webgl"]
    elif name == "firefox":
        profile = work_dir / "firefox-profile"
        _write_firefox_profile(profile)
        cmd = [
            binary,
            "--profile", str(profile),
            "--new-instance",
            "--width", "1280",
            "--height", "800",
            url,
        ]
    elif binary == sys.executable:
        cmd = [
            sys.executable,
            str(Path(__file__).with_name("webkit_driver.py")),
            url,
            str(work_dir / "webkit-profile"),
        ]
    else:
        cmd = [binary, "--private-instance", url]
    return subprocess.Popen(
        cmd,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )


def normalize_window(env: dict, name: str) -> None:
    """Best-effort window placement for browsers without size flags in Xvfb."""
    if name == "chromium":
        return
    xdotool = shutil.which("xdotool")
    if not xdotool:
        return
    cls = {"firefox": "firefox", "webkit": "epiphany"}.get(name, "MiniBrowser")
    subprocess.run(
        [xdotool, "search", "--onlyvisible", "--class", cls, "windowmove", "0", "0", "windowsize", "1280", "800"],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
