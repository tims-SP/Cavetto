#!/usr/bin/env python3
"""Build all browser & Native Hermes benchmark artifacts (JS, HBC v99, GPUI Web WASM, and Hermes WASM)
and stage `target/browser-bench-site/` with a SHA-256 provenance manifest."""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

FRAMEWORKS = ("solid", "svelte", "vue", "react")
WORKLOAD_MODULES = (
    ("b1_micro", "benchmarks/browser/b1_micro.js"),
    ("b2_matched_and_reorder", "benchmarks/browser/b2_matched_and_reorder.js"),
    ("b4_animation", "benchmarks/browser/b4_animation.js"),
    ("t5_stress", "benchmarks/browser/t5_stress.js"),
)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_hbc_v99(path: Path) -> None:
    raw = path.read_bytes()
    assert len(raw) >= 16, f"{path}: HBC file too small ({len(raw)} bytes)"
    assert raw[:4] == b"\xc6\x1f\xbc\x03", f"{path}: invalid HBC magic {raw[:4].hex()}"
    ver = int.from_bytes(raw[8:12], "little")
    assert ver == 99, f"{path}: expected HBC v99, got {ver}"


def generate_t5_ladder_js(out_js: Path, target_js_bytes: int) -> None:
    """Generate valid JS with bounded function count and large unique string tables so hermesc -O compiles fast into large HBC v99."""
    out_js.parent.mkdir(parents=True, exist_ok=True)
    num_fns = 128
    per_fn_bytes = max(1024, target_js_bytes // num_fns)
    # Build ~2 KiB unique string segments per entry so string deduplication cannot collapse the HBC payload
    lines = ["globalThis.__cavettoLadderAcc=0;\n"]
    seg_len = 1024
    base_pad = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_-" * 16  # 1024 chars
    for fn_idx in range(num_fns):
        lines.append(f"function _lfn{fn_idx}(k){{var a=[")
        written = 0
        chunk_idx = 0
        parts = []
        while written < per_fn_bytes:
            tag = f"L{fn_idx}_{chunk_idx}_"
            lit = tag + base_pad[: max(64, seg_len - len(tag))]
            parts.append(f"'{lit}'")
            written += len(lit) + 3
            chunk_idx += 1
        lines.append(",".join(parts))
        lines.append("];return a[k%a.length].length+a.length;}\n")
    lines.append("for(var _i=0;_i<128;_i++){globalThis.__cavettoLadderAcc=(globalThis.__cavettoLadderAcc+globalThis['_lfn'+_i](_i))&0x7fffffff;}\n")
    lines.append("globalThis.__cavettoLadderResult=function(){return {modules:128,acc:globalThis.__cavettoLadderAcc};};\n")
    out_js.write_text("".join(lines), encoding="utf-8")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--site-dir", default="target/browser-bench-site")
    ap.add_argument("--hermes-wasm-dir", default="target/hermes-wasm")
    ap.add_argument("--skip-gpui-web", action="store_true")
    ap.add_argument("--skip-hermes-wasm", action="store_true")
    ap.add_argument("--skip-native-hermes", action="store_true")
    ap.add_argument("--ladder-mb", default="1,10", help="Comma-separated JS sizes in MiB for T5.3 HBC ladder")
    args = ap.parse_args()

    site_dir = Path(args.site_dir)
    site_dir.mkdir(parents=True, exist_ok=True)
    bundles_dir = site_dir / "bundles"
    hbc_dir = site_dir / "hbc"
    ladder_dir = site_dir / "ladder"
    bundles_dir.mkdir(parents=True, exist_ok=True)
    hbc_dir.mkdir(parents=True, exist_ok=True)
    ladder_dir.mkdir(parents=True, exist_ok=True)

    # 1. Build 4 framework production bundles (`dist/bench-{fw}.prod.js`)
    subprocess.check_call(["node", "tools/build_bench.mjs"])

    # 2. Bundle browser benchmark modules with identical production esbuild settings (ES2020 IIFE)
    dist_browser = Path("dist/browser-bench")
    dist_browser.mkdir(parents=True, exist_ok=True)
    esbuild_bin = Path("node_modules/.bin/esbuild")
    for mod_id, entry in WORKLOAD_MODULES:
        out_js = dist_browser / f"{mod_id}.prod.js"
        subprocess.check_call([
            str(esbuild_bin),
            entry,
            "--bundle",
            "--format=iife",
            "--platform=neutral",
            "--target=es2020",
            "--minify",
            f"--outfile={out_js}",
        ])
        shutil.copy2(out_js, bundles_dir / f"{mod_id}.prod.js")

    for fw in FRAMEWORKS:
        src = Path("dist") / f"bench-{fw}.prod.js"
        shutil.copy2(src, bundles_dir / f"bench-{fw}.prod.js")

    # 3. Build native compile-hbc & native-hermes-bench in Release
    if not args.skip_native_hermes:
        subprocess.check_call([
            "cargo", "build", "-p", "cavetto-hermes-bridge",
            "--bin", "compile-hbc", "--bin", "native-hermes-bench", "--release",
        ])
    else:
        subprocess.check_call([
            "cargo", "build", "-p", "cavetto-hermes-bridge",
            "--bin", "compile-hbc", "--release",
        ])

    exe = ".exe" if os.name == "nt" else ""
    compile_hbc = str(Path(f"target/release/compile-hbc{exe}").resolve())

    # 4. Compile all JS bundles to HBC v99 (--release => hermesc -O)
    artifacts: dict[str, dict] = {}
    all_targets = [(f"bench-{fw}", bundles_dir / f"bench-{fw}.prod.js") for fw in FRAMEWORKS] + [
        (mod_id, bundles_dir / f"{mod_id}.prod.js") for mod_id, _ in WORKLOAD_MODULES
    ]
    for name, js_path in all_targets:
        hbc_path = hbc_dir / f"{name}.hbc"
        subprocess.check_call([compile_hbc, str(js_path), str(hbc_path), "--release"])
        verify_hbc_v99(hbc_path)
        artifacts[name] = {
            "js_file": f"bundles/{js_path.name}",
            "js_bytes": js_path.stat().st_size,
            "js_sha256": sha256_file(js_path),
            "hbc_file": f"hbc/{hbc_path.name}",
            "hbc_bytes": hbc_path.stat().st_size,
            "hbc_sha256": sha256_file(hbc_path),
            "bytecode_version": 99,
        }

    # 5. Generate T5.3 HBC size ladder
    ladder_entries = []
    for raw_mb in [x.strip() for x in args.ladder_mb.split(",") if x.strip()]:
        mb = int(raw_mb)
        l_js = ladder_dir / f"ladder_{mb}mb.js"
        l_hbc = ladder_dir / f"ladder_{mb}mb.hbc"
        if not l_hbc.is_file():
            generate_t5_ladder_js(l_js, mb * 1024 * 1024)
            subprocess.check_call([compile_hbc, str(l_js), str(l_hbc), "--release"])
            verify_hbc_v99(l_hbc)
        ladder_entries.append({
            "label": f"{mb}MiB_src",
            "target_src_mib": mb,
            "js_file": f"ladder/{l_js.name}",
            "js_bytes": l_js.stat().st_size if l_js.is_file() else 0,
            "hbc_file": f"ladder/{l_hbc.name}",
            "hbc_bytes": l_hbc.stat().st_size,
            "hbc_sha256": sha256_file(l_hbc),
        })

    # 6. Build GPUI Web WASM (`cavetto-bench-web`)
    gpui_web_info = None
    if not args.skip_gpui_web:
        subprocess.check_call([
            "cargo", "build", "-p", "cavetto-bench-web", "--target", "wasm32-unknown-unknown", "--release"
        ])
        wasm_in = Path("target/wasm32-unknown-unknown/release/cavetto_bench_web.wasm")
        subprocess.check_call(["wasm-bindgen", "--target", "web", "--out-dir", str(site_dir), str(wasm_in)])
        wasm_opt = shutil.which("wasm-opt")
        if wasm_opt:
            bg = site_dir / "cavetto_bench_web_bg.wasm"
            subprocess.check_call([wasm_opt, "-Oz", str(bg), "-o", str(bg)])
        gpui_web_info = {
            "js": "cavetto_bench_web.js",
            "wasm": "cavetto_bench_web_bg.wasm",
            "wasm_bytes": (site_dir / "cavetto_bench_web_bg.wasm").stat().st_size,
            "wasm_sha256": sha256_file(site_dir / "cavetto_bench_web_bg.wasm"),
        }

    # 7. Stage Hermes WASM if built
    hermes_wasm_manifest = None
    hw_dir = Path(args.hermes_wasm_dir)
    if not args.skip_hermes_wasm and (hw_dir / "hermes.js").is_file() and (hw_dir / "hermes.wasm").is_file():
        shutil.copy2(hw_dir / "hermes.js", site_dir / "hermes.js")
        shutil.copy2(hw_dir / "hermes.wasm", site_dir / "hermes.wasm")
        if (hw_dir / "manifest.json").is_file():
            hermes_wasm_manifest = json.loads((hw_dir / "manifest.json").read_text(encoding="utf-8"))
            shutil.copy2(hw_dir / "manifest.json", site_dir / "hermes-wasm-manifest.json")

    # 8. Copy HTML runners
    shutil.copy2(Path("platforms/web/browser-bench.html"), site_dir / "browser-bench.html")
    shutil.copy2(Path("platforms/web/bench-index.html"), site_dir / "bench-index.html")

    git_sha = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    manifest = {
        "schema": "cavetto-browser-bench-site/v1",
        "git_sha": git_sha,
        "artifacts": artifacts,
        "t5_ladder": ladder_entries,
        "gpui_web": gpui_web_info,
        "hermes_wasm": hermes_wasm_manifest,
    }
    (site_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"BROWSER_BENCH_SITE_READY:{site_dir}:artifacts={len(artifacts)}:hermes_wasm={bool(hermes_wasm_manifest)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
