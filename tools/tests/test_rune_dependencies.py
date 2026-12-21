import unittest

from tools.architecture_check import rune_revision
from tools.verify_rune_dependencies import RUNE_UPSTREAM, verify_graph


class TestRuneGraph(unittest.TestCase):
    REV = '1' * 40

    def setUp(self):
        source = f"git+{RUNE_UPSTREAM}?rev={self.REV}#{self.REV}"
        self.metadata = {
            "packages": [
                dict(name="cavetto-rune-host-renderer", id="renderer", source=None, manifest_path="/src/renderer/Cargo.toml"),
                dict(name="rune", id="engine", source=source),
                dict(name="rune-core", id="core", source=source),
            ],
            "workspace_members": ["renderer"],
            "resolve": {"nodes": [dict(id="renderer", deps=[
                dict(pkg="engine", dep_kinds=[dict(kind=None, target=None)])
            ])]},
        }

    def test_official_workspace_and_renderer_edge(self):
        verify_graph(self.metadata, self.REV)

    def test_behavior_components_follow_the_same_pin(self):
        pin = dict(git=RUNE_UPSTREAM, rev=self.REV)
        deps = {"rune": pin, "rune-headless": pin.copy()}
        manifest = {"workspace": {"dependencies": deps}}
        self.assertEqual(rune_revision(manifest), self.REV)
        for invalid in ("1", {**pin, "branch": "main"}, {**pin, "path": "../controls"},
                        {**pin, "rev": "2" * 40}, {**pin, "package": "other"}):
            deps["rune-headless"] = invalid
            with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, "same upstream"):
                rune_revision(manifest)

    def test_transitive_engine_or_replaced_component(self):
        for name, source, reason in (
            ("gpui", "registry+example", "retired"),
            ("ui", "git+https://github.com/zed-industries/zed?branch=dev", "retired"),
            ("rune-host", None, "outside"),
            ("rune-gpu", f"git+{RUNE_UPSTREAM}?rev={self.REV}#old", "outside"),
        ):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, reason):
                package = dict(name=name, source=source, manifest_path="/src/ui/Cargo.toml")
                verify_graph({**self.metadata, "packages": [*self.metadata["packages"], package]}, self.REV)

    def test_engine_present_only_in_a_test_or_another_crate(self):
        for kind, target in [("dev", None), ("build", None), (None, "cfg(unix)")]:
            with self.subTest(kind=kind, target=target), self.assertRaisesRegex(ValueError, "normal, all-target"):
                self.metadata["resolve"]["nodes"][0]["deps"][0]["dep_kinds"] = [dict(kind=kind, target=target)]
                verify_graph(self.metadata, self.REV)
        self.metadata["resolve"]["nodes"].clear()
        with self.assertRaisesRegex(ValueError, "normal, all-target"):
            verify_graph(self.metadata, self.REV)
