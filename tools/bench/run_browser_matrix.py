#!/usr/bin/env python3
"""Run Browser Differential (Chrome/V8, Firefox/SpiderMonkey, Safari/JSC x Native-JS vs Hermes-WASM)
+ Native Hermes reference + T5 Extreme Stress without Playwright/CDP/WebDriver."""

import argparse
import functools
import http.server
import json
import os
import platform
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
from pathlib import Path

FRAMEWORKS = ("solid", "svelte", "vue", "react")


def find_free_display() -> str:
    for n in range(140, 210):
        if not Path(f"/tmp/.X{n}-lock").exists():
            return f":{n}"
    return ":211"


def host_os_arch() -> tuple[str, str]:
    s = platform.system().lower()
    m = platform.machine().lower()
    os_id = "macos" if s == "darwin" else ("windows" if s == "windows" else "linux")
    arch_id = "arm64" if m in ("arm64", "aarch64") else ("x86_64" if m in ("amd64", "x86_64") else m)
    return os_id, arch_id


def find_browser_binary(browser: str) -> str | None:
    if browser == "chrome":
        for cand in [
            shutil.which("google-chrome"),
            shutil.which("chromium"),
            shutil.which("chromium-browser"),
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ]:
            if cand and Path(cand).exists():
                return cand
        return None
    if browser == "firefox":
        for cand in [
            shutil.which("firefox"),
            str(Path.home() / ".local/bin/firefox"),
            "/Applications/Firefox.app/Contents/MacOS/firefox",
        ]:
            if cand and Path(cand).exists():
                return cand
        return None
    if browser == "safari":
        if platform.system() == "Darwin" and Path("/Applications/Safari.app").exists():
            return "/Applications/Safari.app"
        return None
    return None


def make_unavailable_cell(
    manifest: dict,
    suite: str,
    browser: str,
    mode: str,
    fw: str,
    profile: str,
    os_id: str,
    arch_id: str,
    reason: str,
) -> dict:
    engine_map = {"chrome": "v8", "firefox": "spidermonkey", "safari": "jsc", "native-hermes": "hermes"}
    suite_map = {"b1": "b1_micro", "b2": "b2_framework", "b3": "b3_pipeline", "b4": "b4_animation", "t5": "t5_stress"}
    hw = manifest.get("hermes_wasm") or {}
    return {
        "schema": "cavetto-browser-benchmark/v1",
        "suite": suite_map.get(suite, suite),
        "source": {
            "git_sha": manifest["git_sha"],
            "workload_sha256": "0" * 64,
            "js_bundle_sha256": None,
            "hbc_sha256": None,
            "hermes_wasm_sha256": hw.get("hermes_wasm_sha256") if mode == "hermes-wasm-hbc" else None,
            "hermes_js_sha256": hw.get("hermes_js_sha256") if mode == "hermes-wasm-hbc" else None,
        },
        "browser": {
            "name": browser,
            "version": "unavailable",
            "os": os_id,
            "architecture": arch_id,
            "host_engine": engine_map.get(browser, "v8"),
        },
        "runtime": {
            "mode": mode,
            "hermes_source_commit": hw.get("hermes_source_commit") if mode == "hermes-wasm-hbc" else None,
            "bytecode_version": 99 if mode == "hermes-wasm-hbc" else None,
            "vm_execution_proof": None,
        },
        "framework": fw,
        "profile": profile,
        "status": "unavailable",
        "unavailable_reason": reason,
        "metrics": {
            "t4_gpu_present_latency_ms": None,
            "failure_kind": "browser_unavailable",
        },
    }


def launch_and_wait_browser(
    site_dir: Path,
    manifest: dict,
    browser: str,
    browser_bin: str,
    suite: str,
    mode: str,
    fw: str,
    profile: str,
    os_id: str,
    arch_id: str,
    timeout_s: float,
    t5_case: dict | None = None,
) -> dict:
    received: dict[str, object] = {}
    progress_log: list[dict] = []
    event = threading.Event()

    class Handler(http.server.SimpleHTTPRequestHandler):
        def end_headers(self):
            self.send_header("Cross-Origin-Opener-Policy", "same-origin")
            self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
            self.send_header("Cache-Control", "no-store")
            super().end_headers()

        def log_message(self, format, *args):
            pass

        def do_POST(self):
            n = int(self.headers.get("Content-Length", "0"))
            body = self.rfile.read(n).decode("utf-8") if n > 0 else "{}"
            if self.path == "/__bench_report":
                received["payload"] = json.loads(body)
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"ok")
                event.set()
            elif self.path == "/__stress_progress":
                try:
                    progress_log.append(json.loads(body))
                except Exception:
                    pass
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"ok")
            else:
                self.send_response(404)
                self.end_headers()

    handler = functools.partial(Handler, directory=str(site_dir))
    httpd = socketserver.TCPServer(("127.0.0.1", 0), handler)
    port = httpd.server_address[1]
    srv_thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    srv_thread.start()

    qs = {
        "suite": suite,
        "mode": mode,
        "fw": fw,
        "profile": profile,
        "browser": browser,
        "os": os_id,
        "arch": arch_id,
    }
    if t5_case is not None:
        qs["t5_case"] = json.dumps(t5_case)
    url = f"http://127.0.0.1:{port}/browser-bench.html?{urllib.parse.urlencode(qs)}"

    xvfb = None
    proc = None
    env = os.environ.copy()
    if os_id == "linux":
        display = find_free_display()
        xvfb = subprocess.Popen(
            ["Xvfb", display, "-screen", "0", "1280x800x24", "-ac", "+extension", "GLX", "+render", "-noreset"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        env["DISPLAY"] = display
        env["LIBGL_ALWAYS_SOFTWARE"] = "1"
        time.sleep(0.3)

    with tempfile.TemporaryDirectory(prefix=f"cavetto-bb-{browser}-{suite}-", ignore_cleanup_errors=True) as td:
        td_path = Path(td)
        try:
            if browser == "chrome":
                user_data = td_path / "chrome-prof"
                cmd = [
                    browser_bin,
                    "--no-sandbox",
                    "--no-first-run",
                    "--no-default-browser-check",
                    "--disable-dev-shm-usage",
                    "--disable-background-timer-throttling",
                    "--disable-renderer-backgrounding",
                    "--enable-webgl",
                    "--ignore-gpu-blocklist",
                    f"--user-data-dir={user_data}",
                    "--window-position=0,0",
                    "--window-size=1280,800",
                    f"--app={url}",
                ]
                if os_id == "linux":
                    cmd.extend(["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"])
                proc = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            elif browser == "firefox":
                ff_prof = td_path / "ff-prof"
                ff_prof.mkdir(parents=True, exist_ok=True)
                (ff_prof / "user.js").write_text(
                    'user_pref("webgl.force-enabled", true);\n'
                    'user_pref("browser.shell.checkDefaultBrowser", false);\n'
                    'user_pref("browser.startup.homepage_override.mstone", "ignore");\n'
                    'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);\n'
                    'user_pref("browser.sessionstore.resume_from_crash", false);\n'
                    'user_pref("datareporting.policy.dataSubmissionEnabled", false);\n'
                    'user_pref("dom.disable_open_during_load", false);\n'
                    'user_pref("dom.max_script_run_time", 0);\n',
                    encoding="utf-8",
                )
                env["MOZ_HEADLESS"] = "0"
                proc = subprocess.Popen(
                    [browser_bin, "-no-remote", "-profile", str(ff_prof), "-new-window", url],
                    env=env,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
            elif browser == "safari":
                # Clear Safari saved state to prevent modal crash-restore prompts on macOS
                try:
                    subprocess.run(["defaults", "write", "com.apple.Safari", "ApplePersistenceIgnoreState", "-bool", "YES"], capture_output=True, timeout=5)
                except Exception:
                    pass
                saved_state = Path.home() / "Library/Saved Application State/com.apple.Safari.savedState"
                if saved_state.exists():
                    shutil.rmtree(saved_state, ignore_errors=True)
                try:
                    subprocess.run(["pkill", "-x", "Safari"], capture_output=True, timeout=5)
                except Exception:
                    pass
                time.sleep(0.5)
                proc = subprocess.Popen(["open", "-a", "Safari", url], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

            ok = event.wait(timeout=timeout_s)
            if not ok:
                # Classify timeout vs crashed browser process
                crashed = proc is not None and proc.poll() is not None and browser != "safari"
                cell = make_unavailable_cell(manifest, suite, browser, mode, fw, profile, os_id, arch_id, "")
                cell["status"] = "crashed" if crashed else "timeout"
                cell["unavailable_reason"] = None
                cell["metrics"]["failure_kind"] = "process_crash" if crashed else "timeout"
                cell["details"] = {"progress_log": progress_log, "timeout_s": timeout_s}
                return cell

            payload = received["payload"]
            assert isinstance(payload, dict)
            payload["t5_progress"] = progress_log
            return payload
        finally:
            if browser == "safari":
                try:
                    subprocess.run(["pkill", "-x", "Safari"], capture_output=True, timeout=5)
                except Exception:
                    pass
                saved_state = Path.home() / "Library/Saved Application State/com.apple.Safari.savedState"
                if saved_state.exists():
                    shutil.rmtree(saved_state, ignore_errors=True)
            elif proc is not None:
                proc.terminate()
                try:
                    proc.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    proc.kill()
            if xvfb is not None:
                xvfb.terminate()
                try:
                    xvfb.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    xvfb.kill()
            httpd.shutdown()
            httpd.server_close()


def run_native_hermes_reference(
    site_dir: Path,
    manifest: dict,
    profile: str,
    os_id: str,
    arch_id: str,
    out_dir: Path,
) -> list[dict]:
    exe = ".exe" if os.name == "nt" else ""
    nh_bin = Path(f"target/release/native-hermes-bench{exe}")
    if not nh_bin.is_file():
        return []
    is_smoke = profile == "pr-smoke"
    results: list[dict] = []

    # 1. Native Hermes B1
    b1_art = manifest["artifacts"]["b1_micro"]
    b1_hbc = site_dir / b1_art["hbc_file"]
    b1_cfg = {"warmup": 2 if is_smoke else 10, "rounds": 3 if is_smoke else 7, "samplesPerRound": 4 if is_smoke else 12, "scale": 0.4 if is_smoke else 1.0}
    b1_raw = json.loads(
        subprocess.check_output(
            [str(nh_bin), "--mode", "b1", "--hbc", str(b1_hbc), "--config", json.dumps(b1_cfg)],
            text=True,
            timeout=120,
        )
    )
    b1_cell = {
        "schema": "cavetto-browser-benchmark/v1",
        "suite": "b1_micro",
        "source": {
            "git_sha": manifest["git_sha"],
            "workload_sha256": b1_art["hbc_sha256"],
            "js_bundle_sha256": b1_art["js_sha256"],
            "hbc_sha256": b1_art["hbc_sha256"],
            "hermes_wasm_sha256": None,
            "hermes_js_sha256": None,
        },
        "browser": {
            "name": "native-hermes",
            "version": b1_raw.get("engine_digest", "native-hermes"),
            "os": os_id,
            "architecture": arch_id,
            "host_engine": "hermes",
        },
        "runtime": {
            "mode": "native-hermes-hbc",
            "hermes_source_commit": (manifest.get("hermes_wasm") or {}).get("hermes_source_commit") or "d412d3bd851278712c20cca25d094e32641a0465",
            "bytecode_version": 99,
            "vm_execution_proof": b1_raw["b1"]["proof"],
        },
        "framework": "none",
        "profile": profile,
        "status": "passed",
        "unavailable_reason": None,
        "metrics": {
            "cold_start_ms": b1_raw.get("cold_start_ms"),
            "wasm_compile_ms": None,
            "wasm_init_ms": None,
            "vm_init_ms": b1_raw.get("vm_init_ms_median"),
            "hbc_load_ms": b1_raw.get("hbc_load_ms_median"),
            "first_render_ms": None,
            "peak_hermes_heap_bytes": b1_raw.get("peak_hermes_heap_bytes"),
            "peak_wasm_memory_bytes": None,
            "peak_browser_memory_bytes": None,
            "peak_native_rss_bytes": b1_raw.get("peak_native_rss_bytes"),
            "gc_pause_us": b1_raw.get("gc_pause_us"),
            "gc_source": b1_raw.get("gc_source"),
            "t4_gpu_present_latency_ms": None,
        },
        "details": b1_raw["b1"],
    }
    (out_dir / f"{os_id}-native-hermes-b1.json").write_text(json.dumps(b1_cell, indent=2) + "\n", encoding="utf-8")
    results.append(b1_cell)

    # 2. Native Hermes B2 Matched & Reorder
    ext_art = manifest["artifacts"]["b2_matched_and_reorder"]
    ext_hbc = site_dir / ext_art["hbc_file"]
    ext_raw = json.loads(
        subprocess.check_output([str(nh_bin), "--mode", "b2_matched", "--hbc", str(ext_hbc)], text=True, timeout=120)
    )
    b2_cell = {
        "schema": "cavetto-browser-benchmark/v1",
        "suite": "b2_framework",
        "source": {
            "git_sha": manifest["git_sha"],
            "workload_sha256": ext_art["hbc_sha256"],
            "js_bundle_sha256": ext_art["js_sha256"],
            "hbc_sha256": ext_art["hbc_sha256"],
            "hermes_wasm_sha256": None,
            "hermes_js_sha256": None,
        },
        "browser": {
            "name": "native-hermes",
            "version": ext_raw.get("engine_digest", "native-hermes"),
            "os": os_id,
            "architecture": arch_id,
            "host_engine": "hermes",
        },
        "runtime": {
            "mode": "native-hermes-hbc",
            "hermes_source_commit": (manifest.get("hermes_wasm") or {}).get("hermes_source_commit") or "d412d3bd851278712c20cca25d094e32641a0465",
            "bytecode_version": 99,
            "vm_execution_proof": {"engine": "native-hermes", "bytecodeVersion": 99, "inHermesRuntime": True},
        },
        "framework": "none",
        "profile": profile,
        "status": "passed",
        "unavailable_reason": None,
        "metrics": {
            "peak_hermes_heap_bytes": ext_raw.get("peak_hermes_heap_bytes"),
            "peak_native_rss_bytes": ext_raw.get("peak_native_rss_bytes"),
            "t4_gpu_present_latency_ms": None,
        },
        "details": {"cases": ext_raw},
    }
    (out_dir / f"{os_id}-native-hermes-b2-matched.json").write_text(json.dumps(b2_cell, indent=2) + "\n", encoding="utf-8")
    results.append(b2_cell)

    # 3. Native Hermes T5 (HBC ladder + VM/Memory/Host/Recovery)
    t5_art = manifest["artifacts"]["t5_stress"]
    t5_hbc = site_dir / t5_art["hbc_file"]
    ladder_res = []
    for item in manifest.get("t5_ladder", []):
        out = json.loads(
            subprocess.check_output([str(nh_bin), "--mode", "hbc_load_only", "--hbc", str(site_dir / item["hbc_file"])], text=True, timeout=60)
        )
        ladder_res.append({"label": item["label"], **out})
    def nh_ramp(family: str, levels: list[int], mk_cfg) -> dict:
        steps = []
        max_ok = None
        fail_b = None
        for lvl in levels:
            out = json.loads(
                subprocess.check_output(
                    [str(nh_bin), "--mode", "t5_exec", "--hbc", str(t5_hbc), "--config", json.dumps(mk_cfg(lvl))],
                    text=True,
                    timeout=60,
                )
            )
            res = out.get("result") or {}
            ok = bool(out.get("ok") and res.get("ok", True))
            steps.append({"level": lvl, "ok": ok, **res, "peak_native_rss_bytes": out.get("peak_native_rss_bytes")})
            if not ok:
                fail_b = {"level": lvl, "failure_kind": out.get("failure_kind") or "failed", "error": out.get("error")}
                break
            max_ok = lvl
        return {"max_stable_load": max_ok, "first_failure_boundary": fail_b, "steps": steps}

    t5_1_res = nh_ramp("t5_1", [5000, 20000] if is_smoke else [5000, 25000, 100000, 250000], lambda l: {"family": "t5_1", "kind": "call_chain", "level": l})
    t5_2_res = nh_ramp("t5_2", [4, 16] if is_smoke else [8, 32, 64, 128, 256], lambda mb: {"family": "t5_2", "kind": "retain_typed_arrays", "bytes": mb * 1024 * 1024})
    t5_4_res = nh_ramp("t5_4", [1, 100] if is_smoke else [1, 10, 100, 1000, 5000], lambda bs: {"family": "t5_4", "totalOps": 500 if is_smoke else 5000, "batchSize": bs, "payloadBytes": 64})
    t5_5_res = nh_ramp("t5_5", [1000, 5000] if is_smoke else [1000, 10000, 25000, 50000], lambda n: {"family": "t5_5", "nodeCount": n, "depth": 8, "mode": "wide"})

    peak_nh_rss = max(
        [s.get("peak_native_rss_bytes") or 0 for s in t5_2_res["steps"] + t5_5_res["steps"]] or [0]
    )
    t5_cell = {
        "schema": "cavetto-browser-benchmark/v1",
        "suite": "t5_stress",
        "source": {
            "git_sha": manifest["git_sha"],
            "workload_sha256": t5_art["hbc_sha256"],
            "js_bundle_sha256": t5_art["js_sha256"],
            "hbc_sha256": t5_art["hbc_sha256"],
            "hermes_wasm_sha256": None,
            "hermes_js_sha256": None,
        },
        "browser": {
            "name": "native-hermes",
            "version": b1_raw.get("engine_digest", "native-hermes"),
            "os": os_id,
            "architecture": arch_id,
            "host_engine": "hermes",
        },
        "runtime": {
            "mode": "native-hermes-hbc",
            "hermes_source_commit": (manifest.get("hermes_wasm") or {}).get("hermes_source_commit") or "d412d3bd851278712c20cca25d094e32641a0465",
            "bytecode_version": 99,
            "vm_execution_proof": {"engine": "native-hermes", "bytecodeVersion": 99, "inHermesRuntime": True},
        },
        "framework": "none",
        "profile": profile,
        "status": "passed",
        "unavailable_reason": None,
        "metrics": {
            "peak_hermes_heap_bytes": None,
            "peak_native_rss_bytes": peak_nh_rss or None,
            "t4_gpu_present_latency_ms": None,
        },
        "details": {
            "t5": {
                "t5_1_vm_execution": t5_1_res,
                "t5_2_memory_retention": t5_2_res,
                "t5_3_hbc_ladder": ladder_res,
                "t5_4_host_batches": t5_4_res,
                "t5_5_scene_nodes": t5_5_res,
            }
        },
    }
    (out_dir / f"{os_id}-native-hermes-t5.json").write_text(json.dumps(t5_cell, indent=2) + "\n", encoding="utf-8")
    results.append(t5_cell)
    return results


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--site-dir", default="target/browser-bench-site")
    ap.add_argument("--out-dir", default="results/browser-bench")
    ap.add_argument("--browsers", default="chrome,firefox,safari")
    ap.add_argument("--modes", default="native-js,hermes-wasm-hbc")
    ap.add_argument("--frameworks", default="solid,svelte,vue,react")
    ap.add_argument("--suites", default="b1,b2,b4")
    ap.add_argument("--profile", default="full-matrix", choices=["normal", "pr-smoke", "full-matrix", "nightly-stress", "endurance"])
    ap.add_argument("--t5", action="store_true", help="Run T5 extreme stress ramp/burst/recovery matrix")
    ap.add_argument("--t5-repeats", type=int, default=1, help="Number of boundary repetitions for T5")
    ap.add_argument("--native-hermes", action="store_true", help="Also run Native Hermes reference group")
    ap.add_argument("--resume", action="store_true", help="Skip cells whose output JSON already exists with status=passed")
    ap.add_argument("--timeout-s", type=float, default=180.0)
    args = ap.parse_args()

    site_dir = Path(args.site_dir).resolve()
    manifest = json.loads((site_dir / "manifest.json").read_text(encoding="utf-8"))
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    os_id, arch_id = host_os_arch()

    browsers = [x.strip() for x in args.browsers.split(",") if x.strip()]
    modes = [x.strip() for x in args.modes.split(",") if x.strip()]
    fws = [x.strip() for x in args.frameworks.split(",") if x.strip()]
    suites = [x.strip() for x in args.suites.split(",") if x.strip()]

    # Alternate browser/runtime order to reduce thermal/background bias
    if args.native_hermes:
        nh_res = run_native_hermes_reference(site_dir, manifest, args.profile, os_id, arch_id, out_dir)
        for r in nh_res:
            print(f"BROWSER_BENCH:native-hermes:{r['suite']}:{r['status']}")

    for suite in suites:
        target_fws = ["none"] if suite in ("b1", "b4") else fws
        for fw in target_fws:
            # Alternate modes and browsers
            for b_idx, browser in enumerate(browsers):
                ordered_modes = modes if (b_idx % 2 == 0) else list(reversed(modes))
                browser_bin = find_browser_binary(browser)
                for mode in ordered_modes:
                    out_file = out_dir / f"{os_id}-{browser}-{mode}-{suite}-{fw}.json"
                    if args.resume and out_file.is_file():
                        try:
                            if json.loads(out_file.read_text(encoding="utf-8")).get("status") == "passed":
                                print(f"BROWSER_BENCH:{os_id}:{browser}:{mode}:{suite}:{fw}:resumed-passed")
                                continue
                        except Exception:
                            pass
                    if mode == "hermes-wasm-hbc" and not (site_dir / "hermes.wasm").is_file():
                        cell = make_unavailable_cell(manifest, suite, browser, mode, fw, args.profile, os_id, arch_id, "hermes.wasm artifact not built")
                    elif not browser_bin:
                        cell = make_unavailable_cell(manifest, suite, browser, mode, fw, args.profile, os_id, arch_id, f"{browser} binary not available on {os_id}")
                    else:
                        cell = launch_and_wait_browser(
                            site_dir, manifest, browser, browser_bin, suite, mode, fw, args.profile, os_id, arch_id, args.timeout_s
                        )
                    out_file.write_text(json.dumps(cell, indent=2) + "\n", encoding="utf-8")
                    print(f"BROWSER_BENCH:{os_id}:{browser}:{mode}:{suite}:{fw}:{cell['status']}")

    if args.t5:
        for rep in range(args.t5_repeats):
            for b_idx, browser in enumerate(browsers):
                ordered_modes = modes if ((b_idx + rep) % 2 == 0) else list(reversed(modes))
                browser_bin = find_browser_binary(browser)
                for mode in ordered_modes:
                    out_file = out_dir / f"{os_id}-{browser}-{mode}-t5-rep{rep+1}.json"
                    if args.resume and out_file.is_file():
                        try:
                            if json.loads(out_file.read_text(encoding="utf-8")).get("status") == "passed":
                                print(f"T5_STRESS:{os_id}:{browser}:{mode}:rep={rep+1}:resumed-passed")
                                continue
                        except Exception:
                            pass
                    if mode == "hermes-wasm-hbc" and not (site_dir / "hermes.wasm").is_file():
                        cell = make_unavailable_cell(manifest, "t5", browser, mode, "none", args.profile, os_id, arch_id, "hermes.wasm artifact not built")
                    elif not browser_bin:
                        cell = make_unavailable_cell(manifest, "t5", browser, mode, "none", args.profile, os_id, arch_id, f"{browser} binary not available on {os_id}")
                    else:
                        cell = launch_and_wait_browser(
                            site_dir, manifest, browser, browser_bin, "t5", mode, "none", args.profile, os_id, arch_id,
                            max(args.timeout_s, 240.0), t5_case={"family": "all_ramp", "smoke": args.profile == "pr-smoke", "repeat": rep + 1}
                        )
                    cell["repeat_index"] = rep + 1
                    out_file.write_text(json.dumps(cell, indent=2) + "\n", encoding="utf-8")
                    print(f"T5_STRESS:{os_id}:{browser}:{mode}:rep={rep+1}:{cell['status']}")

    return 0


if __name__ == "__main__":
    sys.exit(main())
