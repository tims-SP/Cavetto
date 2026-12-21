"""Local release and debug artifacts must be complete before staging."""
import hashlib
from contextlib import chdir
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from tools.package_core import launcher, stage, verified_bundle


class WebPackageTests(unittest.TestCase):
    def test_missing_reactor_cannot_create_an_unannounced_browser_only_package(self):
        with tempfile.TemporaryDirectory() as temp, chdir(temp):
            out = Path("package")
            with self.assertRaisesRegex(ValueError, "Missing Web video reactor"):
                stage(out, "web")
            self.assertFalse(out.exists())


@unittest.skipUnless(os.name == "posix", "Web preview archive includes a POSIX launcher")
class WebLauncherTests(unittest.TestCase):
    def test_no_implicit_override_and_unmodified_explicit_path(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            package = root / "Web kit"
            (package / "bin").mkdir(parents=True)
            name, script = launcher("web")
            command = package / name
            command.write_text(script)
            # Capture the exact argument boundaries seen by the packaged ELF.
            binary = package / "bin/cavetto-web-bridge"
            binary.write_text('#!/bin/sh\nprintf "%s\\0" "$@"\n')
            binary.chmod(0o700)
            def launch(*args):
                return subprocess.run(["/bin/sh", command, *args], env={**os.environ, "XDG_DATA_HOME": folder},
                                      cwd=root, text=True, capture_output=True, timeout=5)

            plain = launch()
            plain.check_returncode()
            self.assertNotIn("--feed", plain.stdout)
            for path in ("选择 * my feed.xml", "-rss.xml", str(root / "input" / "a b.xml")):
                explicit = launch(path)
                explicit.check_returncode()
                self.assertEqual(explicit.stdout, plain.stdout + "--feed\0" + str(root / path) + "\0")
            for invalid in (("",), ("one.xml", "two.xml")):
                self.assertEqual(launch(*invalid).returncode, 2)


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
