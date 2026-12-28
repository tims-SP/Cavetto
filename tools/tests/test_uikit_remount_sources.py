"""Check both directions of live UI Kit source lookups across remounts."""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock

from tools.e2e.uikit_remount import BOX, DIALOG, SHOWCASE_SOURCE
from tools.e2e.uikit_remount_sources import SourceChecks


class RemountSourcesTest(unittest.TestCase):
    def setUp(self):
        work = TemporaryDirectory()
        self.addCleanup(work.cleanup)
        root = Path(work.name)
        app = root / SHOWCASE_SOURCE
        app.parent.mkdir(parents=True)
        app.write_text('<Dialog id="showcase-dialog"/>\n<Animated\n id="showcase-animated-box"/>')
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
