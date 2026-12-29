"""Offline tests for the operator-assisted Android upgrade. No adb or signing tools."""
import hashlib
from importlib import import_module
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

upgrade = import_module("tools.e2e.run-android-upgrade")


class AndroidUpgradeTests(unittest.TestCase):
    def test_pair_requires_matching_signer_id_debug_and_increasing_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            apk = Path(tmp, "sample.apk")
            apk.write_bytes(b"fixture")
            valid = ["Signer #1 certificate SHA-256 digest: " + "a" * 64, upgrade.PACKAGE, "true", "1"]
            new = [*valid[:3], "2"]
            with patch.object(upgrade, "output", side_effect=valid + new):
                self.assertEqual(upgrade.pair(apk, apk)[1][0], 2)
            for index, bad in ((0, valid[0][:-1] + "b"), (0, ""), (1, "other"), (2, "false"), (3, "1")):
                other = new.copy()
                other[index] = bad
                with self.subTest(index=index), patch.object(upgrade, "output", side_effect=valid + other):
                    with self.assertRaises(RuntimeError):
                        upgrade.pair(apk, apk)

    def test_reject_existing_package_before_install(self):
        device = Mock()
        device.execute.side_effect = [b"usb:1", b"0", b"0", b"UserInfo{0:Owner:13}",
                                      b"package:android\npackage:app.cavetto.devhost\n"]
        with self.assertRaisesRegex(RuntimeError, "clean test device"):
            upgrade.run(device, None, None, None)
        self.assertNotIn("install", [call.args[0] for call in device.execute.call_args_list])

    def test_replace_only_on_second_install_and_check_actual_bytes(self):
        device = Mock()
        with tempfile.TemporaryDirectory() as tmp:
            apk = Path(tmp, "sample.apk")
            apk.write_bytes(b"fixture")
            digest = hashlib.sha256(b"fixture").hexdigest()
            for replace in (False, True):
                device.execute.side_effect = [b"Success", b"package:/data/app/id/base.apk", digest.encode()]
                upgrade.install(device, apk, (1, "signer", digest), replace=replace)
            calls = [call.args for call in device.execute.call_args_list]
            self.assertEqual([c[1] for c in calls if c[0] == "install"], ["-R", "-r"])
            device.execute.side_effect = [b"Success", b"package:/data/app/id/base.apk", b"changed"]
            with self.assertRaisesRegex(RuntimeError, "differs"):
                upgrade.install(device, apk, (1, "signer", digest))

    def test_policy_must_really_be_absent(self):
        device = Mock()
        with patch.object(upgrade, "installations", return_value=[("id", 1)]):
            device.execute.return_value = b"system/presentation/provider-access.json"
            with self.assertRaisesRegex(RuntimeError, "pre-policy"):
                upgrade.legacy(device, "connections")
            device.execute.return_value = b""
            self.assertEqual(upgrade.legacy(device, "connections"), [("id", 1)])

    def test_granting_sharing_must_not_enable_saving(self):
        def node(name):
            if name.endswith("-status"):
                return {"name": "Allowed" if name.startswith("provider-collect") and allowed else "Not allowed"}
            if name == "board-title":
                return {"name": "Bring your own reading list"}
            return {"states": {"enabled": name == "save-as"}}

        def press(instruction):
            nonlocal allowed
            allowed = allowed or instruction.startswith("Confirm only Reader")

        allowed = False
        with patch.object(upgrade, "step", press), self.assertRaisesRegex(RuntimeError, "also enabled"):
            upgrade.authorize(node, Mock())

    def test_receipt_and_document_must_survive_restart(self):
        data = b"Title\nSample"
        record = dict(file="Documents/article-0123456789abcdef.txt", status="saved",
                      bytes=len(data), sha256=hashlib.sha256(data).hexdigest())
        device = Mock()
        device.read.return_value = data

        def node(name):
            return {"value": json.dumps(record)}

        original = upgrade.receipt(node, device)
        self.assertEqual(upgrade.receipt(node, device, original), original)
        for key, bad in (("file", "../sample.txt"), ("status", "unknown"), ("bytes", 0),
                         ("sha256", "0" * 64), ("file", "Documents/article-1111111111111111.txt")):
            with self.subTest(key=key), patch.dict(record, {key: bad}), self.assertRaises(RuntimeError):
                upgrade.receipt(node, device, original)

    def test_images_requires_in_place_upgrade_after_cancel_and_restart(self):
        device = Mock()
        device.launch.return_value = unittest.mock.MagicMock()
        old, new = [("same", 1)], [("same", 2)]
        for stages in ((old, new, new), (new, new, new), (old, [("replacement", 2)], new), (old, new, old)):
            with self.subTest(stages=stages), patch.object(upgrade, "step"), \
                    patch.object(upgrade, "observe", return_value=lambda key: {"states": {"enabled": True}}), \
                    patch.object(upgrade, "installations", side_effect=stages):
                if stages == (old, new, new):
                    upgrade.check_images(device, "cli", old)
                else:
                    with self.assertRaises(RuntimeError):
                        upgrade.check_images(device, "cli", old)
