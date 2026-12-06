#!/usr/bin/env python3
"""Build minified Production benchmark JS bundles and compile each into standalone Hermes .hbc."""

import argparse
import os
import platform
import subprocess
import sys
from pathlib import Path

FRAMEWORKS = ("solid", "svelte", "vue", "react")


def compile_all(out_dir: Path, compiler_bin: str | None = None) -> dict[str, Path]:
    subprocess.check_call(["node", "tools/build_bench.mjs"])
    out_dir.mkdir(parents=True, exist_ok=True)

    exe_suffix = ".exe" if os.name == "nt" else ""
    if compiler_bin is None:
        release_bin = Path(f"target/release/compile-hbc{exe_suffix}")
        debug_bin = Path(f"target/debug/compile-hbc{exe_suffix}")
        if not release_bin.is_file() and not debug_bin.is_file():
            subprocess.check_call(
                ["cargo", "build", "-p", "gpui-hermes-live-spike", "--bin", "compile-hbc", "--release"]
            )
        compiler_bin = str(release_bin if release_bin.is_file() else debug_bin)

    built: dict[str, Path] = {}
    for fw in FRAMEWORKS:
        js_path = Path("dist") / f"bench-{fw}.prod.js"
        hbc_path = out_dir / f"bench-{fw}.hbc"
        subprocess.check_call([compiler_bin, str(js_path), str(hbc_path), fw])
        assert hbc_path.is_file() and hbc_path.stat().st_size > 0, f"Missing compiled {hbc_path}"
        built[fw] = hbc_path
        print(f"BENCH_HBC_READY:fw={fw}:js_bytes={js_path.stat().st_size}:hbc_bytes={hbc_path.stat().st_size}:path={hbc_path}")
    return built


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out-dir", default="target/bench-hbc")
    ap.add_argument("--compiler", default=None)
    args = ap.parse_args()
    compile_all(Path(args.out_dir), args.compiler)
    return 0


if __name__ == "__main__":
    sys.exit(main())
