"""Regression tests for the Node compatibility plan. Spec: docs/specs/node-compat.md"""
from pathlib import Path
import runpy
import unittest


CHECK = runpy.run_path(str(Path(__file__).resolve().parents[1] / "node-compat" / "check-worklist.py"))


class TestNodeWorklist(unittest.TestCase):
    def setUp(self):
        self.entry = ["P1", "crypto", "顶层", "DH", "公开接口", "尚缺名称", "核验密钥导入"]
        self.module = {
            "name": "crypto", "missing": ["DH"], "registered": True, "unreadable": [],
            "missingPrototypeMembers": [], "blockedPrototypeMembers": [{"key": "DH", "member": "getPrime"}],
        }
        self.report = {
            "reference": "24.24.0", "rows": [self.module],
            "counts": {"modules": 1, "registered": 1, "unreadable": 0, "missing": 1,
                       "missingPrototypeMembers": 0, "blockedPrototypeMembers": 1},
        }

    def test_expand_only_in_scope_parents(self):
        exported = CHECK["remaining"](self.report, [self.entry])
        self.assertEqual([row[3] for row in exported], ["DH", "DH.getPrime"])
        self.assertEqual(exported[1][5], "等待顶层")
        self.entry[5] = "按范围排除"
        self.assertEqual(CHECK["remaining"](self.report, [self.entry]), [])

    def test_present_parent_requires_review_of_missing_members(self):
        self.module.update(missing=[], blockedPrototypeMembers=[], missingPrototypeMembers=["DH.getPrime"])
        self.report["counts"].update(missing=0, blockedPrototypeMembers=0, missingPrototypeMembers=1)
        changes, unknown = CHECK["compare"](self.report, [self.entry])
        self.assertEqual(len(changes), 1)
        self.assertEqual(unknown, [("crypto", "原型", "DH.getPrime")])
        self.assertEqual(self.entry[5], "已补齐名称")

    def test_reject_duplicate_or_stale_dependencies(self):
        self.module["blockedPrototypeMembers"] *= 2
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            CHECK["remaining"](self.report, [self.entry])
        self.module["missing"] = []
        with self.assertRaisesRegex(ValueError, "Invalid prototype"):
            CHECK["remaining"](self.report, [self.entry])
