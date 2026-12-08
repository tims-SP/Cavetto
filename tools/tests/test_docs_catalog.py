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

    def test_rejects_broken_markdown_link(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            bad_md = tmp_root / "README.md"
            bad_md.write_text("See [broken](docs/missing-file.md).\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "broken link target"):
                docs_catalog.check_markdown_links(tmp_root, [bad_md])


if __name__ == "__main__":
    unittest.main()
