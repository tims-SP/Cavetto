"""Live transition scroll evidence. Synthetic receipts only, no browser or desktop."""

from copy import deepcopy
from importlib import import_module
from io import StringIO
from pathlib import Path
import sys
from unittest import TestCase
from unittest.mock import patch

from PIL import Image

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    suite = import_module("run-uikit-cli-suite")
    scroll = import_module("uikit_remount_scroll")


class ScrollDuringTransition(TestCase):
    def test_scroll_requires_the_compact_source_checked_remount(self):
        flags = ["suite", "--remount-cycles", "2", "--remount-sources", "--scroll-during-transition"]
        with patch.object(suite, "run_suite") as run, patch("sys.stderr"), patch("sys.platform", "linux"):
            with patch("sys.argv", flags), self.assertRaises(SystemExit):
                suite.main()
            run.assert_not_called()
            if not __debug__:
                with patch("sys.argv", [*flags, "--remount-offset"]), patch("sys.stderr", new_callable=StringIO) as error:
                    with self.assertRaises(SystemExit) as stop:
                        suite.main()
                    self.assertEqual(stop.exception.code, 2)
                    self.assertIn("requires Python assertions", error.getvalue())
                    run.assert_not_called()
                    return
            run.side_effect = RuntimeError("stop before startup")
            with patch("sys.argv", [*flags, "--remount-offset"]), self.assertRaisesRegex(RuntimeError, "stop"):
                suite.main()
            self.assertTrue(run.call_args.args[0].scroll_during_transition)

    def test_optional_scroll_dependencies_resolve_before_the_first_request(self):
        from tools.e2e import uikit_remount as package

        def stop(*args):
            raise RuntimeError("first request")

        def start(driver, enabled):
            driver.run_remount(1, window=None, browser=None, rpc=stop, reject=None, switch=None, act=None,
                               live_draw=None, capture=None, directory=None, rss_kib=None,
                               sources=object(), offset_body=object(), scroll_during_transition=enabled)

        for driver, name in ((suite, "uikit_remount_scroll"), (package, "tools.e2e.uikit_remount_scroll")):
            with self.subTest(name=name), patch.dict(sys.modules, {name: None}):
                with self.assertRaisesRegex(RuntimeError, "first request"):
                    start(driver, False)
                with self.assertRaises(ModuleNotFoundError) as missing:
                    start(driver, True)
                self.assertEqual(missing.exception.name, name)

        # Script-mode imports at the top of this file must not mask missing package imports.
        scripts = ("uikit_remount", "uikit_remount_scroll", "compositor_scroll", "effect_pixels", "uikit_viewport")
        with patch.dict(sys.modules, dict.fromkeys(scripts)), self.assertRaisesRegex(RuntimeError, "first request"):
            start(package, True)

    def setUp(self):
        def box(y):
            return dict(x=8, y=y, width=120, height=28, scaleFactor=1, coordinateSpace="window-logical")

        self.members = {key: dict(node=i, bounds=box(32)) for i, key in
                        enumerate((scroll.GROUP, scroll.BOX, *scroll.ENDPOINTS), 2)}
        nodes = [dict(id=k, instanceId=f"scene:{m['node']}:rev:7", bounds=box(48), children=[])
                 for k, m in self.members.items()]
        nodes[0]["children"] = nodes[1:]
        root = dict(id=scroll.BODY, instanceId="scene:1:rev:7", bounds=dict(box(10), height=150), children=nodes[:1])
        meta = dict(code_revision="edition", generation_id="gen-1", frame_seq=14, frame_id="frame-14",
                    bounds_consistent=True, logical_scene_revision=7, rendered_scene_revision=7, truncated=False)
        self.view = dict(gcp=dict(root=root), observation=meta, sceneRevision=7, frameId="frame-14",
                         logicalSceneRevision=7, renderedSceneRevision=7, boundsConsistent=True)

    def read(self, data):
        return scroll.position(data, "frame-", 7, "edition", self.members, 16)

    def test_one_painted_subtree_must_keep_ids_parentage_and_the_actual_displacement(self):
        state = self.read(self.view)
        self.assertEqual((state["node"], state["frame"]), (1, 14))
        for case in ("revision", "frame", "generation", "code", "moved", "detached", "alias", "duplicate"):
            data = deepcopy(self.view)
            meta = data["observation"]
            root = data["gcp"]["root"]
            parent, = root["children"]
            target = parent["children"][-1]
            if case == "revision":
                meta["rendered_scene_revision"] -= 1
            elif case == "frame":
                meta["frame_seq"] -= 1
            elif case == "generation":
                meta["generation_id"] = "gen-2"
            elif case == "code":
                meta["code_revision"] = "old"
            elif case == "moved":
                target["bounds"]["y"] -= 16
            elif case == "detached":
                root["children"].append(parent["children"].pop())
            elif case == "alias":
                target["instanceId"] = "scene:92:rev:7"
            else:
                root["children"].append(target)
            with self.subTest(case=case), self.assertRaises(AssertionError):
                self.read(data)

    def test_resampling_requires_a_new_motion_frame_and_a_continuous_proxy(self):
        a = dict(frame=10, us=60000, proxy="live", bounds=dict(x=90, y=40, width=128, height=34))
        b = dict(frame=11, us=76000, proxy="live", bounds=dict(x=96, y=40.25, width=132, height=35))
        scroll.advanced(a, b, 56, 1)
        for change in (dict(frame=10), dict(us=60000), dict(proxy="other"),
                       dict(bounds=dict(b["bounds"], y=40)), dict(bounds=dict(b["bounds"], y=56)),
                       dict(bounds=dict(b["bounds"], x=85))):
            with self.subTest(change=change), self.assertRaises(AssertionError):
                scroll.advanced(a, dict(b, **change), 56, 1)

    def test_a_previous_paint_does_not_fill_the_newly_exposed_strip(self):
        rect = self.members[scroll.BOX]["bounds"]
        image = Image.new("RGB", (160, 100))
        image.paste((130, 157, 137), (8, 32, 128, 60))
        scroll.check_box(image, rect)
        with self.assertRaises(AssertionError):
            scroll.check_box(image, dict(rect, y=48))
