#!/usr/bin/env python3
"""Verify live SpiderMonkey debugger recovery and shutdown in a private X11 session."""

import argparse
from contextlib import contextmanager
from importlib import import_module
import json
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import Image, ImageChops

from dev_credentials import control_env, session_token
from project_sdk import require, sha256, until
from project_x11 import X11, desktop, desktop_env

xvfb = import_module("run-xvfb-e2e")
LEASE_SECONDS = 5


@contextmanager
def host(binary, bundle, work, session):
    ready = work / "ready.json"
    key = session_token()
    cmd = [binary, "--bundle", bundle, "--framework", "solid", "--profile", "debug",
           "--listen", "127.0.0.1:0", "--ready-file", ready, "--data-dir", work / "profile"]
    with (work / "host.log").open("w") as log:
        process = subprocess.Popen(cmd, env=control_env(key, base=desktop_env(session)), cwd=work,
                                   stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
    try:
        until(lambda: ready.exists() or process.poll() is not None, "controller descriptor")
        require(process.poll() is None, "Debug process exited during initialization")
        info = json.loads(ready.read_bytes())
        require(info["pid"] == process.pid, "Wrong host in the controller descriptor")
        yield process, info["rpc_endpoint"], key
    finally:
        # Do not let an assertion leave an inspector or client running.
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


def theme_change(before, after):
    """Ignore cursor and focus changes. Switching themes repaints most of the client."""
    with Image.open(after) as image:
        require(before.size == image.size, "Client resized during the measurement")
        delta = ImageChops.difference(before, image.convert("RGB")).convert("L")
        changed = sum(delta.histogram()[32:])
        return changed if changed > image.width * image.height // 4 else None


def exercise(cli, bundle, window, process, endpoint, key, out):
    def acquire(ttl=600):
        return xvfb.run_cli(cli, endpoint, key, None, "acquire", "--role", "controller",
                            "--ttl-secs", str(ttl))["data"]["lease_epoch"]

    epoch = acquire()

    def command(*args):
        return xvfb.run_cli(cli, endpoint, key, epoch, *args)["data"]

    def settled():
        return xvfb.wait_rendered_settled(cli, endpoint, key, epoch)["sceneRevision"]

    def center():
        bounds = command("query", "--id", "theme-toggle-btn")["matches"][0]["bounds"]
        return (round(bounds["x"] + bounds["width"] / 2), round(bounds["y"] + bounds["height"] / 2))

    def pause():
        result = command("debug", "pause")
        if result["status"] == "accepted_pending":
            return None
        require(result["status"] == "paused" and result["pause"]["frames"], "Missing call frames")
        return result["pause"]["pause_id"]

    def stale(stop):
        response = xvfb.run_cli_allow_fail(cli, endpoint, key, epoch, "debug", "stack", stop)
        require(response.get("ok") is False and response["error"]["code"] == "STALE_PAUSE",
                "Inactive pause identifier did not produce STALE_PAUSE")

    # Establish the actual handler and stop line by evaluating, mutating, stepping
    # and resuming from a real physical click in the same compiled application.
    initial = settled()
    window.click(*center())
    until(lambda: command("observe")["sceneRevision"] > initial, "initial X11 click", timeout=12)
    settled()
    scope = xvfb.verify_scope_debug(cli, endpoint, key, epoch, str(bundle), window, *center())
    before = settled()
    point = center()
    window.screenshot(out / "before.png")
    with Image.open(out / "before.png") as image:
        original = image.convert("RGB")

    def at_breakpoint():
        # A pause request could itself stop the VM. Only observe here.
        snapshot = xvfb.run_cli_allow_fail(cli, endpoint, key, epoch, "debug", "snapshot")
        if snapshot["ok"]:
            return snapshot["data"]["snapshot"]
        reason = snapshot["error"]
        require(reason["code"] == "DEBUG_ERROR" and "not paused" in reason["message"],
                "Debugger snapshot failed")

    started = time.monotonic()
    epoch = acquire(LEASE_SECONDS)
    command("debug", "breakpoint", scope["script"], str(scope["line"]))
    window.click(*point)
    hit = until(at_breakpoint, "click at breakpoint", timeout=LEASE_SECONDS)
    require(hit["reason"] == "breakpoint" and hit["frames"][0]["functionName"] == "dispatchHostEvent"
            and hit["frames"][0]["location"]["lineNumber"] == scope["line"], "Unexpected stop")
    held = pause()
    require(held, "No current pause at the breakpoint")

    # No continue, detach, status query, new lease or other RPC until the event
    # has visibly completed. The host must recover without the controller.
    def repainted():
        window.active()
        window.screenshot(out / "after.png")
        return theme_change(original, out / "after.png")

    pixels = until(repainted, "theme change after lease expiry", timeout=LEASE_SECONDS + 8)
    elapsed = time.monotonic() - started
    require(elapsed >= LEASE_SECONDS, "Event was released before the controller lease expired")
    next_epoch = acquire()
    require(next_epoch > epoch, "The old epoch was reused")
    epoch = next_epoch
    stale(held)
    after = settled()
    require(after > before, "No scene commit after unattended resume")
    window.click(*center())
    until(lambda: command("observe")["sceneRevision"] > after, "click after reconnect", timeout=12)
    settled()

    pending = until(pause, "pause before reload", timeout=12)
    command("debug", "detach")
    stale(pending)
    response = command("reload")
    require(response["new_generation"] != response["old_generation"], "No new generation")
    settled()
    final = until(pause, "pause after reload", timeout=12)
    require(pending != final and command("debug", "stack", final)["pause"]["frames"],
            "Missing frames after reload")
    stale(pending)
    closing = time.monotonic()
    window.close()
    require(process.wait(timeout=10) == 0, "Host failed to exit while paused")
    return {"scope": scope, "lease_s": LEASE_SECONDS, "observed_s": round(elapsed, 3),
            "changed_pixels": pixels, "before": before, "after": after,
            "old_generation": response["old_generation"], "new_generation": response["new_generation"],
            "exit": process.returncode, "paused_close_ms": round((time.monotonic() - closing) * 1000, 1)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dev-home", type=Path, required=True, help="Tool directory containing bin/")
    parser.add_argument("--bundle", type=Path, required=True, help="Settings Solid debug bundle")
    parser.add_argument("--out", type=Path, required=True, help="New evidence directory")
    options = parser.parse_args()
    require(__debug__, "Debugger acceptance requires assertions")
    out = options.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    binaries = options.dev_home.resolve() / "bin"
    app = binaries / "cavetto-dev-host"
    cli = binaries / "cavetto-dev"
    bundle = options.bundle.resolve(strict=True)
    files = (app, cli, bundle, Path(str(bundle) + ".manifest.json"), Path(str(bundle) + ".map"))
    inputs = {path.name: sha256(path) for path in files}
    with tempfile.TemporaryDirectory(prefix="cv-debug-") as folder:
        work = Path(folder)
        with desktop(work, control_env()) as session, host(app, bundle, work, session) as (process, endpoint, key):
            result = exercise(cli, bundle, X11(session, process.pid), process, endpoint, key, out)
    require(inputs == {path.name: sha256(path) for path in files}, "Debugger inputs changed during run")
    result.update(inputs=inputs, display="Xvfb + xfwm4", input="XTEST",
                  frames={name: sha256(out / name) for name in ("before.png", "after.png")})
    (out / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified expired lease recovery, debugger reattachment, reload and close while paused")


if __name__ == "__main__":
    main()
