import json
import tempfile
import unittest
from pathlib import Path

from tools import collect_browser_benchmark as cbb


def make_b1_record(
    os_name: str,
    browser: str,
    mode: str,
    status: str = "passed",
    wasm_sha: str | None = "a" * 64,
    hbc_sha: str | None = "b" * 64,
    proof: dict | None = None,
    t4=None,
):
    engine_map = {"chrome": "v8", "firefox": "spidermonkey", "safari": "jsc", "native-hermes": "hermes"}
    if proof is None and status == "passed":
        if mode == "hermes-wasm-hbc":
            proof = {"engine": "hermes-wasm", "bytecodeVersion": 99, "inHermesRuntime": True}
        elif mode == "native-hermes-hbc":
            proof = {"engine": "native-hermes", "bytecodeVersion": 99, "inHermesRuntime": True}
        else:
            proof = {"engine": "native-js", "bytecodeVersion": None, "inHermesRuntime": False}

    return {
        "schema": "cavetto-browser-benchmark/v1",
        "suite": "b1_micro",
        "source": {
            "git_sha": "abc1234",
            "workload_sha256": hbc_sha if mode != "native-js" else "c" * 64,
            "js_bundle_sha256": "c" * 64,
            "hbc_sha256": hbc_sha if mode != "native-js" else None,
            "hermes_wasm_sha256": wasm_sha if mode == "hermes-wasm-hbc" else None,
            "hermes_js_sha256": "d" * 64 if mode == "hermes-wasm-hbc" else None,
        },
        "browser": {
            "name": browser,
            "version": "1.0",
            "os": os_name,
            "architecture": "arm64" if os_name == "macos" else "x86_64",
            "host_engine": engine_map[browser],
        },
        "runtime": {
            "mode": mode,
            "hermes_source_commit": "d412d3bd851278712c20cca25d094e32641a0465" if mode != "native-js" else None,
            "bytecode_version": 99 if mode != "native-js" else None,
            "vm_execution_proof": proof,
        },
        "framework": "none",
        "profile": "full-matrix",
        "status": status,
        "unavailable_reason": "Safari headless unsupported" if status == "unavailable" else None,
        "metrics": {
            "cold_start_ms": 12.5,
            "t4_gpu_present_latency_ms": t4,
        },
        "details": {
            "subcases": {
                "arith_loop_calls": {"latency_us": {"p50_us": 420.0}},
            }
        },
    }


class TestCollectBrowserBenchmark(unittest.TestCase):
    def test_accepts_matrix_with_unavailable_and_renders_markdown(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            records = [
                make_b1_record("macos", "chrome", "native-js"),
                make_b1_record("macos", "chrome", "hermes-wasm-hbc"),
                make_b1_record("macos", "firefox", "native-js"),
                make_b1_record("macos", "firefox", "hermes-wasm-hbc"),
                make_b1_record("macos", "safari", "native-js", status="unavailable"),
                make_b1_record("macos", "native-hermes", "native-hermes-hbc"),
            ]
            for idx, r in enumerate(records):
                (d / f"r{idx}.json").write_text(json.dumps(r), encoding="utf-8")
            loaded = cbb.load_records([d])
            self.assertEqual(len(loaded), 6)
            md = cbb.render_markdown({
                "schema": "cavetto-browser-benchmark-report/v1",
                "commit_sha": "abc1234",
                "ci_run_id": "1",
                "generated_at_utc": "2026-12-06T00:00:00Z",
                "records": loaded,
            })
            self.assertIn("hermes-wasm-hbc", md)
            self.assertIn("unavailable", md)

    def test_rejects_non_null_t4(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            (d / "bad.json").write_text(json.dumps(make_b1_record("linux", "chrome", "native-js", t4=0.5)), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "T4 must be strictly null"):
                cbb.load_records([d])

    def test_rejects_mislabeled_hermes_wasm_without_proof(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            bad_proof = {"engine": "native-js", "inHermesRuntime": False}
            (d / "bad.json").write_text(
                json.dumps(make_b1_record("linux", "chrome", "hermes-wasm-hbc", proof=bad_proof)),
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "lacks valid in-VM proof"):
                cbb.load_records([d])

    def test_rejects_mismatched_hermes_wasm_sha_across_browsers(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            (d / "c.json").write_text(json.dumps(make_b1_record("linux", "chrome", "hermes-wasm-hbc", wasm_sha="a" * 64)), encoding="utf-8")
            (d / "f.json").write_text(json.dumps(make_b1_record("linux", "firefox", "hermes-wasm-hbc", wasm_sha="f" * 64)), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "Mismatched hermes_wasm_sha256"):
                cbb.load_records([d])


if __name__ == "__main__":
    unittest.main()
