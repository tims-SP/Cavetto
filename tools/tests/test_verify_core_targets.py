import io
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

from PIL import Image

from tools.verify_core_targets import digest, screenshot, verify


class CoreTargetChecks(unittest.TestCase):
    def test_rejects_build_only_and_wrong_revision(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "report.zip"
            with zipfile.ZipFile(path, "w") as z:
                z.writestr("revision.txt", "a" * 40)
                z.writestr("target.txt", "ios-simulator")
            with self.assertRaisesRegex(ValueError, "revision"):
                verify(path, "b" * 40)
            with self.assertRaisesRegex(KeyError, "ios/foundation/report.json"):
                verify(path, "a" * 40)

    def test_checks_pixels_and_dev_cli_digest(self):
        canvas = Image.new("RGB", (64, 64))
        with zipfile.ZipFile(io.BytesIO(), "w") as z:
            for name in ("blank", "control", "bad"):
                if name != "blank":
                    canvas.paste((0, 255, 0), (0, 0, 32, 32))
                stream = io.BytesIO()
                canvas.save(stream, format="PNG")
                raw = stream.getvalue()
                z.writestr(name + ".png", raw)
                proof = {"byte_size": len(raw), "sha256": digest(raw) if name != "bad" else "0" * 64}
                z.writestr(name + ".json", json.dumps({"data": {"artifact": proof}}))
                if name == "control":
                    screenshot(z, name, {"sha256": digest(raw)})
                else:
                    with self.assertRaisesRegex(ValueError, name):
                        screenshot(z, name, {"sha256": digest(raw)})
