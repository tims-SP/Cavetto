import io
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

from PIL import Image

from tools.e2e.foundation_motion import check_reader_progress
from tools.verify_core_evidence import verify_backend
from tools.verify_core_targets import check_inputs, check_web_boots, digest, screenshot, verify


class CoreTargetChecks(unittest.TestCase):
    def test_backend_requires_the_live_window_or_worker(self):
        for target, execution in (("linux", "native-window"), ("web", "web-wasi-worker")):
            verify_backend({"backend": "rune", "executionMode": execution}, target)
            for invalid in ({"executionMode": execution}, {"backend": "null", "executionMode": execution},
                            {"backend": "rune", "executionMode": "native-headless"}):
                with self.subTest(target=target, invalid=invalid), self.assertRaises(ValueError):
                    verify_backend(invalid, target)

    def test_rejects_build_only_and_wrong_revision(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "report.zip"
            with zipfile.ZipFile(path, "w") as z:
                z.writestr("revision.txt", "a" * 40)
                z.writestr("target.txt", "ios-simulator")
            with self.assertRaisesRegex(ValueError, "revision"):
                verify(path, "b" * 40)
            with self.assertRaisesRegex(KeyError, "ios/foundation/report.json"):
                verify(path, "a" * 40)

    def test_checks_pixels_and_dev_cli_digest(self):
        canvas = Image.new("RGB", (64, 64))
        with zipfile.ZipFile(io.BytesIO(), "w") as z:
            for name in ("blank", "control", "bad"):
                if name != "blank":
                    canvas.paste((0, 255, 0), (0, 0, 32, 32))
                stream = io.BytesIO()
                canvas.save(stream, format="PNG")
                raw = stream.getvalue()
                z.writestr(name + ".png", raw)
                proof = {"byte_size": len(raw), "sha256": digest(raw) if name != "bad" else "0" * 64}
                z.writestr(name + ".json", json.dumps({"data": {"artifact": proof}}))
                if name == "control":
                    screenshot(z, name, {"sha256": digest(raw)})
                else:
                    with self.assertRaisesRegex(ValueError, name):
                        screenshot(z, name, {"sha256": digest(raw)})

    def test_every_boot_must_match_the_explicit_application_set(self):
        for name, count in (("references-chromium", 3), ("signed-chromium", 5)):
            boot = {"instances": 8, "engine": "JavaScript-C153", "nodes": 79, "toHostFrameMs": 300}
            flow = {"browser": "chromium", "boots": [boot.copy() for _ in range(count)]}
            check_web_boots(flow, name)
            flow["boots"][-1]["instances"] = 4
            with self.assertRaisesRegex(ValueError, "instances"):
                check_web_boots(flow, name)
            for item in flow["boots"]:
                item["instances"] = 4
            with self.assertRaisesRegex(ValueError, "8 live"):
                check_web_boots(flow, name)

    def test_compact_requires_deck_and_changed_receipt_in_current_evidence(self):
        actions = ("nav-apps nav-activity nav-control nav-settings theme-light theme-dark nav-home nav-reader "
                   "nav-board nav-reader article-next article-prev article-next article-prev collect "
                   "skin-deck nav-reader article-next article-prev skin-switch nav-board "
                   "skin-switch nav-reader nav-board save-as save-cancel save-as save-documents skin-switch "
                   "nav-reader nav-board save-as skin-switch save-stop nav-board save-as save-documents "
                   "nav-files nav-board save-as save-documents nav-board nav-board save-as save-archive "
                   "storage-cleanup-caches nav-board board-remove").split()
        captures = ("00-home 00-apps 00-activity 00-control 00-settings-light "
                    "motion-turn motion-reverse 01-reader 02-board 02-deck 03-sidebar 04-picker "
                    "task-waiting task-cancelled 05-saved 05-changed").split()
        flow = {"actions": [[key, i] for i, key in enumerate(actions)], "captures": dict.fromkeys(captures)}
        with self.assertRaisesRegex(ValueError, "cache cleanup"):
            check_inputs(flow, "linux", "compact")
        flow["cache_cleanup"] = "ui"
        check_inputs(flow, "linux", "compact")
        with self.assertRaisesRegex(ValueError, "sequence"):
            check_inputs(dict(flow, actions=flow["actions"][8:]), "linux", "compact")
        flow["actions"].pop(-3)
        with self.assertRaisesRegex(ValueError, "sequence"):
            check_inputs(flow, "linux", "compact")
        flow["cache_cleanup"] = "cli"
        check_inputs(flow, "linux", "compact")
        flow["captures"].pop("05-changed")
        flow["captures"]["irrelevant"] = None
        with self.assertRaisesRegex(ValueError, "screenshots"):
            check_inputs(flow, "linux", "compact")
        flow["actions"][15][0] = "nav-reader"
        with self.assertRaisesRegex(ValueError, "sequence"):
            check_inputs(flow, "linux", "compact")

    def test_reader_progress_requires_measured_reversal(self):
        samples = [{"delta_ms": ms, "resolved": value, "bounds": round(value)}
                   for ms, value in ((90, 26.95), (45, 22.81), (135, 16))]
        check_reader_progress(samples, 2)
        for key, value in (("bounds", 18), ("resolved", 19), ("delta_ms", 90)):
            with self.subTest(key=key), self.assertRaises(ValueError):
                check_reader_progress([*samples[:2], dict(samples[-1], **{key: value})], 2)
