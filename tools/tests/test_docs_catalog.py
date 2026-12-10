import copy
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location(
    "docs_catalog", REPO_ROOT / "tools" / "docs_catalog.py"
)
docs_catalog = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(docs_catalog)


class TestDocsCatalog(unittest.TestCase):
    def _load_repo_catalog(self) -> dict:
        return json.loads((REPO_ROOT / "docs" / "product" / "catalog.json").read_text(encoding="utf-8"))

    def test_repo_catalog_and_markdown_links_are_valid_and_fresh(self):
        exit_code = docs_catalog.main(["--repo-root", str(REPO_ROOT), "--check"])
        self.assertEqual(exit_code, 0)

    def test_rejects_duplicate_feature_id(self):
        cat = self._load_repo_catalog()
        dup = copy.deepcopy(cat["features"][0])
        cat["features"].append(dup)
        with self.assertRaisesRegex(ValueError, "duplicate feature id"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_asymmetric_depends_on_and_enables(self):
        cat = self._load_repo_catalog()
        by_id = {f["id"]: f for f in cat["features"]}
        by_id["FTR-FRM-001"]["relations"]["depends_on"].append("FTR-FRM-002")
        with self.assertRaisesRegex(ValueError, "relations.enables is missing"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_dependency_cycle(self):
        cat = self._load_repo_catalog()
        by_id = {f["id"]: f for f in cat["features"]}
        by_id["FTR-FRM-001"]["relations"]["depends_on"].append("FTR-FRM-002")
        by_id["FTR-FRM-002"]["relations"]["enables"].append("FTR-FRM-001")
        by_id["FTR-FRM-002"]["relations"]["depends_on"].append("FTR-FRM-001")
        by_id["FTR-FRM-001"]["relations"]["enables"].append("FTR-FRM-002")
        with self.assertRaisesRegex(ValueError, "dependency cycle"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_missing_verified_by_path(self):
        cat = self._load_repo_catalog()
        cat["features"][0]["verified_by"].append("tools/does_not_exist.py")
        with self.assertRaisesRegex(ValueError, "missing verified_by target"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_implemented_with_only_planned_component(self):
        cat = self._load_repo_catalog()
        for cmp_obj in cat["components"]:
            if cmp_obj["id"] == "CMP-HOST-RENDERER":
                cmp_obj["status"] = "planned"
                cmp_obj["kind"] = "planned"
                cmp_obj["source_paths"] = []
        by_id = {f["id"]: f for f in cat["features"]}
        by_id["FTR-SCN-002"]["implemented_by"] = ["CMP-HOST-RENDERER"]
        by_id["FTR-SCN-002"]["status"]["development"] = "implemented"
        with self.assertRaisesRegex(ValueError, "existing component"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_verified_without_evidence(self):
        cat = self._load_repo_catalog()
        verified_ftr = next(f for f in cat["features"] if f["status"]["verification"] == "verified")
        verified_ftr["evidence"] = []
        with self.assertRaisesRegex(ValueError, "non-empty verified_by and evidence"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_stale_generated_markdown(self):
        with tempfile.TemporaryDirectory() as tmp:
            stale = Path(tmp) / "feature-catalog.md"
            stale.write_text("# stale\n", encoding="utf-8")
            with self.assertRaises(SystemExit):
                docs_catalog.main(
                    [
                        "--repo-root",
                        str(REPO_ROOT),
                        "--output",
                        str(stale),
                        "--check",
                    ]
                )

    def test_rejects_unknown_contract_owner(self):
        cat = self._load_repo_catalog()
        cat["contracts"][0]["owner_domain"] = "DOM-ZZZ"
        with self.assertRaisesRegex(ValueError, "unknown owner_domain"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_missing_or_self_contract_dependency(self):
        for invalid in ("CTR-NONEXISTENT", self._load_repo_catalog()["contracts"][0]["id"]):
            with self.subTest(invalid=invalid):
                cat = self._load_repo_catalog()
                cat["contracts"][0]["depends_on"] = [invalid]
                with self.assertRaisesRegex(ValueError, "invalid contract dependency"):
                    docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_duplicate_contract_dependencies(self):
        cat = self._load_repo_catalog()
        cat["contracts"][0]["depends_on"] = [cat["contracts"][1]["id"]] * 2
        with self.assertRaisesRegex(ValueError, "duplicate contract dependencies"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_active_dependency_on_draft(self):
        cat = self._load_repo_catalog()
        draft = next(c for c in cat["contracts"] if c["status"] == "draft")
        cat["contracts"][0]["depends_on"] = [draft["id"]]
        with self.assertRaisesRegex(ValueError, "active contract depends on draft"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_context_resolves_ssh_workflow(self):
        cat = self._load_repo_catalog()
        ctx = docs_catalog.query_context(cat, "FTR-IFC-005")
        self.assertEqual(ctx["owner"]["id"], "DOM-IFC")
        self.assertIn(".github/workflows/ssh-debug.yml", ctx["tests"])
        self.assertNotIn("FTR-SCN-006", str(ctx))

    def test_impact_returns_direct_edges_not_transitive_closure(self):
        cat = self._load_repo_catalog()
        impact = docs_catalog.query_impact(cat, "CTR-RUNTIME-EVAL")
        ids = {c["id"] for c in impact["direct_contract_consumers"]}
        self.assertIn("CTR-LIVE-DEV-0.1", ids)
        self.assertNotIn("CTR-APP-UPDATE-0.1", ids)
        self.assertNotIn("CTR-UIK-ARCH-0.1", ids)
        self.assertEqual({f["id"] for f in impact["direct_feature_consumers"]}, {
            f["id"] for f in cat["features"] if "CTR-RUNTIME-EVAL" in f["contracts"]
        })

    def test_unknown_context_id_fails(self):
        with self.assertRaisesRegex(ValueError, "unknown catalog entity"):
            docs_catalog.query_context(self._load_repo_catalog(), "CTR-UNKNOWN")

    def test_domain_and_component_context(self):
        cat = self._load_repo_catalog()
        ctx = docs_catalog.query_context(cat, "DOM-SCN")
        self.assertTrue(ctx["owned_contracts"])
        self.assertTrue(all(c["owner_domain"] == "DOM-SCN" for c in ctx["owned_contracts"]))
        comp = docs_catalog.query_context(cat, "CMP-CI-TOOLS")
        self.assertTrue(any(f["id"] == "FTR-IFC-005" for f in comp["features"]))

    def test_rejects_broken_markdown_link(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            bad_md = tmp_root / "README.md"
            bad_md.write_text("See [broken](docs/missing-file.md).\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "broken link target"):
                docs_catalog.check_markdown_links(tmp_root, [bad_md])


if __name__ == "__main__":
    unittest.main()
