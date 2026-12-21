"""Evidence shared by the standalone Rune producers and the regression gate."""
import hashlib
import math
import os
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PACKAGE_SCHEMA = "cavetto-perf-package/v2"
BASELINE_SCHEMA = "cavetto-perf-baseline/v2"
BROWSER_SCHEMA = "cavetto-browser-benchmark/v2"
EXPECTED_PLATFORMS = ("linux", "web", "macos", "ios", "windows", "android")
EXPECTED_FRAMEWORKS = ("solid",)
ITERATIONS = {
    "create_1k": 12,
    "replace_1k": 12,
    "partial_update_10th": 12,
    "select_row": 15,
    "swap_rows": 15,
    "append_1k": 12,
    "clear_rows": 12,
    "uikit_theme_toggle": 20,
}
SCREENSHOT_PLATFORMS = ("linux", "ios", "android", "web")
QUANTILES = ("min_us", "p50_us", "p95_us", "p99_us", "max_us")


def source_identity() -> tuple[str, str]:
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, cwd=ROOT).strip()
    if os.environ.get("GITHUB_SHA", head) != head:
        raise ValueError("Benchmark checkout differs from the workflow SHA")
    return head, os.environ.get("GITHUB_RUN_ID", "local")


def record_identity(cell: dict, platform: str, framework: str, source: tuple[str, str]) -> None:
    """Only attach workflow metadata after matching the bytes actually loaded by the VM."""
    if source != source_identity():
        raise ValueError("Git revision or run changed during benchmark")
    if cell.get("os") != platform or cell.get("framework") != framework or framework not in EXPECTED_FRAMEWORKS:
        raise ValueError("Unexpected benchmark platform or framework")
    script = ROOT / "dist" / f"bench-{framework}.prod.js"
    content = script.read_bytes()
    if len(content) != cell.get("bundle_bytes") or hashlib.sha256(content).hexdigest() != cell.get("bundle_sha256"):
        raise ValueError(f"Embedded workload does not match {script}")
    cell["commit_sha"], cell["ci_run_id"] = source
    validate_cell(cell, script)


def _nonnegative(value) -> bool:
    return type(value) in (int, float) and 0 <= value < math.inf


def _positive_int(value) -> bool:
    return type(value) is int and value > 0


def _distribution(dist, count: int, context: str) -> None:
    if not isinstance(dist, dict) or not _positive_int(dist.get("samples")) or dist["samples"] != count:
        raise ValueError(f"{context}: expected {count} samples")
    quantiles = [dist.get(key) for key in QUANTILES]
    if (not all(_nonnegative(v) for v in quantiles) or quantiles != sorted(quantiles)
            or not all(_nonnegative(dist.get(k)) for k in ("mean_us", "stddev_us", "cv_pct"))
            or not quantiles[0] <= dist["mean_us"] <= quantiles[-1]):
        raise ValueError(f"{context}: invalid timing distribution")


def _validate_cases(cases, path: Path) -> None:
    if not isinstance(cases, list) or len(cases) != len(ITERATIONS):
        raise ValueError(f"{path}: expected {len(ITERATIONS)} measured cases")
    seen = set()
    for case in cases:
        cid = case.get("case_id") if isinstance(case, dict) else None
        if not isinstance(cid, str) or cid not in ITERATIONS or cid in seen:
            raise ValueError(f"{path}: unknown or duplicate case {cid!r}")
        seen.add(cid)
        count = ITERATIONS[cid]
        if (type(case.get("warmup_runs")) is not int or case["warmup_runs"] != 2
                or type(case.get("iterations")) is not int or case["iterations"] != count):
            raise ValueError(f"{path}: {cid} has wrong warmup or iteration count")
        for metric in ("js_scene", "queue_wait", "host_paint", "frame_total"):
            _distribution(case.get(metric), count, f"{path}: {cid}.{metric}")
        if not case["frame_total"]["p50_us"]:
            raise ValueError(f"{path}: {cid} has no measurable frame duration")
        ops = case.get("op_count_per_step")
        total = case.get("total_ops")
        if not _positive_int(ops) or not _positive_int(total) or ops != total // count:
            raise ValueError(f"{path}: {cid} inconsistent op_count_per_step")
        if cid == "partial_update_10th" and total != 100 * count:
            raise ValueError(f"{path}: partial_update_10th op_count_per_step must equal 100")
        if cid == "uikit_theme_toggle" and ops < 9:
            raise ValueError(f"{path}: uikit_theme_toggle op_count_per_step must be >= 9")


def _validate_burst(burst, path: Path) -> None:
    if (not isinstance(burst, dict) or type(burst.get("steps")) is not int or burst["steps"] != 120
            or type(burst.get("dropped_or_overwritten")) is not int or burst["dropped_or_overwritten"] != 0
            or not _positive_int(burst.get("total_ops")) or burst["total_ops"] < 120
            or not _nonnegative(burst.get("frame_flush_total_us")) or not _nonnegative(burst.get("js_scene_total_us"))
            or not burst["frame_flush_total_us"] >= burst["js_scene_total_us"] > 0):
        raise ValueError(f"{path}: invalid immediate_burst_120")
    _distribution(burst.get("js_scene"), 120, f"{path}: immediate_burst_120.js_scene")


def validate_cell(cell: dict, path: Path) -> None:
    if not isinstance(cell, dict) or cell.get("schema") != PACKAGE_SCHEMA or "error" in cell:
        raise ValueError(f"{path}: invalid benchmark package or failed run")
    platform = cell.get("os")
    if platform not in EXPECTED_PLATFORMS or cell.get("framework") not in EXPECTED_FRAMEWORKS:
        raise ValueError(f"{path}: unknown platform/framework")
    if (not isinstance(cell.get("commit_sha"), str) or not re.fullmatch("[0-9a-f]{40}", cell["commit_sha"])
            or not isinstance(cell.get("ci_run_id"), str) or not re.fullmatch("local|[1-9][0-9]*", cell["ci_run_id"])
            or not isinstance(cell.get("bundle_sha256"), str) or not re.fullmatch("[0-9a-f]{64}", cell["bundle_sha256"])):
        raise ValueError(f"{path}: invalid source identity")
    web = platform == "web"
    if (cell.get("backend") != "rune" or cell.get("build_profile") != "release"
            or cell.get("execution_mode") != ("web-native-js" if web else "native-window")):
        raise ValueError(f"{path}: unexpected backend, execution mode or non-release build_profile")
    if "t4_gpu_present_latency_ms" not in cell or cell["t4_gpu_present_latency_ms"] is not None:
        raise ValueError(f"{path}: T4 must be strictly null")
    if not _nonnegative(cell.get("cold_start_ms")) or cell["cold_start_ms"] <= 0:
        raise ValueError(f"{path}: missing measured first frame")
    for key in ("frame_seq", "painted_revision", "artifact_bytes", "bundle_bytes",
                "peak_wasm_memory_kib" if web else "peak_rss_kib"):
        if not _positive_int(cell.get(key)):
            raise ValueError(f"{path}: invalid {key}")
    if cell["frame_seq"] < sum(ITERATIONS.values()):
        raise ValueError(f"{path}: fewer painted frames than timed steps")
    arch = cell.get("arch")
    if web:
        if arch != "wasm32" or cell.get("peak_rss_kib") is not None:
            raise ValueError(f"{path}: inconsistent Web architecture or RSS")
    elif (arch not in ("x86_64", "aarch64") or not isinstance(cell.get("implementation"), str)
          or not re.fullmatch(r"anomalyco/rune@[0-9a-f]{40}", cell["implementation"])):
        raise ValueError(f"{path}: invalid native architecture or implementation")
    if platform == "android":
        abis = cell.get("package_abis")
        abi = "arm64-v8a" if arch == "aarch64" else "x86_64"
        if (cell.get("abi") != abi or not isinstance(abis, list) or abi not in abis
                or any(a not in ("arm64-v8a", "x86_64") for a in abis) or len(abis) != len(set(abis))):
            raise ValueError(f"{path}: inconsistent Android ABIs")
    if platform == "ios" and (arch != "aarch64" or cell.get("execution_env") != "ios-simulator"):
        raise ValueError(f"{path}: unsupported iOS benchmark target")
    _validate_cases(cell.get("cases"), path)
    _validate_burst(cell.get("immediate_burst_120"), path)
    smoke = cell.get("os_smoke")
    if platform in SCREENSHOT_PLATFORMS or smoke is not None:
        shot = smoke.get("screenshot") if isinstance(smoke, dict) else None
        if (not isinstance(shot, dict) or not _positive_int(shot.get("width")) or not _positive_int(shot.get("height"))
                or not _nonnegative(shot.get("max_stddev")) or not 1 < shot["max_stddev"] <= 128):
            raise ValueError(f"{path}: missing or blank OS screenshot")
