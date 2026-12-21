#!/usr/bin/env python3
"""Static consistency tests for the generated Node API inventory and ledger."""
from __future__ import annotations

import json
from pathlib import Path
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
REFERENCE = REPO_ROOT / "docs" / "evidence" / "node-api-reference-v24.24.0.json"
LEDGER = REPO_ROOT / "docs" / "evidence" / "node-api-ledger.json"
MARKDOWN = REPO_ROOT / "docs" / "specs" / "node-api-ledger.md"
POLICY = REPO_ROOT / "tools" / "node-compat" / "api-ledger-policy.json"
REGISTRY = REPO_ROOT / "tools" / "node-compat" / "builtin-registry.json"
VALID_STATUSES = {"tested", "partial", "unimplemented", "unsupported", "unverified"}


class TestNodeApiLedger(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.reference = json.loads(REFERENCE.read_text(encoding="utf-8"))
        cls.ledger = json.loads(LEDGER.read_text(encoding="utf-8"))
        cls.policy = json.loads(POLICY.read_text(encoding="utf-8"))
        cls.registry = json.loads(REGISTRY.read_text(encoding="utf-8"))

    def test_reference_inventory_is_pinned_node_24_24_with_72_modules(self):
        self.assertEqual(self.reference["reference_node_version"], "24.24.0")
        self.assertEqual(self.reference["builtin_module_count"], 72)
        self.assertEqual(len(self.reference["modules"]), 72)
        self.assertEqual(self.ledger["reference_node_version"], "24.24.0")
        self.assertEqual(self.ledger["modules"].keys(), self.reference["modules"].keys())

    def test_policy_covers_every_reference_module_with_valid_status(self):
        ref_names = set(self.reference["modules"])
        policy_names = set(self.policy["modules"])
        self.assertEqual(ref_names, policy_names)
        for name, entry in self.policy["modules"].items():
            self.assertIn(entry["status"], VALID_STATUSES, name)
            self.assertTrue(entry["target_phase"], name)
            if entry["alias_of"] is not None:
                self.assertIn(entry["alias_of"], ref_names, name)
            for field in ("platform_limits", "restrictions", "source_refs", "evidence", "tested_surfaces"):
                self.assertIsInstance(entry[field], list, f"{name}.{field}")
            for ref in entry["source_refs"] + entry["evidence"]:
                self.assertTrue((REPO_ROOT / ref).exists(), f"{name}: missing {ref}")

    def test_registry_and_ledger_registered_flags_are_consistent(self):
        pure = self.registry["pure"]
        derived = set(pure) - {"abort-controller"}
        derived.update(self.registry["native"])
        registered = self.registry["registered"]
        self.assertEqual(len(registered), len(set(registered)))
        self.assertEqual(derived, set(registered))
        for name, module in self.ledger["modules"].items():
            canonical = name.removeprefix("node:")
            self.assertEqual(module["registered_in_runtime"], name in set(registered), name)
            self.assertEqual(module["canonical"], canonical, name)

    def test_engine_specific_scope_keeps_portable_modules(self):
        modules = self.ledger["modules"]
        for name in ("vm", "v8", "inspector", "inspector/promises"):
            row = modules[name]
            self.assertEqual(row["target_phase"], "out_of_scope", name)
            self.assertEqual(row["status"], "unsupported", name)
            self.assertFalse(row["registered_in_runtime"], name)
        for name in ("process", "worker_threads", "perf_hooks", "trace_events",
                     "async_hooks", "util/types", "module", "console"):
            self.assertNotEqual(modules[name]["target_phase"], "out_of_scope", name)

    def test_summary_counts_match_module_rows(self):
        summary = self.ledger["summary"]
        modules = self.ledger["modules"]
        self.assertEqual(summary["reference_builtin_modules"], len(modules))
        self.assertEqual(summary["reference_public_exports"], self.reference["export_count"])
        self.assertEqual(summary["runtime_registered_modules"], sum(1 for m in modules.values() if m["registered_in_runtime"]))
        self.assertEqual(summary["runtime_registered_reference_export_names"],
                         sum(m["reference_export_count"] for m in modules.values() if m["registered_in_runtime"]))
        counts = {status: 0 for status in VALID_STATUSES}
        phases = {}
        for module in modules.values():
            counts[module["status"]] += 1
            phases[module["target_phase"]] = phases.get(module["target_phase"], 0) + 1
        self.assertEqual(summary["by_status"], counts)
        self.assertEqual(summary["by_target_phase"], phases)

    def test_markdown_contains_all_modules_and_links(self):
        text = MARKDOWN.read_text(encoding="utf-8")
        for name in self.reference["modules"]:
            self.assertIn(f"`{name}`", text, name)
        for link in ("node-compat.md", "../evidence/node-api-ledger.json",
                     "../evidence/node-api-reference-v24.24.0.json"):
            self.assertIn(link, text)
            self.assertTrue((MARKDOWN.parent / link).exists(), link)
        self.assertIn("不是兼容率", text)

    def test_export_inventory_excludes_private_and_function_metadata(self):
        for name, module in self.reference["modules"].items():
            self.assertEqual(module["export_count"], len(module["exports"]), name)
            if module["load_status"] != "ok":
                continue
            for export_name, record in module["exports"].items():
                self.assertFalse(export_name.startswith("_"), f"{name}.{export_name}")
                self.assertNotIn(export_name, {"length", "name", "prototype", "arguments", "caller"})
                self.assertIn("kind", record, f"{name}.{export_name}")


if __name__ == "__main__":
    unittest.main()