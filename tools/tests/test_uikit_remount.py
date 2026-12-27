"""Check the evidence required at a UI Kit panel handoff and interruption."""
import copy
import hashlib
import io
import json
from pathlib import Path
import subprocess
from subprocess import CompletedProcess
import sys
from tempfile import TemporaryDirectory
import unittest
import zipfile

from PIL import Image

from tools.e2e import uikit_remount as probe
from tools.verify_remount import check_handoff, check_remount, verify_remount_pair


EVIDENCE = Path(__file__).resolve().parents[2] / "docs/evidence"
RECORDED = EVIDENCE / "rune-linux-2026-12-19/remount"
CURRENT = EVIDENCE / "rune-linux-2026-12-20/remount"


class RemountTest(unittest.TestCase):
    def test_long_gate_requests_one_bounded_lease_and_short_runs_keep_the_default(self):
        for cycles in (None, 2, 3):
            self.assertEqual(probe.controller_args(cycles), ("acquire", "--role", "controller"))
        for cycles, seconds in ((55, 1770), (110, 3420), (120, 3600), (500, 3600)):
            with self.subTest(cycles=cycles):
                self.assertEqual(probe.controller_args(cycles),
                                 ("acquire", "--role", "controller", "--ttl-secs", str(seconds)))

    def test_expiry_surfaces_a_diagnostic_and_never_counts_as_stale_node_evidence(self):
        reply = CompletedProcess([], 2, json.dumps({
            "ok": False, "error": {"code": "PERMISSION_DENIED", "message": "controller lease expired"},
        }), "secret")
        with self.assertRaisesRegex(AssertionError, "controller lease expired") as failure:
            probe.check_missing("close", reply)
        self.assertNotIn("secret", str(failure.exception))

    def test_optimized_python_cannot_publish_cli_acceptance(self):
        script = Path(__file__).resolve().parents[1] / 'e2e/run-uikit-cli-suite.py'
        with TemporaryDirectory() as work:
            for args in ([], ['--remount-cycles', '3']):
                with self.subTest(args=args):
                    result = subprocess.run(
                        [sys.executable, '-B', '-O', str(script), '--out', 'report.json',
                         '--cli-bin', 'absent-cli', *args],
                        cwd=work, text=True, capture_output=True, timeout=30,
                    )
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn('requires Python assertions', result.stderr)
                    self.assertNotIn('Traceback', result.stderr)
                    self.assertNotIn('_PASS:', result.stdout)
                    self.assertFalse((Path(work) / 'report.json').exists())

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

    def test_initial_shimmer_must_finish_before_the_first_panel_switch(self):
        track = {"track_id": "showcase-skeleton-shimmer", "state": "completed"}
        snapshot = {"active_track_count": 0, "tracks": [track]}
        probe.check_initial_motion(snapshot)
        for state in ("running", "cancelled", "unsupported"):
            with self.subTest(state=state), self.assertRaises(AssertionError):
                probe.check_initial_motion(dict(snapshot, tracks=[dict(track, state=state)]))
        with self.assertRaises(AssertionError):
            probe.check_initial_motion(dict(snapshot, active_track_count=1))
        with self.assertRaises(AssertionError):
            probe.check_graph({"groups": [], "identities": [], "tracks": [track]}, False)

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
                       owner=dict(node=2 * i + 1), dialog_owner=dict(node=2 * i + 2),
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

    def test_handoff_rejects_frame_regression_and_recycled_owners(self):
        cycles = json.loads((CURRENT / "linux/screens/cycles.json").read_text())
        for key, value in (("frames", [1, 2, 3]), ("frames", [True, 7, 9]),
                           ("owner", cycles[0]["owner"]), ("dialog_owner", cycles[0]["dialog_owner"]),
                           ("dialog_owner", cycles[1]["owner"])):
            with self.subTest(key=key, value=value), self.assertRaises(AssertionError):
                probe.check_cycles([cycles[0], dict(cycles[1], **{key: value})])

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
    def check_archive(self, target, *, corrupt=None, base=CURRENT):
        root = base / target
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
        with self.assertRaisesRegex(AssertionError, "proxy pixels"):
            self.check_archive("web", base=RECORDED)
        current = json.loads((CURRENT / "observations.json").read_text())
        reports = {}
        for target in ("linux", "web"):
            with self.subTest(platform=target):
                result = self.check_archive(target)
                self.assertEqual((result["cycles"], result["screens"]), (3, 9))
                self.assertEqual(result["bundle_sha256"], current["artifacts"]["dist/uikit-showcase.debug.js"])
                reports[target] = {"remount": result}
        verify_remount_pair(reports)
        reports["linux"]["remount"]["bundle_sha256"] = "c" * 64
        with self.assertRaisesRegex(ValueError, "different inputs"):
            verify_remount_pair(reports)

    def test_draws_must_bracket_each_host_input_even_if_all_counters_increase(self):
        def early(path, data):
            if path not in ("report.json", "screens/cycles.json"):
                return data
            item = json.loads(data)
            cycles = item["cycles"] if path == "report.json" else item
            for i, row in enumerate(cycles):
                row["frames"] = [i * 3 + n for n in (1, 2, 3)]
            return json.dumps(item)

        for target in ("linux", "web"):
            with self.subTest(target=target), self.assertRaisesRegex(AssertionError, "input frame"):
                self.check_archive(target, corrupt=early)

    def test_immediate_input_frame_can_equal_the_preceding_draw(self):
        report = json.loads((CURRENT / "web/report.json").read_text())
        rows, actions = report["cycles"], report["routed_inputs"]
        actions[2]["frameId"] = "web-frame-" + str(rows[0]["frames"][1])
        actions[3]["frameId"] = "web-frame-" + str(rows[0]["frames"][2])
        probe.check_action_frames(rows, actions, "web")
        with self.assertRaises(ValueError):
            probe.check_action_frames(rows, actions, "linux")
        actions[3]["frameId"] = "web-frame-1"
        with self.assertRaisesRegex(AssertionError, "input frame"):
            probe.check_action_frames(rows, actions, "web")

    def test_closed_image_with_matching_receipt_cannot_replace_the_live_proxy(self):
        replacement = (CURRENT / "linux/screens/cycle-1-closed.png").read_bytes()
        digest = hashlib.sha256(replacement).hexdigest()

        def replace(path, data):
            if path == "screens/cycle-1-hero.png":
                return replacement
            if path == "screens/cycle-1-hero.json":
                receipt = json.loads(data)
                receipt["data"]["artifact"].update(sha256=digest, byte_size=len(replacement))
                return json.dumps(receipt)
            if path in ("report.json", "screens/cycles.json"):
                record = json.loads(data)
                cycles = record["cycles"] if path == "report.json" else record
                cycles[0]["captures"]["hero"]["sha256"] = digest
                return json.dumps(record)
            return data

        with self.assertRaisesRegex(AssertionError, "proxy pixels"):
            self.check_archive("linux", corrupt=replace)

    def test_wrong_capture_source_or_reused_operation_is_rejected(self):
        def corrupt(path, data):
            if path != "screens/cycle-1-hero.json":
                return data
            item = json.loads(data)
            item["data"]["captureSource"] = "canvas_readback"
            return json.dumps(item)
        with self.assertRaisesRegex(ValueError, "capture receipt"):
            self.check_archive("linux", corrupt=corrupt)

        first = json.loads((CURRENT / "web/screens/cycle-1-hero.json").read_text())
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
