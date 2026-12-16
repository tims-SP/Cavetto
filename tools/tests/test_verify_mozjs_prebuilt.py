#!/usr/bin/env python3
"""Tests for tools/verify_mozjs_prebuilt.py."""
from __future__ import annotations

import copy
import hashlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock
from urllib.request import urlopen  # noqa: F401  (documents network dependency)

TOOLS_DIR = Path(__file__).resolve().parent.parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import verify_mozjs_prebuilt as vmp

MANIFEST_PATH = TOOLS_DIR / "mozjs_prebuilt_manifest.json"


class TestMozjsPrebuiltManifest(unittest.TestCase):
    def test_repo_manifest_has_six_targets_and_pinned_digests(self):
        manifest = vmp.load_manifest(MANIFEST_PATH)
        self.assertEqual(list(manifest["targets"]), list(vmp.REQUIRED_TARGETS))
        self.assertEqual(
            manifest["targets"]["linux-x86_64"]["sha256"],
            "a8b13b584ad1ad54fa105f8dd989a9324a9cafd70d2fdd713b0d05f370e89580",
        )
        self.assertEqual(
            manifest["targets"]["web-wasm32"]["sha256"],
            "54a9e57b4e7bcd19b9779d0e5904604a20a176c8280a22c12c3017e7fa4aac0a",
        )
        self.assertEqual(manifest["targets"]["ios-aarch64"]["kind"], "source")
        self.assertEqual(
            manifest["targets"]["ios-aarch64"]["sha256"],
            "19b4ff0a56583210227c1f036bea7101d4c0d11f3b1c18281ed5f0df8a90abde",
        )

    def test_rejects_missing_or_extra_target(self):
        manifest = vmp.load_manifest(MANIFEST_PATH)
        missing = copy.deepcopy(manifest)
        del missing["targets"]["android-aarch64"]
        with self.assertRaisesRegex(vmp.VerificationError, "missing targets"):
            vmp.validate_manifest(missing)
        extra = copy.deepcopy(manifest)
        extra["targets"]["linux-x86_64-debug"] = copy.deepcopy(extra["targets"]["linux-x86_64"])
        with self.assertRaisesRegex(vmp.VerificationError, "unexpected targets"):
            vmp.validate_manifest(extra)

    def test_rejects_bad_digest_unsafe_asset_and_duplicate_asset(self):
        manifest = vmp.load_manifest(MANIFEST_PATH)
        bad_hash = copy.deepcopy(manifest)
        bad_hash["targets"]["linux-x86_64"]["sha256"] = "abc"
        with self.assertRaisesRegex(vmp.VerificationError, "invalid sha256"):
            vmp.validate_manifest(bad_hash)
        unsafe = copy.deepcopy(manifest)
        unsafe["targets"]["linux-x86_64"]["asset"] = "../escape.tar.gz"
        with self.assertRaisesRegex(vmp.VerificationError, "unsafe asset"):
            vmp.validate_manifest(unsafe)
        duplicate = copy.deepcopy(manifest)
        duplicate["targets"]["windows-x86_64"]["asset"] = duplicate["targets"]["linux-x86_64"]["asset"]
        with self.assertRaisesRegex(vmp.VerificationError, "duplicate prebuilt asset"):
            vmp.validate_manifest(duplicate)

    def test_rejects_http_urls_and_mismatched_release_url(self):
        manifest = vmp.load_manifest(MANIFEST_PATH)
        http = copy.deepcopy(manifest)
        http["release_url"] = "http://example.invalid/release"
        with self.assertRaisesRegex(vmp.VerificationError, "https://"):
            vmp.validate_manifest(http)
        wrong_tag = copy.deepcopy(manifest)
        wrong_tag["release_url"] = "https://github.com/servo/mozjs/releases/tag/other"
        with self.assertRaisesRegex(vmp.VerificationError, "release tag"):
            vmp.validate_manifest(wrong_tag)


class TestMozjsPrebuiltVerification(unittest.TestCase):
    def _manifest(self) -> dict:
        return vmp.load_manifest(MANIFEST_PATH)

    def _write(self, directory: Path, name: str, payload: bytes) -> Path:
        path = directory / name
        path.write_bytes(payload)
        return path

    def test_verify_all_archives_and_report_sizes(self):
        manifest = self._manifest()
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            expected = {}
            for target in vmp.REQUIRED_TARGETS:
                entry = manifest["targets"][target]
                payload = f"payload-{target}".encode()
                digest = hashlib.sha256(payload).hexdigest()
                expected[target] = digest
                self._write(directory, entry["asset"], payload)
            manifest = copy.deepcopy(manifest)
            for target, digest in expected.items():
                manifest["targets"][target]["sha256"] = digest
            result = vmp.verify_archives(manifest, directory)
            self.assertTrue(result["ok"], result["errors"])
            self.assertEqual(set(result["targets"]), set(vmp.REQUIRED_TARGETS))
            for target in vmp.REQUIRED_TARGETS:
                self.assertEqual(result["targets"][target]["status"], "verified")
                self.assertGreater(result["targets"][target]["bytes"], 0)

    def test_detects_tampered_archive(self):
        manifest = copy.deepcopy(self._manifest())
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            target = "linux-x86_64"
            manifest["targets"][target]["sha256"] = hashlib.sha256(b"good").hexdigest()
            path = self._write(directory, manifest["targets"][target]["asset"], b"bad")
            result = vmp.verify_archives(manifest, directory, targets=[target])
            self.assertFalse(result["ok"])
            self.assertEqual(result["targets"][target]["status"], "error")
            self.assertIn("sha256 mismatch", result["errors"][0])
            self.assertEqual(result["targets"][target]["actual_sha256"], hashlib.sha256(b"bad").hexdigest())
            self.assertGreater(path.stat().st_size, 0)

    def test_missing_and_source_optional_handling(self):
        manifest = self._manifest()
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            result = vmp.verify_archives(manifest, directory, targets=["web-wasm32"])
            self.assertFalse(result["ok"])
            result = vmp.verify_archives(manifest, directory, targets=["web-wasm32"], allow_missing=True)
            self.assertTrue(result["ok"])
            self.assertEqual(result["targets"]["web-wasm32"]["status"], "missing")
            result = vmp.verify_archives(
                manifest, directory, targets=["ios-aarch64"], allow_source_missing=True
            )
            self.assertTrue(result["ok"])
            self.assertEqual(result["targets"]["ios-aarch64"]["status"], "missing")
            result = vmp.verify_archives(manifest, directory, targets=["ios-aarch64"])
            self.assertFalse(result["ok"])

    def test_fetch_downloads_missing_and_skips_verified(self):
        manifest = copy.deepcopy(self._manifest())
        target = "linux-x86_64"
        payload = b"synthetic prebuilt archive"
        manifest["targets"][target]["sha256"] = hashlib.sha256(payload).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            calls = []

            def fake_download(url: str, destination: Path, *, timeout: float = 120.0) -> None:
                calls.append(url)
                destination.write_bytes(payload)

            with mock.patch.object(vmp, "_download_to", fake_download):
                first = vmp.fetch_archives(manifest, directory, targets=[target])
                second = vmp.fetch_archives(manifest, directory, targets=[target])
            self.assertTrue(first["ok"], first["errors"])
            self.assertEqual(first["downloaded"], [target])
            self.assertEqual(second["downloaded"], [])
            self.assertEqual(len(calls), 1)
            self.assertEqual(calls[0], manifest["download_base"] + manifest["targets"][target]["asset"])
            self.assertFalse(list(directory.glob("*.part")))

    def test_fetch_rejects_downloaded_hash_mismatch_and_existing_mismatch(self):
        manifest = copy.deepcopy(self._manifest())
        target = "web-wasm32"
        manifest["targets"][target]["sha256"] = hashlib.sha256(b"expected").hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)

            def fake_download(url: str, destination: Path, *, timeout: float = 120.0) -> None:
                destination.write_bytes(b"unexpected")

            with mock.patch.object(vmp, "_download_to", fake_download):
                with self.assertRaisesRegex(vmp.VerificationError, "downloaded archive hash mismatch"):
                    vmp.fetch_archives(manifest, directory, targets=[target])
            self.assertFalse(list(directory.glob("*.part")))
            self.assertFalse((directory / manifest["targets"][target]["asset"]).exists())

            self._write(directory, manifest["targets"][target]["asset"], b"corrupt")
            with mock.patch.object(vmp, "_download_to", fake_download):
                with self.assertRaisesRegex(vmp.VerificationError, "refusing overwrite"):
                    vmp.fetch_archives(manifest, directory, targets=[target])

    def test_remote_manifest_check_detects_digest_drift(self):
        manifest = copy.deepcopy(self._manifest())
        assets = []
        for target in vmp.REQUIRED_TARGETS:
            entry = manifest["targets"][target]
            if entry["kind"] == "prebuilt":
                assets.append({"name": entry["asset"], "digest": "sha256:" + entry["sha256"]})
        assets[0]["digest"] = "sha256:" + "0" * 64
        response = mock.MagicMock()
        response.__enter__.return_value = io.BytesIO(json.dumps({"assets": assets}).encode())
        with mock.patch.object(vmp, "urlopen", return_value=response):
            result = vmp.check_remote_manifest(manifest)
        self.assertFalse(result["ok"])
        self.assertEqual(len(result["errors"]), 1)
        self.assertIn("remote digest mismatch", result["errors"][0])

    def test_cli_writes_report_and_returns_failure_for_missing_archive(self):
        manifest = copy.deepcopy(self._manifest())
        target = "linux-x86_64"
        manifest["targets"][target]["sha256"] = hashlib.sha256(b"archive").hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            manifest_path = tmp_path / "manifest.json"
            manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
            report = tmp_path / "report.json"
            code = vmp.main([
                "--manifest", str(manifest_path), "--verify-dir", str(tmp_path / "artifacts"),
                "--target", target, "--report", str(report),
            ])
            self.assertEqual(code, 1)
            data = json.loads(report.read_text(encoding="utf-8"))
            self.assertEqual(data["schema"], "cavetto-mozjs-prebuilt-report/v1")
            self.assertFalse(data["checks"]["verify"]["ok"])

    def test_cli_manifest_only_succeeds_without_network(self):
        with tempfile.TemporaryDirectory() as tmp:
            report = Path(tmp) / "report.json"
            self.assertEqual(
                vmp.main(["--manifest", str(MANIFEST_PATH), "--report", str(report)]), 0
            )
            data = json.loads(report.read_text(encoding="utf-8"))
            self.assertTrue(data["checks"]["manifest"]["ok"])


if __name__ == "__main__":
    unittest.main()