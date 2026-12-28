"""Single-app Web Preview evidence. No browser or live bridge is required."""

import importlib.util
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


TOOLS = Path(__file__).resolve().parents[1]


class TestWebWorkerProof(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        suite = TOOLS / "e2e"
        with patch.object(sys, "path", [str(suite), *sys.path]):
            spec = importlib.util.spec_from_file_location("web_chrome_e2e", suite / "run-web-chrome-e2e.py")
            cls.harness = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(cls.harness)
        pin = json.loads((TOOLS / "mozjs_prebuilt_manifest.json").read_text())["version"]
        cls.engine = "JavaScript-C" + pin.partition("-")[0]

    def state(self, page="first", generation=1, frame=3, **fields):
        proof = dict(engine=self.engine, instances=1, nodes=175, revision=1)
        proof.update(fields)
        return dict(engine="spidermonkey-worker", generation=generation, frameSeq=frame, sceneRevision=2,
                    browserReports=dict(pageBootId=page, workerBooted=True, backend="rune", renderer="cpu",
                                        spiderMonkeyProof=proof))

    def test_single_app_requires_a_live_worker_proof(self):
        check = self.harness.verify_worker
        self.assertIs(check(self.state(), [], "started"), True)
        for field, bad in (("instances", 0), ("instances", 2), ("instances", 8), ("instances", True),
                           ("instances", 1.0), ("nodes", 0), ("nodes", True), ("engine", "other"),
                           ("revision", 0), ("revision", True), ("revision", 3)):
            with self.subTest(field=field, value=bad), self.assertRaises(AssertionError):
                check(self.state(**{field: bad}), [], "started")
        for field in ("instances", "nodes", "engine", "revision"):
            state = self.state()
            del state["browserReports"]["spiderMonkeyProof"][field]
            with self.subTest(missing=field), self.assertRaises(AssertionError):
                check(state, [], "started")
        for key, value in (("workerBooted", 1), ("pageBootId", ""), ("spiderMonkeyProof", None)):
            state = self.state()
            state["browserReports"][key] = value
            with self.subTest(key=key), self.assertRaises(AssertionError):
                check(state, [], "started")

    def test_hot_reload_requires_the_same_page_and_a_new_generation(self):
        check, workers = self.harness.verify_worker, []
        check(self.state(), workers, "started")
        hot = self.state(generation=2, frame=8)
        for invalid in (self.state("other", 2, 8), self.state(frame=8),
                        self.state(generation=3, frame=8), self.state(generation=2, frame=3),
                        self.state(generation=2, frame=8, instances=2)):
            with self.subTest(hot=invalid), self.assertRaises(AssertionError):
                check(invalid, workers, "reloaded", generation_id="gen-2")
        with self.assertRaises(AssertionError):
            check(hot, workers, "reloaded", generation_id="gen-3")
        self.assertIs(check(hot, workers, "reloaded", generation_id="gen-2"), True)

    def test_page_refresh_requires_a_new_page_and_the_same_generation(self):
        check, workers = self.harness.verify_worker, []
        check(self.state(), workers, "started")
        check(self.state(generation=2, frame=8), workers, "reloaded", generation_id="gen-2")
        for invalid in (self.state("first", 2, 11), self.state("second", 3, 11),
                        self.state("second", 2, 8), self.state("second", 2, 11, instances=8),
                        self.state("second", 2, 11, engine="JavaScript-C0.0")):
            with self.subTest(refresh=invalid), self.assertRaises(AssertionError):
                check(invalid, workers, "refreshed")
        self.assertIs(check(self.state("second", 2, 11), workers, "refreshed"), True)


if __name__ == "__main__":
    unittest.main()
