"""After the Android Foundation system run, prove that the same files survive a fresh process."""
import hashlib
from importlib import import_module
import json
import os
from pathlib import Path
import sys
import time
from types import SimpleNamespace

from foundation_mobile import TestDevice, tap_point

driver = import_module("run-android-e2e")
if len(sys.argv) != 4:
    raise SystemExit("Usage: run-android-cold-save.py REPORT_JSON NEW_DIR TEST_AVD_NAME")
report_path, output, avd = sys.argv[1:]
report = json.loads(Path(report_path).read_text())
out = Path(output)
out.mkdir()
if not __debug__:
    raise RuntimeError("Checks require Python assertions")
serial = os.environ["ANDROID_SERIAL"]
device = TestDevice(SimpleNamespace(android_serial=serial, device_ready_timeout=90))
assert avd.startswith("Cavetto-run-phone-")
assert device.execute("emu", "avd", "name").decode().splitlines()[0].strip() == avd
assert device.execute("shell", "getprop", "ro.kernel.qemu").strip() == b"1"
assert device.foreground()
assert report["platform"] == "android" and report["file_verified"]
assert report["restarted"] and report["conflict_preserved"]
assert len(report["mobile_launches"]) == 2
receipt = report["receipt"]
assert receipt["status"] == "saved"
doc = Path(receipt["file"])
assert doc.parent == Path("Documents")
archive = Path("Archive") / doc.name
expected = dict(receipt, file=archive.as_posix())
before = device.read(doc)
assert before == device.read(archive)
assert 0 < len(before) == receipt["bytes"]
assert hashlib.sha256(before).hexdigest() == receipt["sha256"]
old = driver.android_pid()
with device.launch() as endpoint:
    new = driver.android_pid()
    assert new != old, "Cold launch did not replace the Android process"

    def painted(element):
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            result = driver.run_cli("target/release/cavetto-dev", endpoint, device.token,
                                    None, "query", "--id", element)
            data = result.get("data") or {}
            hits = data.get("matches", [])
            if data.get("boundsConsistent") and len(hits) == 1 and hits[0].get("bounds"):
                return hits[0]
            time.sleep(0.15)
        raise TimeoutError(element)

    driver.wait_for_drawing(new)
    nav = painted("nav-files")
    assert device.foreground()
    density = device.execute("shell", "wm", "density").decode()
    x, y = tap_point(nav["bounds"], density)
    device.execute("shell", "input", "tap", str(x), str(y))
    visible = json.loads(painted("file-receipt")["value"])
    assert visible == expected, "Restored Files receipt differs from verified Archive copy"
    assert device.read(doc) == device.read(archive) == before
    assert device.foreground() and driver.android_pid() == new
    device.screenshot(out / "files.png")
    proof = dict(new_process=True, files_tap=True, documents_unchanged=True,
                 archive_unchanged=True, receipt_matches_archive=True,
                 bytes=len(before), sha256=receipt["sha256"], status=visible["status"])
    (out / "proof.json").write_text(json.dumps(proof, indent=2) + "\n")
    print("ANDROID_COLD_SAVE_PASS", len(before))
