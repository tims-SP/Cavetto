#!/usr/bin/env python3
"""Local Linux acceptance: cavetto-dev -> HTTP Runtime -> SpiderMonkey -> Rust Scene."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import shlex
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def build(work):
    # The control plane has no GPUI dependency. Keep this test runnable before
    # .zed-source is staged, using the repository crates and pinned versions.
    (work / "crates").symlink_to(ROOT / "crates", target_is_directory=True)
    shutil.copyfile(ROOT / "Cargo.lock", work / "Cargo.lock")
    (work / "Cargo.toml").write_text("""[workspace]
resolver = "2"
members = ["crates/cavetto-dev-cli", "crates/cavetto-dev-mcp"]
[profile.dev]
debug = 0
""")
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target/dev-cli")).resolve()
    flags = subprocess.check_output(
        ["pkg-config", "--cflags", "--libs", "mozjs-128"], text=True
    )
    worker = work / "spidermonkey-worker"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++17",
                    ROOT / "tools/e2e/spidermonkey-worker.cpp", "-o", worker,
                    *shlex.split(flags)], check=True)
    for args in (["--bin", "cavetto-dev"], ["--example", "spidermonkey"]):
        subprocess.run(["cargo", "build", "--target-dir", target, *args], cwd=work, check=True)
    return target / "debug/cavetto-dev", target / "debug/examples/spidermonkey", worker


def accept(cli, env, work, endpoint):
    count = 0

    def call(*args, error=None, token=None):
        nonlocal count
        count += 1
        proc = subprocess.run([cli, *args], text=True, capture_output=True, timeout=20, cwd=work,
                              env=env if token is None else dict(env, CAVETTO_DEV_RUNTIME_TOKEN=token))
        assert proc.returncode == (2 if error else 0), (args, proc.returncode, proc.stderr, proc.stdout[:600])
        if "table" in args:
            return proc.stdout
        if "compact" in args:
            assert len(proc.stdout.splitlines()) == 1
        reply = json.loads(proc.stdout)
        if error:
            assert reply["ok"] is False
            if error == "unauthorized":
                assert reply["httpStatus"] == 401
            else:
                assert reply["error"]["code"] == error, reply
        return reply.get("data", reply)

    call("status", token="wrong", error="unauthorized")
    target = call("engine", "--expect", "spidermonkey", "--format", "compact")
    assert target["engine_version"].startswith("JavaScript-C128.")
    assert "bytecode_version" not in target and "hermes_engine_digest" not in target
    assert call("debug", "targets")["targets"] == [target]
    assert call("status")["target"] == target
    assert call("doctor")["target"] == target
    ready = call("targets")["targets"][0]
    assert ready["rpc_endpoint"] == endpoint and ready["engine"] == "spidermonkey"
    assert call("--target", "spidermonkey", "engine") == target
    assert 'data.engine\t"spidermonkey"' in call("--format", "table", "engine")
    def cli_rejects(*args):
        proc = subprocess.run([cli, *args], text=True, capture_output=True, timeout=20, cwd=work, env=env)
        assert proc.returncode == 2, (args, proc.returncode, proc.stderr, proc.stdout[:600])

    cli_rejects("engine", "--expect", "hermes")
    caps = call("capabilities")
    supported = {e["capability"] for e in caps["capabilities"] if e["supported"]}
    assert caps["engine"] == "spidermonkey" and {"source_reload", "dev_eval"} <= supported
    assert not supported.intersection({"debugger_pause_scope", "app_module_hmr", "fresh_vm_replay"})
    print("PASS", target["engine_version"], "discovery, auth, capabilities and output formats")

    call("dev", "eval", "globalThis.n = -1", error="PERMISSION_DENIED")
    call("acquire")
    call("--lease-epoch", "0", "dev", "eval", "globalThis.n = -1", error="PERMISSION_DENIED")
    cli_rejects("dev", "eval", "globalThis.n = -1", "--expect-engine", "hermes")
    assert call("dev", "eval", "typeof n")["result"]["value"] == "undefined"
    code = work / "probe.js"
    code.write_text("globalThis.n = 41; Promise.resolve().then(() => ++n); '测试🕸️'")
    result = call("dev", "eval", "--file", code, "--source-url", "test://probe.js",
                  "--expect-engine", "spidermonkey")
    assert result["result"]["value"] == "测试🕸️" and result["intervention"]["intervention_id"]
    assert "test://probe.js" in json.dumps(result["intervention"])
    call("dev", "eval", "n = -1", "--revision", "stale", error="REVISION_MISMATCH")
    call("dev", "eval", "throw Error('expected')", error="DEV_EVAL_EXCEPTION")
    assert call("dev", "eval", "n")["result"]["value"] == 42
    assert call("dev", "eval", "'好'.repeat(100)", "--max-output-bytes", "51")["truncated"]
    assert call("debug", "pause")["status"] == "unsupported"
    print("PASS controller fencing, UTF-8, Promise jobs, live state, revision, errors and evidence")

    app = ROOT / "dist/settings-solid.debug.js"
    validated = call("app", "update-validate", "--source-file", app)
    manifest = validated["manifest"]
    digest = hashlib.sha256(app.read_bytes()).hexdigest()
    assert validated["computedDigest"] == "sha256:" + digest
    assert manifest["modules"] and manifest["artifact_format"] == "source_js"
    assert "hermes_bytecode_version" not in manifest
    assert call("dev", "eval", "n")["result"]["value"] == 42
    bad = work / "invalid.json"
    small = {**manifest, "artifact_digest": hashlib.sha256(b"42").hexdigest()}
    for patch in ({"artifact_format": "hbc"},
                  {"framework": "wrong"},
                  {"artifact_digest": "0" * 64}):
        bad.write_text(json.dumps({"manifest": {**small, **patch}, "bundleBase64": "NDI="}))
        call("app", "update-reload", "--file", bad, error="ARTIFACT_INVALID")
    for body in ({"bundleBase64": "NDI="}, {"manifest": small},
                 {"manifest": {**small, "artifact_digest": hashlib.sha256(bytes([255])).hexdigest()},
                  "bundleBase64": "/w=="}):
        bad.write_text(json.dumps(body))
        call("app", "update-reload", "--file", bad, error="ARTIFACT_INVALID")
    assert call("engine")["generation_id"] == target["generation_id"]

    loaded = call("app", "update-reload", "--source-file", app)
    assert loaded["receipt"]["artifact_digest"] == digest
    assert loaded["new_generation"] != target["generation_id"]
    assert call("query", "--id", "settings-app")["matches"][0]["id"] == "settings-app"
    assert call("dev", "eval", "typeof n")["result"]["value"] == "undefined"
    call("dev", "eval", "__cavettoAppDrive('tab','data'); __cavettoTick()",
         "--revision", manifest["code_revision"])
    assert call("query", "--id", "audit-table")["matches"][0]["id"] == "audit-table"
    print("PASS verified Settings Solid bundle, generation change, live tab switch and Scene query")

    for source in ("let =", "throw Error('startup failed')", "while (true) {}"):
        code.write_text(source)
        call("app", "update-reload", "--source-file", code, error="HOST_ERROR")
        assert call("engine")["generation_id"] == loaded["new_generation"]
        assert call("app", "update-status")["active_code_revision"] == manifest["code_revision"]
        assert call("query", "--id", "audit-table")["matches"]
    assert len(call("app", "update-receipts")["receipts"]) == 1
    code.write_text("globalThis.version = 'second'")
    call("app", "update-reload", "--source-file", code, "--revision", "v2")
    assert call("dev", "eval", "version", "--revision", "v2")["result"]["value"] == "second"
    call("dev", "eval", "version = 'dirty'")
    call("app", "reload")
    assert call("dev", "eval", "version", "--revision", "v2")["result"]["value"] == "second"
    print(f"PASS rollback, receipts and repeat reload ({count} CLI calls total)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serve", action="store_true", help="keep a local Host attached to stdin")
    args = parser.parse_args()
    if not sys.platform.startswith("linux") or not __debug__:
        parser.error("run on Linux with Python assertions enabled")
    env = os.environ.copy()
    env.pop("CAVETTO_DEV_RUNTIME_ENDPOINT", None)
    if args.serve:
        if not env.get("CAVETTO_DEV_RUNTIME_TOKEN"):
            parser.error("set CAVETTO_DEV_RUNTIME_TOKEN to a private development token")
    else:
        env["CAVETTO_DEV_RUNTIME_TOKEN"] = secrets.token_hex(32)
        subprocess.run(["node", "tools/build.mjs", "--target=settings-solid", "--profile=debug"],
                       cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        cli, host, worker = build(work)
        if args.serve:
            print(f"CLI: {cli}\nPress Enter to stop the Host.", flush=True)
            subprocess.run([host, worker], env=env, check=True)
            return
        env["XDG_RUNTIME_DIR"] = tmp
        with subprocess.Popen([host, worker], env=env, text=True, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as proc:
            try:
                endpoint = proc.stdout.readline().strip()
                assert endpoint.startswith("http://127.0.0.1:"), endpoint
                accept(cli, env, work, endpoint)
            finally:
                proc.stdin.close()
                proc.wait(timeout=10)
            assert proc.returncode == 0


if __name__ == "__main__":
    main()
