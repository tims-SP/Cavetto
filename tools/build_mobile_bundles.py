#!/usr/bin/env python3
"""Build SpiderMonkey JS bundles & manifests for Android/iOS builds (`CAVETTO_DEV_*_JS` / `_MANIFEST`)."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BUNDLES = {
    "SOLID_JS": "dist/settings-solid{suffix}.js",
    "SOLID_MANIFEST": "dist/settings-solid{suffix}.js.manifest.json",
    "UIKIT_JS": "dist/uikit-showcase{suffix}.js",
    "UIKIT_MANIFEST": "dist/uikit-showcase{suffix}.js.manifest.json",
    "SHELL_JS": "dist/shell{suffix}.js",
    "SHELL_MANIFEST": "dist/shell{suffix}.js.manifest.json",
    "READER_JS": "dist/feed-reader{suffix}.js",
    "READER_MANIFEST": "dist/feed-reader{suffix}.js.manifest.json",
    "BOARD_JS": "dist/staging-board{suffix}.js",
    "BOARD_MANIFEST": "dist/staging-board{suffix}.js.manifest.json",
    "FILES_JS": "dist/file-manager{suffix}.js",
    "FILES_MANIFEST": "dist/file-manager{suffix}.js.manifest.json",
    "HOME_JS": "dist/home{suffix}.js",
    "HOME_MANIFEST": "dist/home{suffix}.js.manifest.json",
    "IMAGES_JS": "dist/images{suffix}.js",
    "IMAGES_MANIFEST": "dist/images{suffix}.js.manifest.json",
    "BOOKS_JS": "dist/books{suffix}.js",
    "BOOKS_MANIFEST": "dist/books{suffix}.js.manifest.json",
    "VIDEO_JS": "dist/video{suffix}.js",
    "VIDEO_MANIFEST": "dist/video{suffix}.js.manifest.json",
}
APP_KEYS = ("SOLID", "SHELL", "HOME", "READER", "BOARD", "FILES", "IMAGES", "BOOKS", "VIDEO")


def build_all(
    out_dir: Path,
    release: bool = False,
    engine: str = "spidermonkey",
    *,
    rebuild: bool = False,
) -> dict[str, str]:
    if engine != "spidermonkey":
        raise ValueError(f"Unknown mobile engine '{engine}'; only 'spidermonkey' is supported")
    out_dir.mkdir(parents=True, exist_ok=True)
    suffix = "" if release else ".debug"
    js_profile = "release" if release else "debug"

    cwd = Path.cwd()
    cwd_has_all = all((cwd / template.format(suffix=suffix)).is_file() for template in BUNDLES.values())
    if not rebuild and cwd_has_all:
        base = cwd
    else:
        subprocess.run(
            ["node", "tools/build.mjs", "--all", f"--profile={js_profile}"],
            cwd=ROOT,
            check=True,
        )
        base = ROOT

    env_map: dict[str, str] = {}
    for key, template in BUNDLES.items():
        path = (base / template.format(suffix=suffix)).resolve()
        if not path.is_file():
            raise FileNotFoundError(f"Expected built SpiderMonkey bundle artifact: {path}")
        env_map[f"CAVETTO_DEV_{key}"] = str(path)

    for pkg in APP_KEYS:
        js_path = Path(env_map[f"CAVETTO_DEV_{pkg}_JS"])
        manifest_path = Path(env_map[f"CAVETTO_DEV_{pkg}_MANIFEST"])
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        expected = manifest.get("artifact_digest")
        actual = hashlib.sha256(js_path.read_bytes()).hexdigest()
        if not expected or actual != expected:
            raise ValueError(
                f"{js_path}: artifact_digest mismatch against {manifest_path.name}: expected {expected!r}, got {actual!r}"
            )

    feed_override = os.environ.get("CAVETTO_DEV_FEED_XML")
    if not feed_override:
        welcome = ROOT / "apps/foundation/welcome.xml"
        if welcome.is_file():
            env_map["CAVETTO_DEV_WELCOME_XML"] = str(welcome.resolve())
    else:
        # Keep an explicit override across build steps even when its input is missing.
        env_map["CAVETTO_DEV_FEED_XML"] = str(Path(feed_override).resolve())
    return env_map


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out-dir", default="target/dev-sm-bundles")
    ap.add_argument("--release", action="store_true")
    ap.add_argument("--github-env", action="store_true")
    args = ap.parse_args()

    release = args.release or os.environ.get("CAVETTO_MOBILE_PROFILE", "debug") == "release"
    env_map = build_all(Path(args.out_dir), release=release, rebuild=True)
    lines = [f"{k}={v}" for k, v in env_map.items()]
    if args.github_env:
        gh_env = os.environ.get("GITHUB_ENV")
        if not gh_env:
            raise SystemExit("GITHUB_ENV not set")
        with open(gh_env, "a", encoding="utf-8") as fh:
            for line in lines:
                fh.write(line + "\n")
    for line in lines:
        print(line)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
