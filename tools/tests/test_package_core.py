"""Local release and debug artifacts must be complete before staging."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from tools.package_core import verified_bundle


class BundleTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.source = Path(temp.name) / "home.js"
        self.source.write_bytes(b"console.log('home')")
        self.manifest = self.source.with_suffix(".js.manifest.json")
        self.metadata = {"artifact_digest": hashlib.sha256(self.source.read_bytes()).hexdigest()}

    def save(self):
        self.manifest.write_text(json.dumps(self.metadata), encoding="utf-8")

    def test_valid_release_and_debug(self):
        self.save()
        self.assertEqual(verified_bundle(self.source), (self.manifest, self.metadata))
        source_map = self.source.with_suffix(".js.map")
        source_map.write_bytes(b'{"version":3}')
        self.metadata.update(sourcemap_file=source_map.name,
                             sourcemap_digest=hashlib.sha256(source_map.read_bytes()).hexdigest())
        self.save()
        self.assertEqual(verified_bundle(self.source), (self.manifest, self.metadata))
        source_map.write_bytes(b"wrong")
        with self.assertRaisesRegex(ValueError, "source map digest"):
            verified_bundle(self.source)
        source_map.unlink()
        with self.assertRaisesRegex(ValueError, "Cannot read"):
            verified_bundle(self.source)

    def test_missing_or_invalid_manifest(self):
        for data in (None, b"{", b"null", b"[]", b"{}"):
            with self.subTest(data=data):
                if data is not None:
                    self.manifest.write_bytes(data)
                with self.assertRaises(ValueError):
                    verified_bundle(self.source)

    def test_tampered_or_empty_source(self):
        self.save()
        self.source.write_bytes(b"wrong")
        with self.assertRaisesRegex(ValueError, "bundle digest"):
            verified_bundle(self.source)
        self.source.write_bytes(b"")
        self.metadata["artifact_digest"] = hashlib.sha256(b"").hexdigest()
        self.save()
        with self.assertRaisesRegex(ValueError, "Invalid JavaScript"):
            verified_bundle(self.source)

    def test_map_must_be_next_to_its_exact_bundle(self):
        self.metadata["sourcemap_digest"] = "0" * 64
        for name in (None, "../other", "app.js.map", "/tmp/map"):
            with self.subTest(name=name):
                self.metadata["sourcemap_file"] = name
                self.save()
                with self.assertRaisesRegex(ValueError, "source map path"):
                    verified_bundle(self.source)
