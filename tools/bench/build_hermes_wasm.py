#!/usr/bin/env python3
"""Reproducibly build the pinned Hermes Emscripten WASM module (`hermes.js` + `hermes.wasm`).

Builds from upstream `facebook/hermes` at the pinned commit shared with `expo/ibex`
(`d412d3bd851278712c20cca25d094e32641a0465`, HBC v99) using `emsdk`, links
`platforms/web/hermes-wasm/hermes_wasm_bridge.cpp`, and writes a SHA-256
provenance manifest (`target/hermes-wasm/manifest.json`).
"""

import argparse
import datetime
import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
MATRIX_SPEC_PATH = REPO_ROOT / "tools" / "matrix_spec.json"
_MATRIX_HERMES = json.loads(MATRIX_SPEC_PATH.read_text(encoding="utf-8"))["hermes_engine"]

HERMES_REPO = _MATRIX_HERMES["upstream_repo"]
PINNED_HERMES_COMMIT = _MATRIX_HERMES["source_commit"]
HERMES_VERSION = _MATRIX_HERMES["source_version"]
BYTECODE_VERSION = int(_MATRIX_HERMES["bytecode_version"])
PINNED_EMSDK_VERSION = _MATRIX_HERMES["emscripten_sdk_version"]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def ensure_hermes_source(src_dir: Path, commit: str) -> None:
    if not (src_dir / ".git").exists():
        src_dir.mkdir(parents=True, exist_ok=True)
        subprocess.check_call(["git", "-C", str(src_dir), "init"])
        subprocess.check_call(["git", "-C", str(src_dir), "remote", "add", "origin", HERMES_REPO])
    head = subprocess.run(
        ["git", "-C", str(src_dir), "rev-parse", "--verify", "HEAD^{commit}"],
        capture_output=True,
        text=True,
    )
    if head.returncode == 0 and head.stdout.strip() == commit:
        return
    subprocess.check_call(["git", "-C", str(src_dir), "fetch", "--depth=1", "--no-tags", "origin", commit])
    resolved = subprocess.check_output(
        ["git", "-C", str(src_dir), "rev-parse", "--verify", f"{commit}^{{commit}}"],
        text=True,
    ).strip()
    assert resolved == commit, f"Hermes commit mismatch: {resolved} != {commit}"
    subprocess.check_call(["git", "-C", str(src_dir), "checkout", "--force", commit])
    subprocess.check_call(["git", "-C", str(src_dir), "clean", "-ffdx"])


def patch_serial_executor_for_single_thread_wasm(src_dir: Path) -> None:
    se_path = src_dir / "lib" / "Support" / "SerialExecutor.cpp"
    text = se_path.read_text(encoding="utf-8")
    marker = "CAVETTO_SINGLE_THREAD_WASM_EXECUTOR"
    if marker in text:
        return
    old_dtor = """SerialExecutor::~SerialExecutor() {
  // Tell the worker thread to stop, then wait for it to do so."""
    new_dtor = f"""// {marker}
#if defined(__EMSCRIPTEN__) && !defined(__EMSCRIPTEN_PTHREADS__)
SerialExecutor::~SerialExecutor() {{
  while (!tasks_.empty()) {{
    auto t = std::move(tasks_.front());
    tasks_.pop_front();
    t();
  }}
}}
void SerialExecutor::add(llvh::unique_function<void()> task) {{
  task();
}}
void SerialExecutor::run() {{}}
#else
SerialExecutor::~SerialExecutor() {{
  // Tell the worker thread to stop, then wait for it to do so."""
    assert old_dtor in text, "Unexpected SerialExecutor.cpp format"
    text = text.replace(old_dtor, new_dtor, 1)
    old_end = """} // namespace hermes"""
    new_end = """#endif
} // namespace hermes"""
    assert old_end in text, "Unexpected SerialExecutor.cpp footer"
    text = text.replace(old_end, new_end, 1)
    se_path.write_text(text, encoding="utf-8")


def find_emcc_env(emsdk_dir: Path | None) -> dict[str, str]:
    env = os.environ.copy()
    if shutil.which("emcc"):
        return env
    candidates = []
    if emsdk_dir:
        candidates.append(emsdk_dir)
    if env.get("EMSDK"):
        candidates.append(Path(env["EMSDK"]))
    candidates.extend([
        Path.home() / ".local" / "emsdk",
        Path("/opt/emsdk"),
        Path("/usr/local/emsdk"),
    ])
    for cand in candidates:
        emsdk_env = cand / "emsdk_env.sh"
        if emsdk_env.is_file():
            out = subprocess.check_output(
                ["bash", "-lc", f'source "{emsdk_env}" >/dev/null 2>&1 && env -0'],
            )
            parsed = {}
            for item in out.split(b"\0"):
                if b"=" in item:
                    k, v = item.split(b"=", 1)
                    parsed[k.decode("utf-8", "ignore")] = v.decode("utf-8", "ignore")
            return parsed
    raise SystemExit("emcc / emsdk not found; pass --emsdk-dir or source emsdk_env.sh")


def build_hermes_wasm(
    src_dir: Path,
    build_root: Path,
    out_dir: Path,
    emsdk_dir: Path | None,
    jobs: int,
    force: bool,
    enable_debugger: bool = False,
) -> Path:
    out_dir.mkdir(parents=True, exist_ok=True)
    manifest_path = out_dir / "manifest.json"
    bridge_cpp = Path("platforms/web/hermes-wasm/hermes_wasm_bridge.cpp").resolve()
    common_hpp = (REPO_ROOT / "crates" / "cavetto-hermes-bridge" / "include" / "cavetto_hermes_common.hpp").resolve()
    bridge_sha = sha256_file(bridge_cpp)
    common_sha = sha256_file(common_hpp)

    if (
        not force
        and manifest_path.is_file()
        and (out_dir / "hermes.js").is_file()
        and (out_dir / "hermes.wasm").is_file()
    ):
        try:
            prev = json.loads(manifest_path.read_text(encoding="utf-8"))
            if (
                prev.get("hermes_source_commit") == PINNED_HERMES_COMMIT
                and prev.get("vm_mode") == "full"
                and prev.get("enable_debugger", False) == enable_debugger
                and prev.get("bridge_cpp_sha256") == bridge_sha
                and prev.get("common_hpp_sha256") == common_sha
                and prev.get("hermes_js_sha256") == sha256_file(out_dir / "hermes.js")
                and prev.get("hermes_wasm_sha256") == sha256_file(out_dir / "hermes.wasm")
            ):
                print(f"HERMES_WASM_CACHED:{out_dir} wasm_sha256={prev['hermes_wasm_sha256']}")
                return manifest_path
        except Exception:
            pass

    env = find_emcc_env(emsdk_dir)
    ensure_hermes_source(src_dir, PINNED_HERMES_COMMIT)
    patch_serial_executor_for_single_thread_wasm(src_dir)

    generator = ["-G", "Ninja"] if shutil.which("ninja", path=env.get("PATH")) else ["-G", "Unix Makefiles"]

    # 1. Host tools (`hermesc` + `ImportHostCompilers.cmake`)
    host_build = build_root / f"host-{platform.system().lower()}-{platform.machine().lower()}"
    hermesc_exe = ".exe" if platform.system() == "Windows" else ""
    if not (host_build / "bin" / f"hermesc{hermesc_exe}").is_file():
        if not (host_build / "ImportHostCompilers.cmake").is_file():
            host_cmake = [
                "cmake",
                "-S", str(src_dir),
                "-B", str(host_build),
                *generator,
                "-DCMAKE_BUILD_TYPE=Release",
                "-DHERMES_ENABLE_TEST_SUITE=false",
                "-DHERMES_UNICODE_LITE=true",
                "-DHERMES_ENABLE_INTL=false",
                "-DHAVE_CXX_ATOMICS_WITHOUT_LIB=ON",
                "-DHAVE_CXX_ATOMICS64_WITHOUT_LIB=ON",
            ]
            if platform.system() == "Darwin":
                arch = "arm64" if platform.machine().lower() in ("arm64", "aarch64") else "x86_64"
                host_cmake.extend([
                    "-DCMAKE_OSX_SYSROOT=macosx",
                    f"-DCMAKE_OSX_ARCHITECTURES={arch}",
                    "-DCMAKE_OSX_DEPLOYMENT_TARGET=12.0",
                ])
            subprocess.check_call(host_cmake, env=env)
        subprocess.check_call(["cmake", "--build", str(host_build), "--target", "hermesc", "-j", str(jobs)], env=env)

    # 2. Emscripten static Full Hermes VM (JS compiler + HBC) + JSI libraries
    wasm_build = build_root / ("emscripten-wasm-full-debug" if enable_debugger else "emscripten-wasm-full")
    cmake_flags = [
        "-DCMAKE_BUILD_TYPE=Release",
        "-DHERMESVM_ALLOW_CONCURRENT_GC=OFF",
        "-DHERMESVM_EXCEPTION_ON_OOM=true",
        "-DHERMES_ENABLE_RTTI=true",
        f"-DHERMES_ENABLE_DEBUGGER={'true' if enable_debugger else 'false'}",
        "-DHERMES_BUILD_SHARED_JSI=false",
        "-DHERMES_ENABLE_TEST_SUITE=false",
        "-DHERMES_ENABLE_WASM_INTRINSICS=false",
        "-DHERMES_UNICODE_LITE=true",
        "-DHERMES_ENABLE_INTL=false",
        "-DCMAKE_CXX_FLAGS=-include type_traits -include exception -include cstdint",
        f"-DIMPORT_HOST_COMPILERS={(host_build / 'ImportHostCompilers.cmake').resolve()}",
    ]
    subprocess.check_call(
        ["emcmake", "cmake", "-S", str(src_dir), "-B", str(wasm_build), *generator, *cmake_flags],
        env=env,
    )
    subprocess.check_call(
        ["cmake", "--build", str(wasm_build), "--target", "hermesvm_a", "jsi", "-j", str(jobs)],
        env=env,
    )

    # Locate built static libraries in wasm_build
    def find_archive(name: str) -> Path:
        hits = sorted(wasm_build.rglob(name))
        assert hits, f"Could not find {name} under {wasm_build}"
        return hits[0]

    hermes_a = find_archive("libhermesvm_a.a")
    jsi_a = find_archive("libjsi.a")
    # Collect transitive Hermes static archives produced in wasm_build
    extra_archives = []
    for cand in sorted(wasm_build.rglob("lib*.a")):
        if cand in (hermes_a, jsi_a):
            continue
        lower = cand.name.lower()
        if "test" in lower or "gtest" in lower or "hermesvmlean" in lower:
            continue
        extra_archives.append(str(cand))

    # 3. Link hermes_wasm_bridge.cpp -> out_dir/hermes.js + out_dir/hermes.wasm
    exported_fns = [
        "_cavetto_hermes_wasm_build_info",
        "_cavetto_hermes_wasm_create",
        "_cavetto_hermes_wasm_destroy",
        "_cavetto_hermes_wasm_eval_hbc",
        "_cavetto_hermes_wasm_eval_source",
        "_cavetto_hermes_wasm_call_global",
        "_cavetto_hermes_wasm_dispatch_events",
        "_cavetto_hermes_wasm_call_step",
        "_cavetto_hermes_wasm_fire_timer",
        "_cavetto_hermes_wasm_fire_raf",
        "_cavetto_hermes_wasm_heap_stats",
        "_cavetto_hermes_wasm_collect_garbage",
        "_cavetto_hermes_wasm_debugger_is_supported",
        "_cavetto_hermes_wasm_debugger_set_mode",
        "_cavetto_hermes_wasm_debugger_is_paused",
        "_cavetto_hermes_wasm_debugger_take_last_pause",
        "_cavetto_hermes_wasm_debugger_trigger_async_pause",
        "_cavetto_hermes_wasm_debugger_set_breakpoint",
        "_cavetto_hermes_wasm_debugger_resume",
        "_malloc",
        "_free",
    ]
    emcc_flags = [
        "-O3",
        "-std=c++17",
        "-fexceptions",
        f'-DCAVETTO_HERMES_COMMIT="{PINNED_HERMES_COMMIT}"',
        *(["-DHERMES_ENABLE_DEBUGGER=1"] if enable_debugger else []),
        "-I", str((REPO_ROOT / "crates" / "cavetto-hermes-bridge" / "include").resolve()),
        "-I", str((src_dir / "API").resolve()),
        "-I", str((src_dir / "API" / "jsi").resolve()),
        "-I", str((src_dir / "public").resolve()),
        "-I", str((src_dir / "include").resolve()),
        "-s", "WASM=1",
        "-s", "MODULARIZE=1",
        "-s", "EXPORT_ES6=1",
        "-s", "EXPORT_NAME=CreateCavettoHermesWasm",
        "-s", "ALLOW_MEMORY_GROWTH=1",
        "-s", "INITIAL_MEMORY=33554432",
        "-s", "MAXIMUM_MEMORY=1073741824",
        "-s", "STACK_SIZE=2097152",
        "-s", "NO_DISABLE_EXCEPTION_CATCHING=1",
        "-s", f"EXPORTED_FUNCTIONS={json.dumps(exported_fns)}",
        "-s", 'EXPORTED_RUNTIME_METHODS=["ccall","cwrap","UTF8ToString","stringToUTF8","HEAPU8"]',
    ]
    out_js = out_dir / "hermes.js"
    cmd = [
        "em++",
        str(bridge_cpp),
        str(hermes_a),
        str(jsi_a),
        *extra_archives,
        *emcc_flags,
        "-o",
        str(out_js),
    ]
    subprocess.check_call(cmd, env=env)

    out_wasm = out_dir / "hermes.wasm"
    assert out_js.is_file() and out_wasm.is_file(), "em++ did not produce hermes.js + hermes.wasm"

    emcc_ver = subprocess.check_output(["em++", "--version"], env=env, text=True).splitlines()[0].strip()
    manifest = {
        "schema": "cavetto-hermes-wasm-manifest/v1",
        "hermes_repo": HERMES_REPO,
        "hermes_source_commit": PINNED_HERMES_COMMIT,
        "hermes_version": HERMES_VERSION,
        "vm_mode": "full",
        "eval_source_supported": True,
        "bytecode_version": BYTECODE_VERSION,
        "enable_debugger": enable_debugger,
        "emscripten_sdk_target": PINNED_EMSDK_VERSION,
        "emcc_version": emcc_ver,
        "cmake_flags": cmake_flags,
        "emcc_flags": emcc_flags,
        "bridge_cpp": "platforms/web/hermes-wasm/hermes_wasm_bridge.cpp",
        "bridge_cpp_sha256": bridge_sha,
        "common_hpp": "crates/cavetto-hermes-bridge/include/cavetto_hermes_common.hpp",
        "common_hpp_sha256": common_sha,
        "hermes_js": str(out_js),
        "hermes_js_bytes": out_js.stat().st_size,
        "hermes_js_sha256": sha256_file(out_js),
        "hermes_wasm": str(out_wasm),
        "hermes_wasm_bytes": out_wasm.stat().st_size,
        "hermes_wasm_sha256": sha256_file(out_wasm),
        "built_at_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
    }
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(
        f"HERMES_WASM_BUILT:commit={PINNED_HERMES_COMMIT[:12]}:debug={enable_debugger}:wasm_bytes={manifest['hermes_wasm_bytes']}:wasm_sha256={manifest['hermes_wasm_sha256']}"
    )
    return manifest_path


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--src-dir", default=".hermes-source")
    ap.add_argument("--build-root", default="target/hermes-wasm-build")
    ap.add_argument("--out-dir", default="target/hermes-wasm")
    ap.add_argument("--emsdk-dir", default=None)
    ap.add_argument("--jobs", type=int, default=min(os.cpu_count() or 4, 8))
    ap.add_argument("--force", action="store_true")
    ap.add_argument("--enable-debugger", action="store_true")
    args = ap.parse_args()

    build_hermes_wasm(
        Path(args.src_dir),
        Path(args.build_root),
        Path(args.out_dir),
        Path(args.emsdk_dir) if args.emsdk_dir else None,
        args.jobs,
        args.force,
        args.enable_debugger,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
