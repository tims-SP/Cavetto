import contextlib
import io
import sqlite3
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch

import release
from evolve import Invalid, validate
from scheduler import SEATS, Job, execute, lock


class Tests(unittest.TestCase):
    def setUp(self):
        self.dir = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))

    def test_queue(self):
        self.assertEqual(sum(SEATS.values()), 48)
        order = []
        jobs = [Job("b", "write", lambda: order.append(2), ("a",)), Job("a", "read", lambda: order.append(1))]
        for _ in range(2):
            self.assertEqual(set(execute(self.dir, jobs, "a").values()), {"done"})
        self.assertEqual(order, [1, 2])
        with self.assertRaises(ValueError):
            execute(self.dir, jobs, "b")

    def test_cycle_unknown_duplicate(self):
        a = Job("a", "read", lambda: 1)
        for jobs in [
            [a, a],
            [Job("a", "bad", lambda: 1)],
            [Job("a", "read", lambda: 1, ("b",))],
            [Job("a", "read", lambda: 1, ("a",))],
        ]:
            with self.assertRaises(ValueError):
                execute(self.dir, jobs, "a")

    def test_retry(self):
        def failing():
            raise RuntimeError("bad")

        jobs = [
            Job("bad", "test", failing),
            Job("child", "integrate", lambda: 1, ("bad",)),
            Job("ok", "test", lambda: 1),
        ]
        self.assertEqual(execute(self.dir, jobs, "v"), dict(bad="blocked", child="waiting", ok="done"))
        jobs[0] = Job("bad", "test", lambda: 2)
        self.assertEqual(set(execute(self.dir, jobs, "v", retry=True).values()), {"done"})
        with contextlib.closing(sqlite3.connect(self.dir / "flow.sqlite")) as c:
            self.assertEqual(c.execute("select attempt from jobs where id='ok'").fetchone()[0], 1)
            c.execute("update jobs set state='running' where id='child'")
            c.commit()
        self.assertEqual(execute(self.dir, jobs, "v")["child"], "done")

    def test_queue_lock(self):
        with lock(self.dir / "queue.lock"), self.assertRaises(RuntimeError):
            execute(self.dir, [], "x")

    def test_resource_and_review_exclusive(self):
        for role, res in [("review", ""), ("write", "same-file")]:
            active = threading.Lock()

            def job():
                if not active.acquire(False):
                    raise RuntimeError("collision")
                time.sleep(0.01)
                active.release()

            jobs = [Job(str(i), role, job, (), res) for i in range(4)]
            self.assertEqual(set(execute(self.dir / role, jobs, "1").values()), {"done"})

    def test_bypass_busy_head(self):
        ran = threading.Event()

        def wait():
            if not ran.wait(1):
                raise RuntimeError("lost parallelism")

        jobs = [Job("a", "review", wait), Job("b", "review", lambda: None), Job("c", "test", ran.set)]
        self.assertEqual(set(execute(self.dir, jobs, "1", limit=2).values()), {"done"})

    def test_provider_stop(self):
        def fail():
            raise RuntimeError("provider rate limited")

        jobs = [Job("a", "read", fail), Job("b", "test", lambda: None)]
        self.assertEqual(execute(self.dir, jobs, "1", limit=1), {"a": "blocked", "b": "waiting"})

    def test_scope(self):
        ok = "def f(x): return x"
        for src in [
            "def g(x): return x",
            "def f(x): import os",
            "def f(x): return open(x)",
            "def f(x): return x.__class__",
            ok + "\nx=1",
        ]:
            with self.assertRaises(Invalid):
                validate(src, ok, "f")

    def test_rollout_rollback(self):
        root = self.dir
        path = root / "x.py"
        path.write_text("old")
        actions = [(path, "old", "new")]
        with (
            patch.object(release, "ROOT", root),
            patch.object(release, "HERE", root),
            patch.object(release, "LOCK", root / "phase1.lock"),
            patch.object(release, "JOURNAL", root / "tx"),
            patch.object(release, "verify_bundle", return_value=actions),
            patch.object(release, "guard", side_effect=Invalid("test failure")),
        ):
            with self.assertRaises(Invalid):
                release.switch(root, "bad-digest")
            with self.assertRaises(Invalid):
                release.switch(root, release.fingerprint(actions))
            self.assertEqual(path.read_text(), "old")
            self.assertFalse(release.JOURNAL.exists())


class Planning(unittest.TestCase):
    def test_inherit_priority(self):
        from intake import intake

        def task(k, p, deps):
            return dict(
                id=k,
                title=k,
                status="部分完成",
                priority=p,
                dependencies=deps,
                feature="f",
                source="ref #172",
                next="verify",
            )

        tasks = [task("c", "P0", ["b"]), task("b", "P1", ["a"]), task("a", "P2", []), task("d", "P1", [])]
        snapshot = {
            "asof": "now",
            "items": [dict(kind="issue", number=17, url="https://github.com/tims-SP/Cavetto/issues/17")],
        }
        product = {"features": [], "delivery": {"tasks": tasks, "resume": "one"}}
        result = intake(product, snapshot)
        self.assertEqual(result["pending"][0]["id"], "a")
        self.assertEqual(result["pending"][0]["effective"], 0)
        self.assertFalse(result["github"][0]["references"])
        tasks[2]["dependencies"] = ["c"]
        with self.assertRaises(ValueError):
            intake(product, snapshot)

    def test_bad_cached_citation(self):
        import json
        from control import audit_rows

        job = dict(key="p", id=1, group="r", file="f", first=1, last=1, question="?", lines=["hello world"])
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "001.json"
            from tasks import BASE

            old = {
                **job,
                "base": BASE,
                "quote": "hello world",
                "answer": "a",
                "test": "t",
                "matches": [1],
                "state": "cited",
            }
            path.write_text(json.dumps(old))
            audit_rows(Path(tmp), [job])
            for field, value in [("key", "q"), ("base", "moved"), ("matches", [2]), ("quote", "not there")]:
                path.write_text(json.dumps({**old, field: value}))
                with self.assertRaises(Invalid):
                    audit_rows(Path(tmp), [job])

    def test_review_returns_to_developer(self):
        import evolve

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            folder = root / "pick"
            folder.mkdir()
            code = "def pick(ready, free):\n    return None"
            for n in ("original.py", "candidate.py", "before.py"):
                (folder / n).write_text(code)
            (folder / "change.patch").write_text("test fixture")
            (folder / "baseline.json").write_text('{"failed":1}')
            verdict = {"reason": "test", "limits": [], "blocking": [], "verdict": "pass"}
            with (
                patch.object(evolve, "check", return_value={"failed": 0}),
                patch.object(evolve, "develop") as develop,
                patch.object(
                    evolve,
                    "ask",
                    side_effect=[{**verdict, "blocking": ["fix"], "verdict": "repair"}, verdict],
                ),
            ):
                self.assertIn("reviewed", evolve.review(root, "pick"))
                self.assertIn("fix", develop.call_args.args[2])


if __name__ == "__main__":
    unittest.main()
