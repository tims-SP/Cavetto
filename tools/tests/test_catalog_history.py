"""Historical catalog links are navigable without changing the source or reviving old IDs."""
import copy
import json
import tempfile
import unittest
from pathlib import Path

from tools import docs_catalog

ROOT = Path(__file__).resolve().parents[2]


def ids(rows):
    return {row["id"] for row in rows}


class CatalogHistoryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.catalog = json.loads((ROOT / "docs/product/catalog.json").read_text(encoding="utf-8"))
        cls.source = copy.deepcopy(cls.catalog["history"])

    def tearDown(self):
        self.assertEqual(self.catalog["history"], self.source)

    def test_history_context_resolves_links_in_both_directions(self):
        old = "CTR-GPUI-UPSTREAM-PLAN"
        current = "CTR-RUNE-UPSTREAM-PLAN"
        commit = "COMMIT#3bde89f"
        forward = docs_catalog.query_context(self.catalog, commit)
        self.assertIn(old, forward["history_entry"]["contracts"])
        self.assertNotIn(old, ids(forward["contracts"]))
        self.assertIn(current, ids(forward["contracts"]))
        impact = docs_catalog.query_impact(self.catalog, commit)
        self.assertEqual(ids(forward["contracts"]), ids(impact["direct_contract_consumers"]))
        self.assertEqual(impact["recent_history"], [forward["history_entry"]])
        reverse = docs_catalog.query_context(self.catalog, current)
        self.assertIn(commit, ids(reverse["history"]))
        for current_id, old_id in (
            ("CTR-BROWSER-BENCH-V2", "CTR-BROWSER-BENCH-V1"),
            ("CTR-MATRIX-SPEC-V2", "CTR-MATRIX-SPEC-V1"),
            ("CTR-EVIDENCE-EVENT-0.2", "CTR-EVIDENCE-EVENT-0.1"),
        ):
            old_rows = {h["id"] for h in self.source if old_id in h["contracts"]}
            self.assertTrue(old_rows)
            self.assertLessEqual(old_rows, ids(docs_catalog.query_context(self.catalog, current_id)["history"]))

    def test_trace_matches_the_original_records_only_and_follows_current_targets(self):
        # Isolate the history lookup from dependency expansion by the architecture policy.
        with tempfile.TemporaryDirectory() as tmp:
            for field, old, current in (
                ("concepts", "CON-ANDROID-GPUI", "CON-ANDROID-RUNE"),
                ("contracts", "CTR-EVIDENCE-RECORD-0.1", "CTR-EVIDENCE-RECORD-0.2"),
            ):
                trace = docs_catalog.query_trace(self.catalog, Path(tmp), old)
                self.assertEqual(ids(trace["matched_entities"]), {h["id"] for h in self.source if old in h[field]})
                self.assertTrue(all(m["kind"] in {"commit", "pr"} for m in trace["matched_entities"]))
                self.assertIn(current, ids(trace[field]))
                self.assertNotIn(old, ids(trace[field]))
                reverse = docs_catalog.query_trace(self.catalog, Path(tmp), current)
                self.assertLessEqual(ids(trace["matched_entities"]), ids(reverse["history"]))

    def test_generated_links_keep_original_names_and_reach_current_anchors(self):
        md = docs_catalog.render_feature_catalog_markdown(self.catalog)
        self.assertIn("[`CON-ANDROID-GPUI`](#con-android-rune)", md)
        self.assertIn('<a id="con-android-rune"></a>', md)
        self.assertNotIn("](#con-android-gpui)", md)

    def test_only_explicit_history_edges_are_accepted(self):
        obsolete = "CTR-BROWSER-BENCH-V1"
        with self.assertRaisesRegex(ValueError, "unknown catalog entity"):
            docs_catalog.query_context(self.catalog, obsolete)
        with self.assertRaisesRegex(ValueError, "unknown catalog entity"):
            docs_catalog.query_impact(self.catalog, obsolete)
        verified = set()
        for group, key, bad, error in (
            ("features", "contracts", obsolete, "unknown contract"),
            ("history", "contracts", "CTR-BROWSER-BENCH-V0", "unknown contract"),
            ("history", "concepts", "CON-ANDROID-BAD", "unknown concept"),
        ):
            catalog = copy.deepcopy(self.catalog)
            catalog[group][0][key].append(bad)
            with self.assertRaisesRegex(ValueError, rf"{error} '{bad}'"):
                docs_catalog.validate_catalog(catalog, ROOT, verified=verified)
