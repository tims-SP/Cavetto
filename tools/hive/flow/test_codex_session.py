"""Codex subprocess boundary tests. No account or external endpoint required."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import graph
import agents  # Use the foreground controller’s import paths.
import capacity
import codex_session as codex
import engine


class CodexSessionTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.log = self.root / "reply.json"
        self.enterContext(patch.object(capacity, "WINDOW", capacity.ProviderWindow(self.root)))
        self.enterContext(patch.object(engine, "provider", codex))
        self.enterContext(patch.object(codex, "_binary", "/opt/test/codex"))

    def test_read_only_request_consumes_only_final_message(self):
        binary = self.root / "codex"
        binary.write_text("""#!/usr/bin/env python3
import os, sys
from pathlib import Path
argv = sys.argv[1:]
assert Path.cwd() != Path(__file__).parent
assert "PRIVATE_ENV" not in os.environ and "OPENAI_API_KEY" not in os.environ
assert "material" not in argv and sys.stdin.read().strip() == "material"
assert argv[0] == "exec" and argv[-1] == "-"
assert argv[argv.index("--sandbox") + 1] == "read-only"
assert argv[argv.index("--model") + 1] == "selected"
assert "--ephemeral" in argv and "--ignore-user-config" in argv
assert "shell_tool" in argv and "apps" in argv
reply = Path(argv[argv.index("--output-last-message") + 1])
assert reply.parent == Path.cwd()
Path(__file__).with_name("location").write_text(str(reply))
reply.write_text('{"verdict":"review"}')
print("untrusted output")
print("PRIVATE_DIAGNOSTIC", file=sys.stderr)
""")
        binary.chmod(0o700)
        with patch.dict(os.environ, PRIVATE_ENV="secret", OPENAI_API_KEY="excluded"), \
                patch.multiple(codex, MODEL="selected", _binary=str(binary)):
            result = engine.provider_call(self.root, "material", self.log, "review")
        self.assertFalse(Path((self.root / "location").read_text()).exists())
        self.assertEqual(result, {"verdict": "review"})
        meta = json.loads(self.log.with_suffix(".meta.json").read_text())
        self.assertEqual((meta["provider"], meta["model"]), ("Codex CLI", "selected"))
        self.assertNotIn("PRIVATE_DIAGNOSTIC", str(meta))

    def test_login_failure_never_attaches_worker(self):
        codex.close()
        with patch.object(codex.shutil, "which", return_value="/test/codex"), \
                patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 1)):
            with self.assertRaisesRegex(RuntimeError, "login required"):
                codex.unlock()
        self.assertTrue(codex.locked())
        self.assertEqual(codex.call(None, self.root, None, 1, "ignored")[0], 78)

    def test_bad_token_pauses_without_persisting_diagnostic(self):
        with patch.object(engine, "run", return_value=(1, "", "Please sign in again PRIVATE")):
            with self.assertRaises(capacity.ProviderPaused) as error:
                engine.provider_call(self.root, "content", self.log, "review")
        self.assertEqual(error.exception.cause, "authentication")
        self.assertFalse(self.log.exists())
        self.assertNotIn("PRIVATE", "".join(p.read_text() for p in self.root.glob("*.json")))

    def test_missing_reply_is_not_a_successful_probe(self):
        rc, out, _ = codex.call(lambda *a, **k: (0, '{"ready":true}', ''), self.root, None, 2, "check")
        self.assertNotEqual(rc, 0)
        self.assertEqual(out, "")

    def test_timeout_propagates_and_removes_private_folder(self):
        folders = []
        def slow(folder, *args, **kwargs):
            folders.append(folder)
            raise subprocess.TimeoutExpired("codex", 2)
        with self.assertRaises(subprocess.TimeoutExpired):
            codex.call(slow, self.root, None, 2, "material")
        self.assertFalse(folders[0].exists())

    def test_codex_limit_does_not_query_opencode(self):
        with patch("opencode_session.go_usage") as usage, \
                patch.object(engine, "run", return_value=(1, "", "HTTP 429 Retry-After: 120")):
            with self.assertRaises(capacity.ProviderPaused) as error:
                engine.provider_call(self.root, "content", self.log, "review")
        self.assertEqual(error.exception.cause, "429")
        usage.assert_not_called()
        with self.assertRaises(capacity.ProviderPaused):
            engine.probe_provider(login_probe=True)

    def test_reauthenticated_probe_is_exclusive_and_cannot_admit_work_before_success(self):
        import time
        window = capacity.WINDOW
        now = time.time()
        window.limited(window.enter(now), now, 900, cause="authentication")
        with self.assertRaises(capacity.ProviderPaused):
            engine.probe_provider()

        def check(*args, **kwargs):
            self.assertEqual(kwargs["stdin"], engine.PROBE + "\n")
            with self.assertRaises(capacity.ProviderPaused):
                window.enter(now, login_probe=True)
            with self.assertRaises(capacity.ProviderPaused):
                window.enter(now)
            return 0, '{"ready":true}', ""

        with patch.object(engine, "run", side_effect=check):
            engine.probe_provider(login_probe=True)
        self.assertEqual(window.status()["failures"], 0)
