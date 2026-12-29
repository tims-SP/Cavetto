import io
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

from PIL import Image

from tools.e2e.foundation_motion import check_reader_progress
from tools.verify_core_evidence import verify_backend, verify_canvas_boot, verify_live_draw, verify_menu_actions
from tools.verify_core_targets import check_development, check_inputs, check_web_boots, digest, screenshot, verify


class CoreTargetChecks(unittest.TestCase):
    def test_motion_layout_requires_real_bounds_and_keeps_zero(self):
        from tools.e2e.foundation_motion import observed_width
        self.assertIsNone(observed_width(None))
        self.assertIsNone(observed_width({"id": "indicator-board"}))
        self.assertIsNone(observed_width({"bounds": None}))
        self.assertEqual(observed_width({"bounds": {"width": 0}}), 0)
        self.assertEqual(observed_width({"bounds": {"width": 32.5}}), 32.5)

    def test_backend_requires_the_live_window_or_worker(self):
        for target, execution in (("linux", "native-window"), ("web", "web-wasi-worker")):
            verify_backend({"backend": "rune", "executionMode": execution}, target)
            for invalid in ({"executionMode": execution}, {"backend": "null", "executionMode": execution},
                            {"backend": "rune", "executionMode": "native-headless"}):
                with self.subTest(target=target, invalid=invalid), self.assertRaises(ValueError):
                    verify_backend(invalid, target)

    def test_live_proxy_must_be_drawn_after_the_request_and_before_reload(self):
        before = dict(backend="rune", drawn_frames=50, generation=1, revision=104,
                      render_path={"renderer": "cpu", "drawn_live_proxies": 0})
        during = dict(before, drawn_frames=51, render_path={"renderer": "cpu", "drawn_live_proxies": 1})
        summary = dict(backend="rune", drawn_frames=51, generation=1, revision=104,
                       renderer="cpu", drawn_live_proxies=1)
        motion = {"shared_draw": summary}
        verify_live_draw(motion, dict(before=before, during=during))
        for invalid in ({"backend": "simulated"}, {"drawn_frames": 50}, {"revision": 103},
                        {"generation": 2}, {"render_path": {}}, {"render_path": before["render_path"]},
                        {"render_path": dict(during["render_path"], drawn_live_proxies=True)}):
            with self.subTest(target=invalid), self.assertRaises(ValueError):
                verify_live_draw(motion, dict(before=before, during={**during, **invalid}))
        with self.assertRaisesRegex(ValueError, "summary"):
            verify_live_draw({"shared_draw": dict(summary, renderer="gpu")}, dict(before=before, during=during))

    def test_web_boot_must_wait_for_application_content(self):
        boot = dict(backend="rune", renderer="cpu", frame_seq=15, node_count=27, revision=5,
                    content_revision=3, elapsed_ms=450, worker_booted=True)
        proof = dict(instances=1, engine="JavaScript-C153", nodes=27)
        verify_canvas_boot(boot, proof)
        for invalid in ({"frame_seq": 0}, {"revision": 2}, {"content_revision": 0},
                        {"worker_booted": False}, {"renderer": "unknown"}):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                verify_canvas_boot({**boot, **invalid}, proof)
        for invalid in (None, dict(proof, instances=True), dict(proof, engine="V8")):
            with self.subTest(proof=invalid), self.assertRaises(ValueError):
                verify_canvas_boot(boot, invalid)

    def test_ui_kit_requires_menu_selection_and_observed_state(self):
        actions = [{"routedPublicId": "showcase-" + name} for name in
                   ("open-dropdown-btn", "dropdown-measure", "open-contextmenu-btn", "context-expand")]
        status = {"showcase-dropdown": "Measure selected", "showcase-contextmenu": "Preview expanded"}
        verify_menu_actions(actions, status)
        for invalid in (actions[:3], [actions[0], actions[0], *actions[2:]], actions[::-1]):
            with self.assertRaisesRegex(ValueError, "menu"):
                verify_menu_actions(invalid, status)
        with self.assertRaisesRegex(ValueError, "menu"):
            verify_menu_actions(actions, {})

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

    def test_duplicate_or_mismatched_capture_receipts_are_rejected(self):
        from tools.verify_core_targets import capture_operation
        artifact = {"generation_id": "gen-1", "session_id": "sess-test", "operation_id": "op-1"}
        proof = {"ok": True, "status": "completed", "sessionId": "sess-test", "operationId": "op-1",
                 "data": {"artifact": artifact}}
        seen = set()
        capture_operation(proof, "gen-1", seen, "home")
        with self.assertRaisesRegex(ValueError, "saved"):
            capture_operation(proof, "gen-1", seen, "saved")
        for change in ({"operationId": "op-2"}, {"sessionId": "other"}, {"ok": False}):
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, "home"):
                capture_operation(dict(proof, **change), "gen-1", set(), "home")
        with self.assertRaisesRegex(ValueError, "home"):
            capture_operation(proof, "gen-2", set(), "home")

    def test_every_boot_must_match_the_explicit_application_set(self):
        for name, count in (("development-chromium", 2), ("references-chromium", 3), ("signed-chromium", 5)):
            boot = {"instances": 8, "engine": "JavaScript-C153", "nodes": 79, "toHostFrameMs": 300}
            flow = {"browser": "chromium", "boots": [boot.copy() for _ in range(count)]}
            check_web_boots(flow, name)
            with self.assertRaisesRegex(ValueError, "instances"):
                check_web_boots(dict(flow, boots=flow["boots"][:-1]), name)
            flow["boots"][-1]["instances"] = 4
            with self.assertRaisesRegex(ValueError, "instances"):
                check_web_boots(flow, name)
            for item in flow["boots"]:
                item["instances"] = 4
            with self.assertRaisesRegex(ValueError, "8 live"):
                check_web_boots(flow, name)

    def test_development_requires_debug_host_and_ordered_edits_in_one_session(self):
        saved = {"sessionId": "one", "data": {"artifact": {"generation_id": "gen-1"}}}
        changed = {"sessionId": "one", "data": {"artifact": {"generation_id": "gen-2"}}}
        for target, prefix in (("linux", ""), ("web", "web-wasi-")):
            flow = {"profile": "debug", "active_target": {"buildProfile": prefix + "debug"}}
            check_development(flow, target, saved, changed)
            for invalid in (dict(flow, profile="release"), dict(flow, lifecycle=[]),
                            dict(flow, active_target={"buildProfile": prefix + "release"})):
                with self.subTest(target=target, invalid=invalid), self.assertRaisesRegex(ValueError, "debug"):
                    check_development(invalid, target, saved, changed)
            for first, second in ((changed, saved), (saved, saved), (saved, dict(changed, sessionId="other"))):
                with self.subTest(target=target, second=second), self.assertRaisesRegex(ValueError, "edit"):
                    check_development(flow, target, first, second)

    def test_web_development_requires_navigation_and_changed_receipt_after_edit(self):
        actions = ("nav-apps nav-activity nav-control nav-settings theme-light theme-dark nav-home nav-reader "
                   "nav-board nav-reader article-next article-prev article-next article-prev collect "
                   "skin-switch nav-reader nav-board save-as save-cancel nav-activity nav-home nav-reader "
                   "nav-board save-as save-documents skin-switch "
                   "nav-reader nav-board save-as skin-switch save-stop nav-board save-as save-documents "
                   "nav-files nav-board save-as save-documents nav-board nav-board save-as save-archive "
                   "nav-board board-remove").split()
        captures = ("00-home 00-apps 00-activity 00-control 00-settings-light "
                    "motion-turn motion-reverse 01-reader 02-board 03-sidebar 04-picker "
                    "task-waiting task-cancelled 05-saved 05-changed").split()
        flow = {"actions": [[key, i] for i, key in enumerate(actions, 1)], "captures": dict.fromkeys(captures)}
        check_inputs(flow, "web", "development-chromium")
        with self.assertRaisesRegex(ValueError, "sequence"):
            check_inputs(dict(flow, actions=[a for a in flow["actions"] if a[0] != "nav-files"]),
                         "web", "development-chromium")
        del flow["captures"]["05-changed"]
        with self.assertRaisesRegex(ValueError, "screenshots"):
            check_inputs(flow, "web", "development-chromium")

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
        flow = {"actions": [[key, i] for i, key in enumerate(actions, 1)], "captures": dict.fromkeys(captures)}
        with self.assertRaisesRegex(ValueError, "cache cleanup"):
            check_inputs(flow, "linux", "compact")
        flow["cache_cleanup"] = "ui"
        check_inputs(flow, "linux", "compact")
        for revision in (0, -1, True, "1"):
            invalid = [[key, revision] for key in actions]
            with self.subTest(revision=revision), self.assertRaisesRegex(ValueError, "revision"):
                check_inputs(dict(flow, actions=invalid), "linux", "compact")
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

    def test_signed_desktop_requires_explicit_local_consent_after_reinstall(self):
        start = ("nav-apps nav-activity nav-control nav-settings theme-light theme-dark nav-home nav-reader "
                 "nav-board nav-reader article-next article-prev article-next article-prev collect "
                 "skin-deck nav-reader article-next article-prev skin-deck nav-board "
                 "skin-switch nav-reader nav-board save-as save-cancel save-as save-documents skin-switch "
                 "nav-reader nav-board save-as skin-switch save-stop nav-board save-as save-documents "
                 "nav-board save-as save-documents nav-activity activity-follow-2a1bc309 activity-open-files "
                 "nav-files nav-activity activity-open-files nav-files nav-board save-as save-documents "
                 "nav-board nav-files").split()
        frames = ("00-home 00-apps 00-activity 00-control 00-settings-light motion-turn motion-reverse "
                  "01-reader 02-board 02-deck 03-sidebar 04-picker task-waiting task-cancelled 05-saved "
                  "06-updated 07-rolled-back 08-recovered 09-access-denied").split()
        denied = ["Not allowed", "Not allowed"]
        access = dict(updated=denied, rolled_back=denied, reinstalled=denied,
                      rpc_denied="HOST_ACTION_FAILED", native_presses=[], restored=None)
        recovery = dict(task="2a1bc309", outcome="unknown", publication_unchanged=True)
        flow = {"captures": dict.fromkeys(frames), "cache_cleanup": "cli", "provider_access": access,
                "native_recovery": recovery}
        first = {"id": "f1234567-0000-4000-8000-000000000001"}
        retry = {"id": "11112222-0000-4000-8000-000000000002"}
        flow["task_watch"] = dict(waiting=first, reattached=first, cancelled=first, retry=retry, finished=retry)
        for platform, sequence in (("windows", "nav-board save-as save-archive nav-board nav-apps "
                                               "nav-apps nav-apps nav-board nav-files"),
                                   ("macos", "nav-board save-as save-archive nav-board nav-apps "
                                             "nav-apps nav-apps nav-board nav-files"),
                                   ("linux", "nav-board nav-apps nav-apps nav-apps nav-board save-as save-archive")):
            name = "signed-" + platform
            steps = start + sequence.split() + ["nav-board", "board-remove"]
            flow["actions"] = [[key, i] for i, key in enumerate(steps, 1)]
            if platform != "linux":
                check_inputs(flow, platform, name)
                with self.assertRaisesRegex(ValueError, "grant claim"):
                    check_inputs(dict(flow, provider_access=dict(access, restored=denied)), platform, name)
                continue
            with self.assertRaisesRegex(ValueError, "missing native"):
                check_inputs(flow, platform, name)
            presses = [
                dict(id=f"provider-{link}-{action}", point=[154, 250], before=i + 1, committed=i + 2,
                     observed=f"provider-{link}-{result}")
                for i, (link, action, result) in enumerate([
                    ("collect", "allow", "confirm"), ("collect", "confirm", "revoke"),
                    ("save", "allow", "confirm"), ("save", "confirm", "revoke"),
                ])]
            access.update(native_presses=presses, restored=["Allowed", "Allowed"])
            with self.assertRaisesRegex(ValueError, "screenshots"):
                check_inputs(flow, platform, name)
            flow["captures"]["10-access-restored"] = None
            check_inputs(flow, platform, name)
            for invalid in (None, {}, dict(recovery, task="abcd1234"), dict(recovery, outcome="saved"),
                            dict(recovery, publication_unchanged=False), dict(recovery, publication_unchanged=1)):
                with self.assertRaisesRegex(ValueError, "native recovery|input sequence"):
                    check_inputs(dict(flow, native_recovery=invalid), platform, name)
            for previous in (first, retry):
                label = previous["id"][:8]
                replay = [[a.replace(recovery["task"], label), rev] for a, rev in flow["actions"]]
                with self.assertRaisesRegex(ValueError, "ambiguous save task"):
                    check_inputs(dict(flow, actions=replay, native_recovery=dict(recovery, task=label)),
                                 platform, name)
            with self.assertRaisesRegex(ValueError, "missing save task history"):
                check_inputs(dict(flow, task_watch=None), platform, name)
            for missing in ("activity-follow-2a1bc309", "activity-open-files"):
                with self.assertRaisesRegex(ValueError, "input sequence"):
                    check_inputs(dict(flow, actions=[a for a in flow["actions"] if a[0] != missing]),
                                 platform, name)
            with self.assertRaisesRegex(ValueError, "native recovery"):
                malformed = [[a.replace("2a1bc309", "zzzzzzzz"), rev] for a, rev in flow["actions"]]
                check_inputs(dict(flow, actions=malformed, native_recovery=dict(recovery, task="zzzzzzzz")),
                             platform, name)
            for change in (dict(updated=access["restored"]), dict(rolled_back=None),
                           dict(reinstalled=[]), dict(rpc_denied="OK"), dict(restored=denied),
                           dict(native_presses=presses[::-1]),
                           *(dict(native_presses=[dict(presses[0], **bad), *presses[1:]])
                             for bad in (dict(point=[-1, 2]), dict(before=2), dict(committed=4),
                                         dict(observed="provider-collect-revoke")))):
                with self.subTest(change=change), self.assertRaises(ValueError):
                    check_inputs(dict(flow, provider_access=dict(access, **change)), platform, name)

    def test_reader_progress_requires_measured_reversal(self):
        samples = [{"delta_ms": ms, "resolved": value, "bounds": round(value)}
                   for ms, value in ((90, 26.95), (45, 22.81), (135, 16))]
        check_reader_progress(samples, 2)
        for key, value in (("bounds", 18), ("resolved", 19), ("delta_ms", 90)):
            with self.subTest(key=key), self.assertRaises(ValueError):
                check_reader_progress([*samples[:2], dict(samples[-1], **{key: value})], 2)


class PairedDeliveryChecks(unittest.TestCase):
    def setUp(self):
        self.reports = {
            target: {"revision": "a" * 40,
                     "uikit": {"bundle_sha256": "b" * 64},
                     "flows": {"signed-" + host: {"engine_version": "JavaScript-C153.9.0",
                                                   "pack_inputs": ["1" * 64, "2" * 64, "3" * 64]}},
                     "remount": {"cycles": 3, "bundle_sha256": "b" * 64}}
            for target, host in (("linux", "native"), ("web", "chromium"))
        }

    def test_both_targets_required(self):
        from tools.verify_core_targets import verify_pair
        verify_pair(self.reports)
        for target in self.reports:
            with self.subTest(target=target), self.assertRaisesRegex(ValueError, "missing"):
                verify_pair({target: self.reports[target]})

    def test_mixed_revisions_bundles_and_engines_rejected(self):
        from tools.verify_core_targets import verify_pair
        import copy
        for key in ("revision", "bundle", "engine"):
            reports = copy.deepcopy(self.reports)
            web = reports["web"]
            if key == "revision":
                web["revision"] = "c" * 40
            elif key == "bundle":
                web["remount"]["bundle_sha256"] = "d" * 64
            else:
                web["flows"]["references-webkit"] = {"engine_version": "JavaScript-C153.8.0"}
            with self.subTest(key=key), self.assertRaises(ValueError):
                verify_pair(reports)

    def test_full_suite_must_use_the_remounted_bundle(self):
        from tools.verify_core_targets import verify_pair
        import copy
        for targets in (("linux",), ("web",), ("linux", "web")):
            for replacement in ({}, {"bundle_sha256": "c" * 64}):
                reports = copy.deepcopy(self.reports)
                for target in targets:
                    reports[target]["uikit"] = replacement
                with self.subTest(targets=targets, replacement=replacement), self.assertRaisesRegex(
                        ValueError, "UI Kit bundle"):
                    verify_pair(reports)

    def test_missing_reordered_or_different_signed_inputs_fail(self):
        from tools.verify_core_targets import verify_pair
        import copy
        for inputs in ([], ["1" * 64] * 3, ["1" * 64, "3" * 64, "2" * 64], ["1" * 64, "2" * 64, "d" * 64]):
            reports = copy.deepcopy(self.reports)
            reports["web"]["flows"]["signed-webkit"] = {
                "engine_version": "JavaScript-C153.9.0", "pack_inputs": inputs,
            }
            with self.subTest(inputs=inputs), self.assertRaisesRegex(ValueError, "pack inputs"):
                verify_pair(reports)
