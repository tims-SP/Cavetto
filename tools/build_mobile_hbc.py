#!/usr/bin/env python3
"""Prepare debug JS and manifests or legacy HBC for the mobile Dev Host."""

import argparse
import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

BUNDLES = [
    ("solid", "dist/settings-solid.debug.js", "CAVETTO_DEV_SOLID_HBC"),
    ("uikit", "dist/uikit-showcase.debug.js", "CAVETTO_DEV_UIKIT_HBC"),
]


def build_all(out_dir: Path, release: bool = False, engine: str = "spidermonkey") -> dict[str, str]:
    if engine not in ("spidermonkey", "hermes"):
        raise ValueError(f"Unknown mobile engine: {engine}")
    out_dir.mkdir(parents=True, exist_ok=True)
    env_map: dict[str, str] = {}
    bundles = list(BUNDLES)
    if engine == "spidermonkey":
        feed = Path(os.environ.get("CAVETTO_DEV_FEED_XML", "apps/foundation/welcome.xml"))
        env_map["CAVETTO_DEV_FEED_XML"] = str(feed.resolve(strict=True))
        for key, name in [("SHELL", "shell"), ("READER", "feed-reader"),
                          ("BOARD", "staging-board"), ("FILES", "file-manager")]:
            bundles.append((name, f"dist/{name}.debug.js", f"CAVETTO_DEV_{key}_HBC"))
    for name, src, env_key in bundles:
        src_path = Path(src)
        if not src_path.is_file():
            raise FileNotFoundError(f"Missing JS bundle {src_path}; run `node tools/build.mjs --all --profile=debug` first")
        if engine == "spidermonkey":
            manifest = Path(src + ".manifest.json")
            expected = json.loads(manifest.read_text())["artifact_digest"]
            if hashlib.sha256(src_path.read_bytes()).hexdigest() != expected:
                raise ValueError(f"Source digest mismatch in {manifest}")
            env_map[env_key.removesuffix("_HBC") + "_JS"] = str(src_path.resolve())
            env_map[env_key.removesuffix("_HBC") + "_MANIFEST"] = str(manifest.resolve())
            continue
        dst_path = (out_dir / f"{name}.hbc").resolve()
        cmd = [
            "cargo",
            "run",
            "--locked",
            "-p",
            "cavetto-hermes-bridge",
            "--bin",
            "compile-hbc",
            "--",
            str(src_path),
            str(dst_path),
        ]
        if release:
            cmd.append("--release")
        subprocess.check_call(cmd)
        assert dst_path.is_file() and dst_path.stat().st_size > 0, f"Empty HBC: {dst_path}"
        env_map[env_key] = str(dst_path)
    return env_map


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--engine", choices=["hermes", "spidermonkey"], default="spidermonkey")
    ap.add_argument("--out-dir", default="target/dev-hbc")
    ap.add_argument("--release", action="store_true")
    ap.add_argument("--github-env", action="store_true")
    args = ap.parse_args()

    env_map = build_all(Path(args.out_dir), release=args.release, engine=args.engine)
    if args.github_env and os.environ.get("GITHUB_ENV"):
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as fh:
            for k, v in env_map.items():
                fh.write(f"{k}={v}\n")
    for k, v in env_map.items():
        print(f"{k}={v}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
