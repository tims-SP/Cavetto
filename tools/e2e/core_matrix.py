"""Verify a live SpiderMonkey target without treating other platforms as tested."""
import json
from pathlib import Path
import subprocess


def check_matrix(cli, ready, platform, *, destination=None):
    def request(command):
        response = json.loads(subprocess.check_output(
            [cli, "--ready-file", ready, command], timeout=30, text=True))
        assert response["ok"], response
        return response["data"]

    return read_matrix(request, platform, destination=destination)


def read_matrix(request, platform, *, destination=None):
    """Use the same assertions for ready-file and forwarded mobile targets."""
    matrix = request("matrix")
    target = matrix["activeTarget"]
    assert target["os"] == platform and target["engine"] == "spidermonkey", target
    assert target["t4_gpu_present_latency_ms"] is None
    rows = matrix["platforms"]
    assert len(rows) == 6 and {r["platform"] for r in rows} == {
        "linux", "macos", "windows", "web", "android", "ios"}
    assert [r["platform"] for r in rows if r["active"]] == [platform]
    for row in rows:
        if not row["active"]:
            assert all(row[key] is None for key in ["hostInput", "offscreenRender",
                                                    "windowCapture", "l4Eval", "multitouch"])
    if platform == "web":
        assert target["arch"] == "wasm32" and target["buildProfile"].startswith("web-wasi-")
        assert not target["l0_l4_tiers"]["L4_paused_frame_eval"]
    if platform in ("android", "ios"):
        assert target["framework"] == "foundation" and target["buildProfile"] == "debug", target
        assert target["arch"] in ("aarch64", "x86_64"), target
        row = next(r for r in rows if r["active"])
        assert row["multitouch"] == "platform_delegated" and row["windowCapture"] is None, row
    inventory = request("capabilities")
    assert inventory["target_os"] == platform
    enabled = {c["capability"]: c["supported"] for c in inventory["capabilities"]}
    assert target["freshVmReplay"] == enabled["fresh_vm_replay"]
    assert target["l0_l4_tiers"]["L2_eval_hooks_fakes"] == enabled["dev_eval"]
    assert target["l0_l4_tiers"]["L4_paused_frame_eval"] == enabled["debugger_eval_in_frame"]
    if destination:
        Path(destination).write_text(json.dumps(matrix, indent=2) + "\n")
    return matrix
