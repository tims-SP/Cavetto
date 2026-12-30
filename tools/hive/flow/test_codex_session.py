"""Codex subprocess boundary tests. No account or external endpoint required."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
import unittest
from unittest.mock import patch

import graph
import agents  # Use the foreground controller’s import paths.
import capacity
import codex_session as codex
import engine
import model_session
import throughput
from ledger import timing


class CodexSessionTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.log = self.root / "reply.json"
        self.enterContext(patch.object(capacity, "WINDOW", capacity.ProviderWindow(self.root)))
        self.enterContext(patch.object(capacity, "ROOT", self.root))
        self.enterContext(patch.object(agents, "I", self.root))
        self.enterContext(patch.object(engine, "provider", codex))
        self.enterContext(patch.object(model_session, "provider", codex))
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
assert "--ephemeral" in argv and "--ignore-user-config" in argv and "--json" in argv
assert "shell_tool" in argv and "apps" in argv
reply = Path(argv[argv.index("--output-last-message") + 1])
assert reply.parent == Path.cwd()
Path(__file__).with_name("location").write_text(str(reply))
reply.write_text('{"verdict":"review"}')
print('{"type":"item.completed","item":{"text":"PRIVATE_ITEM"}}')
print('{"type":"turn.completed","usage":{"input_tokens":100,"cached_input_tokens":70,"output_tokens":8,"other":"PRIVATE_EXTRA"}}')
print("PRIVATE_DIAGNOSTIC", file=sys.stderr)
""")
        binary.chmod(0o700)
        with patch.dict(os.environ, PRIVATE_ENV="secret", OPENAI_API_KEY="excluded"), \
                patch.multiple(codex, MODEL="selected", _binary=str(binary)):
            result = agents.ask(self.root, "material", self.log, "review")
        self.assertFalse(Path((self.root / "location").read_text()).exists())
        self.assertEqual(result, {"verdict": "review"})
        meta = json.loads(self.log.with_suffix(".meta.json").read_text())
        self.assertEqual((meta["provider"], meta["model"]), ("Codex CLI", "selected"))
        self.assertNotIn("PRIVATE_DIAGNOSTIC", str(meta))
        row = json.loads((self.root / "usage.jsonl").read_text())
        self.assertEqual(row["tokens"], dict(input_tokens=100, cached_input_tokens=70, output_tokens=8))
        self.assertNotIn("flow_scope", row)
        self.assertNotIn("PRIVATE", str(row))
        self.assertNotIn("material", str(row))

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

    def test_only_one_valid_completed_turn_can_supply_counts(self):
        counts = dict(input_tokens=10, cached_input_tokens=7, output_tokens=5)
        event = json.dumps(dict(type="turn.completed", usage=counts))
        self.assertEqual(codex._events(event)[0], counts)
        for bad in (None, {}, dict(counts, input_tokens=-1), dict(counts, cached_input_tokens=11),
                    dict(counts, output_tokens=True), dict(counts, input_tokens="30"), dict(counts, output_tokens=4.5)):
            self.assertIsNone(codex._events(json.dumps(dict(type="turn.completed", usage=bad)))[0])
        for malformed in ("", event + "\n" + event, event + "\n{", '{"type":"turn.failed"}\n' + event,
                          event.replace('"usage":', '"usage":{}, "usage":'), event.replace("turn.", "item.")):
            self.assertIsNone(codex._events(malformed)[0])

    def use_events(self, emit):
        # Keep the broker, session wrapper, queue and file locks real. Replace only the CLI transport.
        call = codex.call

        def transport(folder, argv, *, stdin, **kwargs):
            reply, events, rc = emit(stdin.strip())
            Path(argv[argv.index("--output-last-message") + 1]).write_text(reply)
            return rc, events, ""

        self.enterContext(patch.object(codex, "call", lambda _, *args: call(transport, *args)))

    def test_recovery_probe_and_throttle_do_not_supply_a_previous_usage(self):
        usage = '{"type":"turn.completed","usage":{"input_tokens":80,"cached_input_tokens":1,"output_tokens":9}}'
        replies = iter([('{"ready":true}', usage, 0), ('{}', '', 0), ('bad reply', usage, 0),
                        ('', '{"type":"turn.failed","error":{"message":"HTTP 429 PRIVATE"}}', 1)])
        self.use_events(lambda _: next(replies))
        window = capacity.WINDOW
        window.limited(window.enter(time.time()-90), time.time()-75)
        self.assertEqual(agents.ask(self.root, "work", self.log, "review"), {})
        with self.assertRaises(engine.Invalid):
            agents.ask(self.root, "work", self.root/"invalid.json", "review")
        for _ in range(2):
            with self.assertRaises(capacity.ProviderPaused) as error:
                agents.ask(self.root, "work", self.root/"retry.json", "review")
            self.assertEqual(error.exception.cause, "429")
        rows = list(map(json.loads, (self.root / "usage.jsonl").read_text().splitlines()))
        self.assertIsNone(rows[0]["tokens"])
        self.assertEqual(rows[1]["tokens"]["input_tokens"], 80)
        self.assertIsNone(rows[2]["tokens"])
        self.assertNotIn("tokens", rows[3])
        summary = timing(self.root / "usage.jsonl")["codex_tokens"]
        self.assertEqual((summary["measured"], summary["missing"], summary["totals"]["total_tokens"]),
                         (1, 2, 89))
        self.assertNotIn("PRIVATE", "".join(p.read_text() for p in self.root.glob("*.json*")))

    def test_failed_call_keeps_its_scope_without_a_token_receipt(self):
        scope = graph.identity(["a"*40, "review"])
        with model_session.usage_scope(scope), patch.object(agents, "provider_call", side_effect=TimeoutError):
            with self.assertRaises(TimeoutError):
                agents.ask(self.root, "work", self.log, "review")
        path = self.root / "usage.jsonl"
        row = json.loads(path.read_text())
        self.assertEqual((row["flow_scope"], row["outcome"]), (scope, "error"))
        self.assertNotIn("tokens", row)
        self.assertEqual(timing(path)["codex_tokens"], dict(measured=0, missing=1, totals=None))

    def test_concurrent_flow_calls_keep_their_own_run_and_tokens(self):
        barrier = threading.Barrier(2)
        db = self.root / 'jobs'
        rev = 'a'*40

        def emit(prompt):
            barrier.wait(5)
            usage = dict(input_tokens=int(prompt), cached_input_tokens=2, output_tokens=3)
            return '{}', json.dumps(dict(type="turn.completed", usage=usage)), 0

        def work(ctx):
            # A receipt filename cannot identify the run.
            reply = agents.ask(self.root, str(ctx.spec.params["size"]), self.root/(ctx.token+".json"), "review")
            return graph.Result(reply)

        self.use_events(emit)
        groups = []
        for name, size in (("first", 18), ("second", 42)):
            flow = graph.Flow(db, name, rev, "b"*40, {"model": graph.Action(work, True)}, window=capacity.WINDOW)
            flow.add([graph.Spec("one", "model", dict(size=size), attempts=1)])
            groups.append(flow)
        self.assertEqual(graph.Fleet(groups).run(), {"first": {"one": "done"}, "second": {"one": "done"}})
        for names, total in ((("first",), 21), (("second",), 45), ((), 66)):
            actual = throughput.report(db, rev, runs=names)["codex_tokens"]
            self.assertEqual(actual["totals"]["total_tokens"], total)
            self.assertEqual(actual["missing"], 0)
