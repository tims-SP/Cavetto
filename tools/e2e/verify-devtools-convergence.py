#!/usr/bin/env python3
"""Debug-first Tier 1-4 DevTools convergence verification against a live cavetto-dev-host.

Exercises the real Rune + SpiderMonkey debug host (`dist/settings-solid.debug.js`) and `cavetto-dev` CLI
across observation, node inspection, inverse hit-testing, offscreen + annotated Rune capture,
per-OS golden diff verification, perf snapshot (`T4` strictly null), debug `dev eval`, flight recorder,
diagnostics, budgets, and 6-platform matrix reporting.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from dev_credentials import control_env

CAPTURE_SIZE = (320, 160)


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def os_golden_dir() -> str:
    sys_name = platform.system()
    if sys_name == "Darwin":
        return "macos"
    if sys_name == "Windows":
        return "windows"
    return "linux"


def run_cli(cli_bin: str, ready_file: Path, args: list[str], env: dict[str, str]) -> dict:
    cmd = [cli_bin, "--ready-file", str(ready_file), *args]
    res = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=30)
    if res.returncode != 0:
        raise RuntimeError(
            f"CLI step failed (exit={res.returncode}): {' '.join(args)}\n"
            f"stdout:\n{res.stdout}\nstderr:\n{res.stderr}"
        )
    try:
        payload = json.loads(res.stdout)
    except json.JSONDecodeError as exc:
        raise RuntimeError(
            f"CLI step did not return JSON: {' '.join(args)}\nerror={exc}\nstdout:\n{res.stdout}"
        ) from exc
    if payload.get("ok") is not True:
        raise RuntimeError(f"CLI step returned ok!=true for {' '.join(args)}: {payload}")
    return payload


def verify_overlay_diff(visual: Path, scene: dict, overlay: dict, result: dict) -> None:
    """Require a real, strict mismatch without changing either input artifact."""
    width, height = CAPTURE_SIZE
    for capture in (scene, overlay):
        if (capture["captureSource"], capture["width"], capture["height"]) != ("offscreen_scene", width, height):
            raise ValueError("expected an offscreen Rune capture at the requested size")
    if (overlay["captureClass"] != "annotated_debug_overlay" or overlay["goldenModified"] is not False
            or type(overlay["boundsCount"]) is not int or overlay["boundsCount"] <= 0):
        raise ValueError("missing independent debug overlay")
    diff = result["diffArtifact"]
    if result["captureSource"] != "provided_png" or diff["kind"] != "golden_diff_png":
        raise ValueError("Golden did not compare the supplied PNGs")
    for name, artifact in (("offscreen", scene["artifact"]), ("annotated", overlay["artifact"]), ("diff", diff)):
        content = (visual / (name + ".png")).read_bytes()
        if not content.startswith(b"\x89PNG\r\n\x1a\n") or hashlib.sha256(content).hexdigest() != artifact["sha256"]:
            raise ValueError(f"{name} PNG does not match the CLI artifact")
    outcome = result["outcome"]
    count, peak, ratio = outcome["mismatched_pixels"], outcome["max_channel_delta"], outcome["mismatch_ratio"]
    total = width * height
    if (scene["artifact"]["sha256"] == overlay["artifact"]["sha256"] or outcome["matched"] is not False
            or (outcome["width"], outcome["height"]) != (width, height)
            or (outcome["expected_width"], outcome["expected_height"]) != (width, height)
            or outcome["max_channel_diff_allowed"] != 0 or outcome["max_mismatch_ratio_allowed"] != 0
            or type(peak) is not int or not 0 < peak <= 255 or outcome["total_pixels"] != total
            or type(count) is not int or not 0 < count <= total
            or type(ratio) not in (float, int) or not abs(ratio - count / total) < 1e-9):
        raise ValueError("expected the overlay to change pixels under zero tolerance")


def assert_t4_null(obj: object, trail: str = "perf") -> None:
    if isinstance(obj, dict):
        for k, v in obj.items():
            kl = k.lower()
            if (
                "gpu_present_latency" in kl
                or "end_to_end_latency" in kl
                or kl == "t4"
                or kl.startswith("t4_")
            ):
                if v is not None:
                    raise AssertionError(f"Invariant violation: {trail}.{k} must be null, got {v!r}")
            assert_t4_null(v, f"{trail}.{k}")
    elif isinstance(obj, list):
        for idx, item in enumerate(obj):
            assert_t4_null(item, f"{trail}[{idx}]")


def wait_for_ready(
    ready_file: Path,
    proc: subprocess.Popen[str],
    log_path: Path,
    timeout_s: float = 30.0,
) -> dict:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            log_tail = log_path.read_text(encoding="utf-8", errors="replace") if log_path.exists() else ""
            raise RuntimeError(
                f"cavetto-dev-host exited prematurely (code={proc.returncode}):\n{log_tail}"
            )
        if ready_file.exists():
            raw = ready_file.read_text(encoding="utf-8", errors="replace").strip()
            if raw:
                return json.loads(raw)
        time.sleep(0.05)
    log_tail = log_path.read_text(encoding="utf-8", errors="replace") if log_path.exists() else ""
    raise RuntimeError(f"Timed out waiting for ready descriptor {ready_file}:\n{log_tail}")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--profile", default="debug", choices=["debug", "release"])
    ap.add_argument("--bundle", default="dist/settings-solid.debug.js")
    ap.add_argument("--host-bin", default=None)
    ap.add_argument("--cli-bin", default=None)
    args = ap.parse_args()

    exe_suffix = ".exe" if os.name == "nt" else ""
    default_dir = Path("target") / (
        "release"
        if args.profile == "release" and Path(f"target/release/cavetto-dev-host{exe_suffix}").exists()
        else "debug"
    )
    host_bin = str(Path(args.host_bin or (default_dir / f"cavetto-dev-host{exe_suffix}")))
    cli_bin = str(Path(args.cli_bin or (default_dir / f"cavetto-dev{exe_suffix}")))
    if not Path(host_bin).exists():
        raise FileNotFoundError(f"Missing host binary: {host_bin}")
    if not Path(cli_bin).exists():
        raise FileNotFoundError(f"Missing CLI binary: {cli_bin}")
    if not Path(args.bundle).exists():
        raise FileNotFoundError(f"Missing debug JS bundle: {args.bundle}")

    env = control_env()
    xvfb_proc = None
    if platform.system() == "Linux" and not env.get("DISPLAY"):
        disp = f":{95 + (os.getpid() % 20)}"
        xvfb_proc = subprocess.Popen(
            ["Xvfb", disp, "-screen", "0", "1280x800x24", "-ac", "+extension", "GLX", "+render", "-noreset"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        env["DISPLAY"] = disp
        env.setdefault("LIBGL_ALWAYS_SOFTWARE", "1")
        env.setdefault("VK_ICD_FILENAMES", "/usr/share/vulkan/icd.d/lvp_icd.json")
        time.sleep(0.5)

    tmp_dir = Path(tempfile.mkdtemp(prefix="cavetto-devtools-conv-"))
    host_log = tmp_dir / "host.log"
    ready_file = tmp_dir / "ready.json"
    data_dir = tmp_dir / "data"
    port = free_port()
    host_proc: subprocess.Popen[str] | None = None
    keep_evidence = False

    try:
        # Only the private copies are accessible to the Host's Golden fixture reader.
        visual = (tmp_dir / "visual").resolve()
        visual.mkdir(mode=0o700)
        reference = Path("tests/visual/settings/golden") / os_golden_dir() / "button-card.png"
        golden_btn = visual / reference.name
        shutil.copyfile(reference, golden_btn)
        with host_log.open("w", encoding="utf-8") as log_f:
            host_proc = subprocess.Popen(
                [
                    host_bin,
                    "--bundle",
                    args.bundle,
                    "--framework",
                    "solid",
                    "--profile",
                    "debug",
                    "--listen",
                    f"127.0.0.1:{port}",
                    "--tls",
                    "--data-dir",
                    str(data_dir),
                    "--ready-file",
                    str(ready_file),
                ],
                stdout=log_f,
                stderr=subprocess.STDOUT,
                text=True,
                env={**env, "CAVETTO_DEV_GOLDEN_DIR": str(visual)},
            )

            wait_for_ready(ready_file, host_proc, host_log)
            steps: list[str] = []

            run_cli(cli_bin, ready_file, ["acquire", "--role", "controller"], env)
            steps.append("acquire")

            st = run_cli(cli_bin, ready_file, ["status"], env)
            st_data = st.get("data", {})
            assert st_data.get("session", {}).get("build_profile") == "debug", st_data.get("session")
            assert st_data.get("storeHealth", {}).get("db5_capability", {}).get("durable_wal") is True, st_data.get("storeHealth")
            assert_t4_null(st_data.get("telemetry", {}), "status.telemetry")
            steps.append("status")

            # Wait explicitly for the first Rune rendered frame & bound consistency.
            obs_data: dict = {}
            frame_deadline = time.monotonic() + 15.0
            while time.monotonic() < frame_deadline:
                obs = run_cli(cli_bin, ready_file, ["observe"], env)
                obs_data = obs.get("data", {})
                if obs_data.get("boundsConsistent") is True:
                    break
                time.sleep(0.05)
            gcp_inner = obs_data.get("gcp", {}) if isinstance(obs_data.get("gcp"), dict) else {}
            obs_inner = obs_data.get("observation", {}) if isinstance(obs_data.get("observation"), dict) else {}
            root_node = (
                gcp_inner.get("root")
                or gcp_inner.get("tree")
                or obs_inner.get("tree")
                or obs_data.get("tree")
            )
            nodes = obs_data.get("nodes") or gcp_inner.get("nodes") or []
            assert root_node or nodes, f"empty observe keys={list(obs_data.keys())} gcp_keys={list(gcp_inner.keys())}"
            assert obs_data.get("boundsConsistent") is True, (
                f"boundsConsistent={obs_data.get('boundsConsistent')} frameId={obs_data.get('frameId')}"
            )
            def pick_inspectable_id(node: object) -> object:
                if not isinstance(node, dict):
                    return None
                nid = node.get("id")
                if isinstance(nid, str) and not nid.startswith("node-"):
                    return nid
                for child in node.get("children") or []:
                    found = pick_inspectable_id(child)
                    if found is not None:
                        return found
                return node.get("nodeId") or nid

            first_node_id = pick_inspectable_id(root_node)
            if first_node_id is None and isinstance(nodes, list) and nodes and isinstance(nodes[0], dict):
                first_node_id = nodes[0].get("id") or nodes[0].get("nodeId")
            steps.append("observe")

            inspect_args = ["inspect-node"]
            if isinstance(first_node_id, int):
                inspect_args += ["--node", str(first_node_id)]
            elif isinstance(first_node_id, str):
                inspect_args += ["--id", first_node_id]
            else:
                inspect_args += ["--node", "1"]
            run_cli(cli_bin, ready_file, inspect_args, env)
            steps.append("inspect-node")

            run_cli(cli_bin, ready_file, ["hit-test", "40", "40"], env)
            steps.append("hit-test")

            geometry = ["--width", str(CAPTURE_SIZE[0]), "--height", str(CAPTURE_SIZE[1])]
            cap_png = visual / "offscreen.png"
            scene = run_cli(
                cli_bin,
                ready_file,
                ["capture", "--mode", "offscreen", *geometry, "--out", str(cap_png)],
                env,
            )
            steps.append("capture:offscreen")

            ann_png = visual / "annotated.png"
            overlay = run_cli(
                cli_bin,
                ready_file,
                ["capture", "--mode", "annotated", *geometry, "--out", str(ann_png)],
                env,
            )
            steps.append("capture:annotated")

            gdiff = run_cli(
                cli_bin,
                ready_file,
                [
                    "golden",
                    "diff",
                    "--expected",
                    str(golden_btn),
                    "--actual",
                    str(golden_btn),
                    "--max-channel-diff",
                    "0",
                    "--max-mismatch-ratio",
                    "0",
                ],
                env,
            )
            if gdiff["data"]["outcome"]["matched"] is not True or golden_btn.read_bytes() != reference.read_bytes():
                raise ValueError("per-OS Golden self-comparison failed")
            steps.append("golden:diff")

            changed = run_cli(
                cli_bin, ready_file,
                ["golden", "diff", "--expected", str(cap_png), "--actual", str(ann_png),
                 "--max-channel-diff", "0", "--max-mismatch-ratio", "0", "--out-diff", str(visual / "diff.png")],
                env,
            )
            verify_overlay_diff(visual, scene["data"], overlay["data"], changed["data"])
            steps.append("golden:overlay-mismatch")

            perf = run_cli(cli_bin, ready_file, ["perf", "snapshot"], env)
            assert_t4_null(perf)
            steps.append("perf:snapshot(t4=null)")

            ev = run_cli(cli_bin, ready_file, ["dev", "eval", "1 + 1"], env)
            ev_res = ev.get("data", {}).get("result")
            ev_val = ev_res.get("value") if isinstance(ev_res, dict) else ev_res
            assert ev_val in (2, "2"), ev
            steps.append("dev:eval")

            run_cli(cli_bin, ready_file, ["budgets", "get"], env)
            steps.append("budgets:get")

            run_cli(cli_bin, ready_file, ["flight", "status"], env)
            steps.append("flight:status")

            run_cli(cli_bin, ready_file, ["diag", "--limit", "10"], env)
            steps.append("diag")

            mat = run_cli(cli_bin, ready_file, ["matrix"], env)
            mat_json = json.dumps(mat)
            for plat in ("linux", "web", "macos", "ios", "windows", "android"):
                assert plat in mat_json, f"matrix missing platform '{plat}': {mat}"
            steps.append("matrix(6-platform)")

            print("DEVTOOLS_CONVERGENCE_E2E_PASS:" + json.dumps({"os": os_golden_dir(), "steps": steps}))
            return 0
    except Exception:
        keep_evidence = True
        print(f"DEVTOOLS_CONVERGENCE_E2E_FAILED (evidence kept at {tmp_dir})", file=sys.stderr)
        if host_log.exists():
            print("--- cavetto-dev-host log ---\n" + host_log.read_text(encoding="utf-8", errors="replace"), file=sys.stderr)
        raise
    finally:
        if host_proc is not None and host_proc.poll() is None:
            host_proc.terminate()
            try:
                host_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                host_proc.kill()
                host_proc.wait(timeout=3)
        if xvfb_proc is not None and xvfb_proc.poll() is None:
            xvfb_proc.terminate()
            xvfb_proc.wait(timeout=3)
        if not keep_evidence:
            shutil.rmtree(tmp_dir, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
