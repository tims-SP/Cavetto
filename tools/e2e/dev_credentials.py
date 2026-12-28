"""Test-only runtime credentials. Never put them in argv, URLs, or evidence."""
import json
import os
import re
import secrets
import subprocess
import time


def session_token() -> str:
    return secrets.token_hex(32)


def control_env(token: str | None = None, *, base=None) -> dict[str, str]:
    """Keep discovery automatic unless this client must use a direct connection."""
    env = dict(os.environ if base is None else base)
    for prefix in ("", "SIMCTL_CHILD_"):
        for name in ("RUNTIME_ENDPOINT", "RUNTIME_TOKEN", "OBSERVER_TOKEN"):
            env.pop(f"{prefix}CAVETTO_DEV_{name}", None)
    if token is not None:
        if not re.fullmatch(r"[!-~]{1,1024}", token):
            raise ValueError("Missing or invalid runtime control credential")
        env["CAVETTO_DEV_RUNTIME_TOKEN"] = token
    return env


def control_failure(command: str, result: subprocess.CompletedProcess) -> RuntimeError:
    """Never include raw RPC data, arguments, or stderr in public CI diagnostics."""
    try:
        envelope = json.loads(result.stdout)
    except (ValueError, TypeError, RecursionError):
        envelope = None
    details = [f"exit {result.returncode}"]
    action_details = {}
    storage_unsupported = False
    if isinstance(envelope, dict):
        status = envelope.get("httpStatus")
        if type(status) is int and 100 <= status <= 599:
            details.append(f"HTTP {status}")
        error = envelope.get("error")
        code = error.get("code") if isinstance(error, dict) else None
        if isinstance(code, str) and re.fullmatch(r"[A-Z][A-Z0-9_]{1,63}", code):
            details.append(code)
        # The CLI also exits 2 for HTTP errors, adding httpStatus to the envelope.
        if command == "storage":
            storage_unsupported = (result.returncode == 2 and envelope.get("ok") is False
                                   and "httpStatus" not in envelope and code == "UNSUPPORTED_CAPABILITY")
        # A report may retain only known action outcomes, even if a different
        # code is syntactically valid for the CLI diagnostic.
        if code in ("HOST_ACTION_FAILED", "HOST_ACTION_EXPIRED", "HOST_ACTION_RESULT_UNKNOWN"):
            action_details["code"] = code
        # Classify known host errors without exposing the raw RPC message.
        message = error.get("message") if isinstance(error, dict) else None
        if code == "HOST_ACTION_FAILED" and isinstance(message, str):
            for phrase, category in (
                ("Timed out waiting for Rune to paint revision", "Rune paint timeout"),
                ("timed out waiting for browser command", "browser command timeout"),
                ("Stale Web input command", "stale Web input"),
                ("Stale Web input geometry", "stale Web coordinates"),
                ("Host layout is no longer current", "stale Host layout"),
                ("NODE_NOT_ACTIONABLE", "target unavailable"),
                ("host.input listener failed", "listener failure"),
            ):
                if phrase in message:
                    details.append(category)
                    action_details["category"] = category
                    if category == "Rune paint timeout":
                        # Only publish fixed waitForPaintedFrame states. Neither
                        # timing values nor unrecognised text belong in the log.
                        match = re.search(
                            r"Timed out waiting for Rune to paint revision [0-9]+ "
                            r"\((no new frame|older revision|frame late by [0-9]+ms|older snapshot|"
                            r"missing current bounds|viewport offset unchanged), budget ", message)
                        if match:
                            reason = "late frame" if match[1].startswith("frame late") else match[1]
                            details.append(reason)
                            action_details["paintReason"] = reason
                    break
        if command == "app" and code == "HOST_ERROR" and isinstance(message, str):
            # Never forward a build path, engine diagnostic or generation
            # identifier. Distinguish preparation from post-commit failures.
            if "hot reload timed out before commit" in message:
                details.append("reload preparation timeout")
            elif "hot reload has no paint for the requested generation" in message:
                if ", view deadline)" in message:
                    details.append("reload view timeout")
                elif ", draw deadline)" in message:
                    details.append("reload draw timeout")
            elif "was replaced before paint acknowledgement" in message:
                details.append("reload frame superseded")
            elif "SpiderMonkey initialization budget exceeded" in message:
                details.append("engine initialization timeout")
            elif "SpiderMonkey execution budget exceeded" in message:
                details.append("engine execution timeout")
    stderr = result.stderr or ""
    if stderr.startswith("cavetto-dev error: failed reaching "):
        details.append("RPC transport failure")
    elif stderr.startswith("cavetto-dev error: no private credential "):
        details.append("missing session credential")
    failure = RuntimeError(f"cavetto-dev {command} failed ({', '.join(details)})")
    if command == "act":
        failure.action_details = action_details
    if storage_unsupported:
        failure.storage_unsupported = True
    return failure


def android_token(adb, package: str, framework: str, tls: bool, *, timeout=45) -> str:
    """Match the active debuggable process, its ready descriptor and its private key.

    The forwarded port belongs to adb on the workstation. Only the in-app
    loopback address is valid in the device's discovery files.
    """
    if package != "app.cavetto.devhost" or framework not in ("foundation", "solid", "uikit"):
        raise ValueError("Unexpected Android test target")
    endpoint = ("https" if tls else "http") + "://127.0.0.1:8787"
    deadline = time.monotonic() + timeout

    def shell(*args):
        left = deadline - time.monotonic()
        if left <= 0:
            return None
        try:
            result = subprocess.run([*adb, "shell", "-T", *args], env=control_env(),
                                    timeout=min(5, left), capture_output=True)
        except subprocess.TimeoutExpired:
            return None
        if result.returncode or len(result.stdout) > 65536:
            return None
        return result.stdout.strip()

    def record(path):
        raw = shell("run-as", package, "cat", path)
        try:
            data = json.loads(raw) if raw else None
        except (ValueError, RecursionError):
            return None
        return data if isinstance(data, dict) else None

    while time.monotonic() < deadline:
        pid = shell("pidof", package)
        if pid and re.fullmatch(rb"[1-9][0-9]{0,9}", pid):
            prefix = f"files/cavetto-dev-data-{framework}/targets/target-{int(pid)}"
            ready = record(prefix + ".json")
            if (ready and ready.get("schema") == "cavetto-runtime-ready/v1"
                    and ready.get("tls") is tls and ready.get("rpc_endpoint") == endpoint
                    and type(ready.get("pid")) is int and ready["pid"] == int(pid)):
                key = record(prefix + ".key")
                if (key and key.get("schema") == "cavetto-local-control/v1"
                        and type(key.get("pid")) is int and key["pid"] == int(pid)
                        and key.get("rpc_endpoint") == endpoint
                        and all(isinstance(key.get(name), str) and key[name].strip()
                                and key[name] == ready.get(name)
                                for name in ("session_id", "runtime_process_instance_id"))
                        and isinstance(key.get("token"), str)
                        and re.fullmatch(r"[!-~]{32,1024}", key["token"])
                        and shell("pidof", package) == pid):
                    return key["token"]
        time.sleep(0.2)
    raise TimeoutError("No matching private Android control session. Use a debuggable test APK with adb run-as.")
