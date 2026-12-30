"""Check the WASI Cargo argument vector with and without optional features."""
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "build-core-web.sh"


@unittest.skipUnless(os.name == "posix" and shutil.which("bash"), "requires a POSIX build host")
class BuildCoreWebTests(unittest.TestCase):
    def test_optional_flags_keep_exact_argument_boundaries(self):
        with TemporaryDirectory(prefix="wasi sdk ") as d:
            root = Path(d)
            for command, body in (("node", "exit 0"), ("cargo", r'''printf '%s\0' "$@"''')):
                path = root / command
                path.write_text("#!/bin/sh\n" + body + "\n")
                path.chmod(0o755)
            shell = "/bin/bash" if Path("/bin/bash").is_file() else shutil.which("bash")
            for devtools, node, features in (("0", "0", ""), ("1", "0", "devtools"),
                                            ("0", "1", "node-compat-web"),
                                            ("1", "1", "devtools,node-compat-web")):
                with self.subTest(devtools=devtools, node=node):
                    env = dict(os.environ, WASI_SDK_PATH=d, CAVETTO_WEB_DEVTOOLS=devtools,
                               CAVETTO_NODE_WEB=node, PATH=d + os.pathsep + os.environ["PATH"])
                    out = subprocess.check_output([shell, SCRIPT, "web", "--compile-only"], env=env)
                    args = out.decode().split("\0")[:-1]
                    expected = []
                    if node == "1":
                        expected += ["--config", "profile.dev.package.ring.opt-level=3",
                                     "--config", "profile.dev.package.aes.opt-level=3"]
                    expected += ["rustc"]
                    if features:
                        expected += ["--features", features]
                    self.assertEqual(args[:args.index("--locked")], expected)
                    self.assertIn(f"native={d}/share/wasi-sysroot/lib/wasm32-wasip1", args)
                    self.assertNotIn("", args)
