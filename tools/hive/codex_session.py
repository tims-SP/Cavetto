"""Read-only Codex CLI worker. Authentication belongs to the CLI."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time

from opencode_session import failure as classify_error

PROVIDER = "Codex CLI"
MODEL = os.environ.get("CAVETTO_CODEX_MODEL") or "codex-cli-default"
_binary = None


def _environment():
    # Do not pass arbitrary CI credentials or API keys into the worker.
    keys = ("PATH", "HOME", "CODEX_HOME", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR",
            "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "https_proxy", "http_proxy",
            "no_proxy", "SSL_CERT_FILE", "SSL_CERT_DIR")
    return {key: os.environ[key] for key in keys if key in os.environ}


def locked():
    return _binary is None


def close():
    global _binary
    _binary = None


def unlock():
    global _binary
    if not locked():
        raise RuntimeError("session already active")
    binary = shutil.which("codex")
    if not binary:
        raise RuntimeError("Codex CLI not installed")
    binary = str(Path(binary).absolute())
    status = subprocess.run([binary, "login", "status"], env=_environment(),
                            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, timeout=15)
    if status.returncode:
        raise RuntimeError("Codex CLI login required")
    _binary = binary


def token_counts(usage):
    """The CLI includes cached input in input_tokens."""
    if not isinstance(usage, dict):
        return None
    counts = {k: usage.get(k) for k in ("input_tokens", "cached_input_tokens", "output_tokens")}
    if any(type(n) is not int or not 0 <= n < 2**63 for n in counts.values()):
        return None
    if counts["cached_input_tokens"] > counts["input_tokens"]:
        return None
    return counts


def _events(text):
    """One exec prompt has one terminal turn. Never use item text as a receipt."""
    def unique(pairs):
        obj = dict(pairs)
        if len(obj) != len(pairs):
            raise ValueError("duplicate event field")
        return obj

    completed = []
    errors = []
    valid = True
    for line in text.split("\n"):
        if not line.strip():
            continue
        try:
            event = json.loads(line, object_pairs_hook=unique)
        except (ValueError, RecursionError):
            valid = False
            continue
        if not isinstance(event, dict):
            valid = False
            continue
        kind = event.get("type")
        if kind == "turn.completed":
            completed.append(token_counts(event.get("usage")))
        elif kind in ("turn.failed", "error"):
            error = event.get("error", event)
            if isinstance(error, dict) and isinstance(error.get("message"), str):
                errors.append(error["message"])
            if kind == "turn.failed":
                valid = False
    counts = completed[0] if valid and len(completed) == 1 else None
    return counts, "\n".join(errors)


def call(run, wd, agent, timeout, stdin):
    from model_session import record_usage
    binary = _binary
    if not binary:
        return 78, "", "Codex session not configured"
    # Run outside the checkout. The broker supplies all allowed material on stdin.
    with tempfile.TemporaryDirectory(prefix="cavetto-codex-") as folder:
        reply = Path(folder) / "reply"
        argv = [binary, "exec", "--json", "--ephemeral", "--skip-git-repo-check",
                "--ignore-user-config", "--sandbox", "read-only", "--color", "never",
                "-c", 'web_search="disabled"', "--output-last-message", str(reply)]
        for feature in ("shell_tool", "unified_exec", "apps", "plugins", "hooks", "multi_agent"):
            argv.extend(["--disable", feature])
        if MODEL != "codex-cli-default":
            argv.extend(["--model", MODEL])
        record_usage(None)
        rc, events, err = run(Path(folder), [*argv, "-"], timeout=timeout, stdin=stdin, env=_environment())
        counts, failure_text = _events(events)
        if rc:
            # JSON mode can put provider errors on stdout. Only classify them in memory.
            if failure_text:
                err += "\n" + failure_text
            return rc, "", err
        record_usage(counts)
        if reply.is_symlink() or not reply.is_file() or not 0 < reply.stat().st_size <= 1024 * 1024:
            return 1, "", "invalid Codex response"
        return 0, reply.read_text(encoding="utf-8"), ""


def failure(rc, err):
    if re.search(r"not logged in|please sign in|token could not be refreshed|login required", err, re.I):
        return "authentication"
    if re.search(r"usage limit|quota exceeded", err, re.I):
        return "credit"
    return classify_error(rc, err)


def suspend(window, ticket, cause, retry_after=None):
    # OpenCode's subscription meters have no bearing on this account.
    if cause == "credit":
        retry_after = max(900, retry_after or 0)
    return window.limited(ticket, time.time(), retry_after, cause=cause)
