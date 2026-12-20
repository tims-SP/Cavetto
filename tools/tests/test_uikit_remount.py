"""Check the evidence required at a UI Kit panel handoff and interruption."""
import copy
import io
import json
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
import unittest
import zipfile

from PIL import Image

from tools.e2e import uikit_remount as probe
from tools.verify_remount import check_handoff, check_remount, verify_remount_pair


RECORDED = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/remount"


class RemountTest(unittest.TestCase):
    def test_detached_target_rejects_only_a_confirmed_missing_node(self):
        def receipt(code, text, ok=False, result=2):
            return CompletedProcess([], result, json.dumps({
                "ok": ok, "error": {"code": code, "message": text},
            }), "secret")
        expected = "NODE_NOT_FOUND: id='close'"
        code = "HOST_ACTION_FAILED"
        self.assertEqual(probe.check_missing("close", receipt(code, expected))["reason"], "NODE_NOT_FOUND")
        for reply in (receipt(code, expected, result=0), receipt(code, expected, ok=True),
                      receipt("HOST_ACTION_RESULT_UNKNOWN", expected), receipt(code, "secret"),
                      receipt(code, "NODE_NOT_FOUND: id='another'"), CompletedProcess([], 2, "secret", "")):
            with self.assertRaises(AssertionError) as raised:
                probe.check_missing("close", reply)
            self.assertNotIn("secret", str(raised.exception))

    def test_leftover_group_fails_even_after_removing_all_identities_and_tracks(self):
        graph = {"groups": [], "identities": [], "tracks": []}
        probe.check_graph(graph, False)
        # The original regression, recorded after switching from Motion to Overlays.
        with self.assertRaises(AssertionError):
            probe.check_graph(dict(graph, groups=[{"group_id": probe.GROUP}]), False)
        graph["identities"] = [{"element_id": name} for name in (probe.BOX, *probe.ENDPOINTS)]
        graph["groups"] = [{"group_id": probe.GROUP}]
        graph["tracks"] = [{"track_id": probe.BOX + "-width", "group_id": probe.GROUP}]
        probe.check_graph(graph, True)
        graph["tracks"][0]["group_id"] = "old"
        with self.assertRaises(AssertionError):
            probe.check_graph(graph, True)

    def test_expired_proxy_must_clear_its_bounds_and_cannot_resurface(self):
        session = dict(shared_id="showcase-hero", session_id="showcase-hero-transition",
                       source_element_id="hero-thumb", target_element_id="hero-detail",
                       status="evicted", eviction_reason="SharedElement unmounted",
                       proxy_kind=None, proxy_bounds=None)
        frame = dict(snapshot=dict(sessions=[session], clock_mode="deterministic_test",
                                   trace_dropped_events=0, active_track_count=0,
                                   tracks=[], resolved_values=[]), presentation=dict(proxies=[]))
        probe.check_transition(frame, probe.ENDPOINTS, False)
        for key, value in (("proxy_bounds", {}), ("status", "completed"), ("eviction_reason", None)):
            stale = copy.deepcopy(frame)
            stale["snapshot"]["sessions"][0][key] = value
            with self.assertRaises(AssertionError):
                probe.check_transition(stale, probe.ENDPOINTS, False)
        with self.assertRaises(AssertionError):
            probe.check_transition(frame, probe.ENDPOINTS[::-1], False)
        frame["presentation"]["proxies"].append({})
        with self.assertRaises(AssertionError):
            probe.check_transition(frame, probe.ENDPOINTS, False)

    def test_cycles_require_fresh_revisions_replayed_geometry_and_preserved_model(self):
        cycles = [dict(revisions=list(range(i * 6 + 1, i * 6 + 7)),
                       frames=[10 + 10 * i, 12 + 10 * i, 13 + 10 * i],
                       active=dict(proxy_bounds={"width": 200 if i % 2 else 130}),
                       widths=[240, 120] if i % 2 else [120, 240]) for i in range(3)]
        probe.check_cycles(cycles)
        for key, value in (("frames", [30, 30, 31]), ("widths", [240, 120]),
                           ("active", {"proxy_bounds": {"width": 131}}),
                           ("revisions", [12, 13, 14, 15, 16, 17])):
            wrong = copy.deepcopy(cycles)
            wrong[2][key] = value
            with self.assertRaises(AssertionError):
                probe.check_cycles(wrong)

    def test_change_outside_modal_does_not_prove_that_it_closed(self):
        with TemporaryDirectory() as tmp:
            opened, closed = Path(tmp) / "opened.png", Path(tmp) / "closed.png"
            bounds = dict(x=5, y=5, width=10, height=10)
            image = Image.new("RGB", (20, 20))
            image.save(closed)
            image.paste("white", (0, 0, 20, 5))
            image.save(opened)
            with self.assertRaises(AssertionError):
                probe.dialog_contrast(bounds, opened, closed)
            image.paste("white", (5, 5, 15, 15))
            image.save(opened)
            self.assertEqual(probe.dialog_contrast(bounds, opened, closed), 100)

class RemountArchiveTest(unittest.TestCase):
    def check_archive(self, target, *, corrupt=None):
        root = RECORDED / target
        with zipfile.ZipFile(io.BytesIO(), "w") as archive:
            for file in root.rglob("*"):
                if not file.is_file():
                    continue
                path = file.relative_to(root).as_posix()
                data = file.read_bytes()
                if corrupt:
                    data = corrupt(path, data)
                archive.writestr("remount/" + path, data)
            return check_remount(archive, target)

    def test_real_regression_and_same_source_window_and_chromium(self):
        observed = json.loads((RECORDED / "observed.json").read_text())
        self.assertEqual(len(observed["before"]["detached"]), 2)
        for stale in observed["before"]["detached"]:
            with self.assertRaisesRegex(AssertionError, "groups"):
                probe.check_graph(stale["graph"], False)
        reports = {}
        for target in ("linux", "web"):
            with self.subTest(platform=target):
                result = self.check_archive(target)
                self.assertEqual((result["cycles"], result["screens"]), (3, 9))
                self.assertEqual(result["bundle_sha256"], observed["shared"]["dist/uikit-showcase.debug.js"])
                reports[target] = {"remount": result}
        verify_remount_pair(reports)
        reports["linux"]["remount"]["bundle_sha256"] = "c" * 64
        with self.assertRaisesRegex(ValueError, "different inputs"):
            verify_remount_pair(reports)

    def test_wrong_capture_source_or_reused_operation_is_rejected(self):
        def corrupt(path, data):
            if path != "screens/cycle-1-hero.json":
                return data
            item = json.loads(data)
            item["data"]["captureSource"] = "canvas_readback"
            return json.dumps(item)
        with self.assertRaisesRegex(ValueError, "capture receipt"):
            self.check_archive("linux", corrupt=corrupt)

        first = json.loads((RECORDED / "web/screens/cycle-1-hero.json").read_text())
        def reuse(path, data):
            if path != "screens/cycle-2-hero.json":
                return data
            item = json.loads(data)
            item["operationId"] = item["data"]["artifact"]["operation_id"] = first["operationId"]
            return json.dumps(item)
        with self.assertRaisesRegex(ValueError, "duplicate capture"):
            self.check_archive("web", corrupt=reuse)

    def test_interruption_requires_physical_input_and_stale_node_denial(self):
        live = json.loads((RECORDED / "web/report.json").read_text())
        row, actions = live["cycles"][0], live["routed_inputs"][:3]
        check_handoff(row, 0, actions)
        mutations = {
            "unmounted": row["mounted"], "evicted": row["active"], "box_removed": "old",
            "dialog_removed": "old", "owner": {**row["owner"], "node": False},
            "dismiss": "Escape", "hero_click": None, "rejected": row["rejected"][:1],
        }
        for key, value in mutations.items():
            with self.subTest(field=key), self.assertRaises(ValueError):
                check_handoff({**row, key: value}, 0, actions)
        with self.assertRaisesRegex(ValueError, "wrong remount action"):
            check_handoff(row, 0, actions[::-1])
