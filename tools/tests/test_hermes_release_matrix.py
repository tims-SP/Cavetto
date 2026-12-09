import json
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent


class TestHermesReleaseMatrix(unittest.TestCase):
    def test_matrix_spec_and_release_workflow_align(self):
        spec = json.loads((ROOT / "tools" / "matrix_spec.json").read_text(encoding="utf-8"))
        engine = spec["hermes_engine"]
        self.assertEqual(engine["vm_mode"], "full")
        self.assertEqual(engine["bytecode_version"], 99)
        self.assertEqual(engine["emscripten_sdk_version"], "3.1.74")

        prebuilt = engine["prebuilt_release"]
        self.assertTrue(prebuilt["cavetto_release_base_url"].endswith(prebuilt["release_tag"]) is False)
        self.assertIn("tims-SP/Cavetto/releases/download", prebuilt["cavetto_release_base_url"])

        # Every supported native rust_target in matrix_spec.targets must resolve in prebuilt_release.targets
        for entry in spec["targets"]:
            rust_target = entry["rust_target"]
            if rust_target == "wasm32-unknown-unknown" or entry.get("support_status") == "unsupported":
                continue
            self.assertIn(rust_target, prebuilt["targets"], f"Missing prebuilt entry for {rust_target}")
            t_spec = prebuilt["targets"][rust_target]
            self.assertEqual(len(t_spec["sha256"]), 64)
            self.assertTrue(t_spec["vm_archive"].endswith(("libhermesvm_a.a", "hermesvm_a.lib")))

        wf = (ROOT / ".github" / "workflows" / "hermes-build-release.yml").read_text(encoding="utf-8")
        self.assertIn("publish-cavetto-hermes-release", wf)
        self.assertIn(engine["emscripten_sdk_version"], wf)
        self.assertIn("conformance", wf)


if __name__ == "__main__":
    unittest.main()
