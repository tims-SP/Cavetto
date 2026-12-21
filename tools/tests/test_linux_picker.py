"""Guard the signed picker acceptance driver, independent of the real X11 run."""

import importlib
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
import xml.etree.ElementTree as ET


DRIVERS = Path(__file__).resolve().parents[1] / "e2e"
with patch.object(sys, "path", [str(DRIVERS), *sys.path]):
    picker = importlib.import_module("run-linux-picker")


class SignedPickerTest(unittest.TestCase):
    def test_document_counts_cover_two_formats_and_non_bmp_text(self):
        for count in (2, 3):
            rss = ET.fromstring(picker.sample(count))
            items = rss.findall("./channel/item")
            self.assertEqual(len(items), count)
            self.assertTrue(all(item.findtext("description") for item in items))
        text = picker.sample(5, atom=True)
        articles = ET.fromstring(text).findall("{http://www.w3.org/2005/Atom}entry")
        self.assertEqual(len(articles), 5)
        self.assertTrue(all(article.findtext("{http://www.w3.org/2005/Atom}content")
                            for article in articles))
        self.assertIn("\r\n", text)
        self.assertTrue(any(ord(ch) > 65535 for ch in text))

    def test_a_different_signed_declaration_never_reaches_the_recipient(self):
        for altered in (1, 2, 3):
            with self.subTest(altered=altered), tempfile.TemporaryDirectory() as work:
                base = Path(work)
                consumer, root = base / "consumer", base / "project"
                consumer.mkdir()
                root.mkdir()
                project = SimpleNamespace(cli="test", env={}, temp=base, root=root,
                                          source=root / "main.tsx", run=Mock(), record=Mock())

                def wrong_declaration(cli, folder, env, action, *options):
                    public = folder / "publisher.pub"
                    if action == "keygen":
                        public.write_bytes(b"example test identity")
                        return {"publisher": picker.sha256(public)}
                    self.assertEqual(action, "pack")
                    config = json.loads((root / "cavetto.json").read_text())
                    current = config["version"]
                    expected = ["file.picker"] if current == 2 else []
                    self.assertEqual(config["permissions"], expected)
                    if current == altered:
                        expected = [] if expected else ["file.picker"]
                    archive = Path(options[options.index("--out") + 1])
                    archive.write_bytes(b"untrusted test input")
                    return dict(id=picker.APP, version=current, capabilities=expected,
                                publisher=picker.sha256(public), digest=picker.sha256(archive))

                with patch.object(picker, "package", wrong_declaration), \
                        self.assertRaisesRegex(AssertionError, "permission declaration"):
                    picker.publish(project, consumer)
                self.assertFalse((consumer / f"Feed {altered}.cavetto").exists())
                self.assertEqual(project.record.call_count, altered - 1)

    def test_review_requires_permission_copy_and_a_matching_fingerprint_before_update(self):
        driver = Mock()
        with patch.object(picker, "fingerprint", side_effect=AssertionError("wrong key")), \
                self.assertRaisesRegex(AssertionError, "wrong key"):
            picker.Reader.install(driver, "candidate", 2)
        conditions = driver.read.call_args.kwargs["conditions"]
        for term in ("replaces version 1", "file picker", "You choose each time", "does not receive a path"):
            self.assertIn(term, conditions)
        driver.click.assert_not_called()
        driver.record.assert_not_called()

    def test_settings_evidence_must_match_the_release_permission_and_user(self):
        release = {"id": picker.APP, "version": 2, "digest": "selected"}
        reasons = ["block_requested", "blocked"]
        driver = Mock(versions={2: release})
        for wrong in ("app", "permission", "origin", "outcome", "mutation"):
            with self.subTest(wrong=wrong):
                review = dict(app=release, capability="file.picker", state="denied")
                data = dict(changed=False, review=review, history=[{"envelope": {
                    "origin": {"actor": "user", "channel": "host_ui"},
                    "payload": {"capability_id": "file.picker", "reason": reason}
                }} for reason in reasons])
                receipt = data["history"][-1]["envelope"]
                if wrong == "app":
                    review["app"] = dict(release, digest="superseded")
                elif wrong == "permission":
                    receipt["payload"]["capability_id"] = "storage.app"
                elif wrong == "origin":
                    receipt["origin"] = dict(actor="agent", channel="cli")
                elif wrong == "outcome":
                    receipt["payload"]["reason"] = "change_unconfirmed"
                else:
                    data["changed"] = True
                driver.fetch.return_value = data
                with self.assertRaises(AssertionError):
                    picker.Reader.access(driver, "after-block", "denied", reasons)
                driver.record.assert_not_called()
