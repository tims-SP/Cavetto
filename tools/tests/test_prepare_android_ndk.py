import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools import prepare_android_ndk


class TestAndroidNdk(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.sdk = Path(temp.name)
        spec = json.loads((Path(__file__).parents[1] / "matrix_spec.json").read_text())
        self.version = spec["hermes_engine"]["android_ndk_version"]
        self.ndk = self.sdk / "ndk" / self.version

    def install(self, revision):
        self.ndk.mkdir(parents=True)
        (self.ndk / "source.properties").write_text(f"Pkg.Desc = Android NDK\nPkg.Revision = {revision}\n")

    @patch("tools.prepare_android_ndk.subprocess.run")
    def test_pinned_version_overrides_runner_defaults(self, run):
        self.install(self.version)
        github_env = self.sdk / "github-env"
        github_env.write_text("KEEP=1\n")
        with patch.dict(os.environ, {
            "ANDROID_SDK_ROOT": str(self.sdk),
            "ANDROID_NDK_LATEST_HOME": str(self.sdk / "ndk/latest"),
            "ANDROID_NDK_HOME": str(self.sdk / "ndk/old"),
            "GITHUB_ENV": str(github_env),
        }):
            prepare_android_ndk.main()
        run.assert_not_called()
        self.assertEqual(github_env.read_text().splitlines(), [
            "KEEP=1", f"ANDROID_NDK_HOME={self.ndk}", f"ANDROID_NDK_ROOT={self.ndk}",
        ])

    @patch("tools.prepare_android_ndk.subprocess.run")
    def test_installs_exact_revision_if_missing(self, run):
        run.side_effect = lambda *args, **kwargs: self.install(self.version)
        self.assertEqual(prepare_android_ndk.prepare_ndk(self.sdk, self.version), self.ndk)
        run.assert_called_once_with(["sdkmanager", "--install", f"ndk;{self.version}"], check=True)

    def test_rejects_wrong_libcxx_toolchain(self):
        self.install("27.2.12479018")
        with self.assertRaisesRegex(RuntimeError, "27.2.12479018"):
            prepare_android_ndk.prepare_ndk(self.sdk, self.version)
