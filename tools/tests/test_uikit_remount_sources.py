"""Check both directions of live UI Kit source lookups across remounts."""
import copy
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock

from tools.e2e.uikit_remount import BOX, DIALOG, ENDPOINTS, GROUP, SHOWCASE_SOURCE
from tools.e2e.uikit_remount_sources import SourceChecks, check_live_bounds


class RemountSourcesTest(unittest.TestCase):
    def setUp(self):
        work = TemporaryDirectory()
        self.addCleanup(work.cleanup)
        root = Path(work.name)
        app = root / SHOWCASE_SOURCE
        app.parent.mkdir(parents=True)
        app.write_text('<Dialog id="showcase-dialog"/>\n<Animated\n id="showcase-animated-box"/>'
                       '\n<MotionGroup id="showcase-motion-group"/>')
        bundle = root / "dist/uikit-showcase.debug.js"
        bundle.parent.mkdir()
        bundle.write_bytes(b"demo")
        mapping = bundle.with_name(bundle.name + ".map")
        mapping.write_bytes(b"map")
        digest = hashlib.sha256(bundle.read_bytes()).hexdigest()
        manifest = dict(artifact_id="uikit-showcase:debug", artifact_digest=digest,
                        code_revision="rev-" + digest[:12], build_profile="debug",
                        sourcemap_file=mapping.name, sourcemap_digest=hashlib.sha256(mapping.read_bytes()).hexdigest(),
                        modules=[dict(module_id=SHOWCASE_SOURCE, digest=hashlib.sha256(app.read_bytes()).hexdigest())])
        bundle.with_name(bundle.name + ".manifest.json").write_text(json.dumps(manifest))
        self.rpc = Mock(side_effect=[{"active_code_revision": "rev-gen-1"},
                                     dict(loaded=True, codeRevision="rev-gen-1", artifactDigest=None,
                                          sources=["../" + SHOWCASE_SOURCE])])
        self.checks = SourceChecks(self.rpc, bundle, digest)
        self.rpc.assert_called_with("source", "--load-map", str(mapping))
        self.assertEqual(self.checks.lines, {BOX: 2, DIALOG: 1})
        self.bundle, self.mapping, self.app, self.digest = bundle, mapping, app, digest

    def test_map_and_declaration_must_belong_to_the_launched_bundle(self):
        for path in (self.mapping, self.app, self.bundle):
            original = path.read_bytes()
            path.write_bytes(original + b" ")
            with self.subTest(path=path.name), self.assertRaises((ValueError, AssertionError)):
                SourceChecks(self.rpc, self.bundle, self.digest)
            path.write_bytes(original)
        self.assertEqual(self.rpc.call_count, 2)

    def test_scene_and_both_lookup_directions_must_agree(self):
        site = dict(source_file="../" + SHOWCASE_SOURCE, source_line=1, instance_id="dialog", node_ids=[7])
        child = dict(source_file="../lib/controls.tsx", source_line=1, parent_instance_id="dialog", node_ids=[8])
        node = dict(nodeId=8, publicId=DIALOG)
        hit = dict(node, components=[child, site])
        direct = dict(status="resolved", stale=False, activeCodeRevision="rev-gen-1", sourcemapRevision="rev-gen-1",
                      sceneRevision=9, matches=[hit])
        reverse = dict(status="resolved", stale=False, activeCodeRevision="rev-gen-1",
                       sourceQuery=SHOWCASE_SOURCE, line=1,
                       instances=[site], sceneNodes=[node, dict(nodeId=7, publicId=DIALOG + "-root")])

        def check(result=direct, back=reverse, numeric=None):
            self.rpc.side_effect = [back, numeric if numeric is not None else result]
            return self.checks.check(DIALOG, result, 8, 9, {"instanceId": "scene:8:rev:9"})

        self.assertEqual(check()["reverse_ids"], [8])
        for other in (dict(direct, sceneRevision=8), dict(direct, sourcemapRevision="old"),
                      dict(direct, matches=[dict(hit, components=[])]),
                      dict(direct, matches=[dict(hit, components=[dict(child, parent_instance_id="old"), site])])):
            with self.subTest(result=other), self.assertRaises(AssertionError):
                check(other)
        for other in (dict(reverse, line=2), dict(reverse, stale=True), dict(reverse, instances=[]),
                      dict(reverse, sceneNodes=[node, node]), dict(reverse, instances=[dict(site, instance_id="old")])):
            with self.subTest(back=other), self.assertRaises(AssertionError):
                check(back=other)
        with self.assertRaises(AssertionError):
            check(numeric=dict(direct, matches=[]))

        missing = dict(status="unavailable", reason="NODE_NOT_FOUND", matches=[])
        absent = dict(boundsConsistent=True, sceneRevision=10, renderedSceneRevision=10, totalMatches=0, matches=[])
        for nodes, last in ((reverse["sceneNodes"], absent), ([dict(nodeId=8, publicId="other")], absent),
                            ([], dict(absent, sceneRevision=11))):
            self.rpc.side_effect = [dict(reverse, sceneNodes=nodes), missing, last]
            with self.assertRaises(AssertionError):
                self.checks.check(DIALOG, missing, 8, 10, None)
        self.rpc.side_effect = [dict(reverse, sceneNodes=reverse["sceneNodes"][1:]), missing, absent]
        self.assertEqual(self.checks.check(DIALOG, missing, 8, 10, None)["reverse_ids"], [])

    def test_active_proxy_requires_the_same_box_and_both_current_group_endpoints(self):
        def member(name, node, x, width, height):
            bounds = dict(x=x, y=190, width=width, height=height, coordinateSpace="window-logical", scaleFactor=1)
            return dict(publicId=name, nodeId=node, bounds=bounds)

        box = member(BOX, 11, 26, 240, 28)
        panel = member(GROUP, 10, 26, 700, 48)
        thumb = member(ENDPOINTS[0], 12, 382, 110, 32)
        detail = member(ENDPOINTS[1], 13, 502, 220, 48)
        group = dict(source_file="../" + SHOWCASE_SOURCE, source_line=4, instance_id="group", node_ids=[10])
        child = dict(source_file="../" + SHOWCASE_SOURCE, source_line=2, instance_id="box",
                     parent_instance_id="group", node_ids=[11])
        hit = dict(box, components=[child, group])
        direct = dict(status="resolved", stale=False, activeCodeRevision="rev-gen-1", sourcemapRevision="rev-gen-1",
                      sceneRevision=9, matches=[hit])
        reverse = dict(status="resolved", stale=False, activeCodeRevision="rev-gen-1",
                       sourceQuery=SHOWCASE_SOURCE, line=2, instances=[child], sceneNodes=[box])
        parent = dict(reverse, line=4, instances=[group], sceneNodes=[panel, box, thumb, detail])
        item = dict(id=BOX, instanceId="scene:11:rev:9", bounds=box["bounds"])
        prior = dict(id=BOX, node=11, scene=8, line=2, revision="rev-gen-1", reverse_ids=[11], instances=1, nodes=1)
        active = dict(source_element_id=ENDPOINTS[0], target_element_id=ENDPOINTS[1], progress=.25,
                      proxy_bounds=dict(x=412, y=190, width=137.5, height=36))

        def live(group_result=parent, session=active, scene=9):
            answers = {("source", "--id", BOX): direct, ("source", "--node", "11"): direct,
                       ("source", "--file", SHOWCASE_SOURCE, "--line", "2"): reverse,
                       ("source", "--file", SHOWCASE_SOURCE, "--line", "4"): group_result}
            self.rpc.side_effect = lambda *args: answers[args]
            return self.checks.live(prior, item, scene, session)

        for bad in (dict(parent, stale=True), dict(parent, line=2),
                    dict(parent, instances=[dict(group, instance_id="previous")]),
                    dict(parent, sceneNodes=[panel, box, thumb]),
                    dict(parent, sceneNodes=parent["sceneNodes"] + [detail]),
                    dict(parent, sceneNodes=[panel, box, thumb, dict(detail, nodeId=12)])):
            with self.assertRaises(AssertionError):
                live(bad)
        shifted = copy.deepcopy(parent)
        for endpoint in shifted["sceneNodes"][-2:]:
            endpoint["bounds"]["y"] += 40
        with self.assertRaises(AssertionError):
            live(shifted)
        with self.assertRaises(AssertionError):
            live(scene=10)
        with self.assertRaises(AssertionError):
            live(session=dict(active, source_element_id=ENDPOINTS[1], target_element_id=ENDPOINTS[0]))
        proof = live()
        self.assertEqual(proof["box"], dict(prior, scene=9))
        self.assertEqual(proof["group_line"], 4)
        reverse_flight = dict(active, source_element_id=ENDPOINTS[1], target_element_id=ENDPOINTS[0],
                              proxy_bounds=dict(x=472, y=190, width=192.5, height=44))
        check_live_bounds(proof["members"], reverse_flight)
        with self.assertRaises(AssertionError):
            check_live_bounds(proof["members"], dict(reverse_flight, progress=True))
        with self.assertRaises(AssertionError):
            live()  # An owner from the preceding live cycle cannot be reused.

    def test_group_must_retire_even_if_the_box_alone_is_gone(self):
        missing = dict(status="unavailable", reason="NODE_NOT_FOUND", matches=[])
        absent = dict(boundsConsistent=True, sceneRevision=10, renderedSceneRevision=10, totalMatches=0, matches=[])
        reverse = dict(status="unavailable", stale=False, activeCodeRevision="rev-gen-1",
                       sourceQuery=SHOWCASE_SOURCE, line=2, instances=[], sceneNodes=[])
        parent = dict(reverse, line=4)
        answers = {("source", "--file", SHOWCASE_SOURCE, "--line", "2"): reverse,
                   ("source", "--node", "11"): missing, ("query", "--id", BOX): absent}
        lookup = ("source", "--file", SHOWCASE_SOURCE, "--line", "4")
        self.rpc.side_effect = lambda *args: answers[args]
        for bad in (dict(parent, instances=[{}], status="resolved"), dict(parent, sceneNodes=[dict(nodeId=12)])):
            with self.subTest(bad=bad), self.assertRaises(AssertionError):
                answers[lookup] = bad
                self.checks.check(BOX, missing, 11, 10, None)
        answers[lookup] = parent
        self.assertEqual(self.checks.check(BOX, missing, 11, 10, None)["reverse_ids"], [])
