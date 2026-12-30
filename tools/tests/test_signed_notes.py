"""The Web trials must use the desktop recipient's verified Notes artifacts."""

import argparse
import importlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

TOOLS = Path(__file__).resolve().parents[1]
with patch.object(sys, "path", [str(TOOLS / "e2e"), *sys.path]):
    import signed_notes
    suite = importlib.import_module("run-ecosystem")


class SignedNotesTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name).resolve()
        self.cli = self.root / "cavetto-dev"
        self.cli.touch()
        self.events = [{"target": "registry", "event": "receipts"}]
        (self.root / "summary.json").write_text(json.dumps({"events": self.events}))
        self.parser = argparse.ArgumentParser()
        signed_notes.arguments(self.parser)
        self.parser.add_argument("--update", type=Path)
        self.parser.error = Mock(side_effect=ValueError)
        self.args = self.parser.parse_args(["--cli", str(self.cli), "--ecosystem", str(self.root)])

    def test_exact_run_and_independent_cli_required_before_selection(self):
        with patch.object(suite, "verify_handoff") as handoff, patch.object(suite, "verify_downloads") as verify:
            signed_notes.verified(self.parser, self.args, upgrade=True)
            handoff.assert_called_once_with(self.events)
            files = self.root / "downloads"
            verify.assert_called_once_with(files, self.events, self.cli)
            self.assertEqual(self.args.public, files / "publisher.pub")
            self.assertEqual(self.args.first, files / "Journal 1.cavetto")
            self.assertEqual(self.args.update, files / "Journal 3.cavetto")

    def test_missing_receipts_and_changed_bytes_stop_before_assignment(self):
        with self.assertRaises(AssertionError):
            signed_notes.verified(self.parser, self.args)
        with patch.object(suite, "verify_handoff"), patch.object(suite, "verify_downloads", side_effect=AssertionError):
            with self.assertRaises(AssertionError):
                signed_notes.verified(self.parser, self.args)
        self.assertIsNone(self.args.first)
        self.assertIsNone(self.args.public)

    def test_archived_mode_still_checks_handoff_frames_and_signed_downloads(self):
        self.args.archived_ecosystem = True
        with patch.object(suite, "verify_handoff") as handoff, \
                patch.object(suite, "verify_reinstall_frames") as frames, \
                patch.object(suite, "verify_downloads") as verify:
            signed_notes.verified(self.parser, self.args, upgrade=True)
            handoff.assert_called_once_with(self.events)
            frames.assert_called_once_with(self.root, self.events)
            verify.assert_called_once_with(self.root / "downloads", self.events, self.cli, archived=True)
            self.assertEqual(self.args.first, self.root / "downloads" / "Journal 1.cavetto")

    def test_archived_mode_never_accepts_failed_provenance_or_changed_downloads(self):
        self.args.archived_ecosystem = True
        for failed in ("verify_handoff", "verify_reinstall_frames", "verify_downloads"):
            with self.subTest(failed=failed), patch.object(suite, "verify_handoff"), \
                    patch.object(suite, "verify_reinstall_frames"), patch.object(suite, "verify_downloads"):
                with patch.object(suite, failed, side_effect=AssertionError("invalid archive")):
                    with self.assertRaisesRegex(AssertionError, "invalid archive"):
                        signed_notes.verified(self.parser, self.args)
                self.assertIsNone(self.args.first)
                self.assertIsNone(self.args.public)

    def test_archived_mode_cannot_replace_the_locked_legacy_fixtures(self):
        args = self.parser.parse_args(["--archived-ecosystem", "--first", str(self.cli),
                                       "--public", str(self.cli)])
        with self.assertRaises(ValueError):
            signed_notes.verified(self.parser, args)

    def test_mixing_runs_or_supplied_inputs_is_rejected(self):
        for field in ("first", "public", "update", "cli"):
            with self.subTest(field=field), patch.object(self.args, field, None if field == "cli" else self.root):
                with self.assertRaises(ValueError):
                    signed_notes.verified(self.parser, self.args)

    def test_legacy_pins_still_reject_an_unexpected_package(self):
        args = self.parser.parse_args(["--first", str(self.cli), "--public", str(self.cli)])
        with self.assertRaisesRegex(AssertionError, "fixture"):
            signed_notes.verified(self.parser, args)
