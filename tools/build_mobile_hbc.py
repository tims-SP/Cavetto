#!/usr/bin/env python3
"""Compile debug JS bundles into HBC v99 files for mobile (iOS & Android) dev apps."""

import argparse
import os
import subprocess
import sys
from pathlib import Path

BUNDLES = [
    ("solid", "dist/settings-solid.debug.js", "CAVETTO_DEV_SOLID_HBC"),
    ("svelte", "dist/settings-svelte.debug.js", "CAVETTO_DEV_SVELTE_HBC"),
    ("vue", "dist/settings-vue.debug.js", "CAVETTO_DEV_VUE_HBC"),
    ("react", "dist/settings-react.debug.js", "CAVETTO_DEV_REACT_HBC"),
    ("uikit", "dist/uikit-showcase.debug.js", "CAVETTO_DEV_UIKIT_HBC"),
]


def build_all(out_dir: Path, release: bool = False) -> dict[str, str]:
    out_dir.mkdir(parents=True, exist_ok=True)
    env_map: dict[str, str] = {}
    for name, src, env_key in BUNDLES:
        src_path = Path(src)
        if not src_path.is_file():
            raise FileNotFoundError(f"Missing JS bundle {src_path}; run `node tools/build.mjs --all --profile=debug` first")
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
    ap.add_argument("--out-dir", default="target/dev-hbc")
    ap.add_argument("--release", action="store_true")
    ap.add_argument("--github-env", action="store_true")
    args = ap.parse_args()

    env_map = build_all(Path(args.out_dir), release=args.release)
    if args.github_env and os.environ.get("GITHUB_ENV"):
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as fh:
            for k, v in env_map.items():
                fh.write(f"{k}={v}\n")
    for k, v in env_map.items():
        print(f"{k}={v}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
