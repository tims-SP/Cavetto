# Local registry recovery across four signed releases

On 2026-12-20 UTC, the [Linux desktop test](../../../../../tools/e2e/run-linux-registry.py) at `b0b857f` used the packed SDK, an independent CLI and a **debug desktop executable** on Debian 13 x86-64. The publisher created a new notes app and signed versions 1, 2, 9 and 10. The recipient used two desktop processes on a private Xvfb display, XTEST input and the GTK file portal. All service addresses were numeric loopback addresses. The ephemeral publisher, recipient and signing material were private test fixtures.

The [original report](summary.json) identifies the desktop, CLI, SDK and signed artifacts by SHA-256. It records 63 clicks, 14 picker actions, 73 captured frames and both successful desktop exits. The 23 original PNGs here show the main decisions and outcomes. No invitation, access token, private key or user profile is included.

1. [Closing the picker](discovery-closed-picker.png) and [explicitly canceling](discovery-cancelled-picker.png) left Connect unavailable. After the [wrong public key](discovery-wrong-rejected.png) failed, the recipient verified the correct key and [canceled the review](discovery-preview-cancel.png). Both paths left the library empty.
2. The recipient [installed version 1](discovery-first-installed.png) and [saved maple syrup](discovery-first-saved.png). The test stopped the service after selecting version 2 and before downloading. The [offline error](discovery-offline.png) kept version 1 installed. It [opened with the saved note](discovery-offline-opened.png).
3. A new service process reused the same address. After a desktop restart, the [old invitation returned HTTP 401](retry-expired-rejected.png). The recipient chose fresh access. The test suspended only the private registry process to keep the [download pending](retry-in-flight.png). The recipient [canceled the download](retry-cancelled-download.png) and retried after the service resumed.
4. The recipient checked the [version 2 review](retry-updated-review.png), [installed the update](retry-updated-installed.png), [reopened the old note](retry-updated-opened.png) and [saved ginger tea](retry-updated-saved.png). The test compared the complete publisher fingerprint at each successful review.
5. The service published versions 9 and 10. The [first page](retry-latest.png) showed 10, 9, 2 in numeric order. The [second page](retry-older.png) showed 1. A [direct downgrade was rejected](retry-downgrade-blocked.png). Going back and choosing Previous returned to the [same first page](retry-latest-again.png).
6. With the service stopped, the recipient [confirmed a local rollback](retry-rollback-confirm.png), [restored version 1](retry-rollback-result.png) and [reopened ginger tea](retry-rolled-back-opened.png). The recipient then [uninstalled and deleted the private data](retry-delete-result.png). The final state had no installed version and no retained sandbox.

## Repeat

Follow the [registry prerequisites](../../../../product/features/FTR-ECO-005-independent-apps.md#discover-and-update-in-the-linux-manager) and run the [window test](../README.md#repeat) with a fresh output directory. The `--offline` option uses a local npm cache. The actual registry requests use TCP on this computer. Fresh builds, keys, ports and capture digests will vary.

To check the archived report and every included capture, run this from the repository root.

```sh
python3 - <<'PY'
from pathlib import Path
from hashlib import sha256
import json
root = Path("docs/evidence/rune-linux-2026-12-19/registry-window/resilience")
raw = (root / "summary.json").read_bytes()
assert sha256(raw).hexdigest() == "66922bfd8ef2b1df1b9f91a1b6d138f45ed13b93d4b15188c6769c05c7632441"
events = json.loads(raw)["events"]
frames = {e["image"]: e["sha256"] for e in events if e["event"] == "frame"}
assert len(frames) == 73
images = list(root.glob("*.png"))
assert len(images) == 23
assert all(sha256(p.read_bytes()).hexdigest() == frames[p.name] for p in images)
assert [e["version"] for e in events if e["event"] == "published"] == [1, 2, 9, 10]
assert [e["versions"] for e in events if e["event"] == "visible-order"] == [[2, 1], [2, 1], [10, 9, 2], [10, 9, 2]]
assert [e["version"] for e in events if e["event"] == "opened-selection"] == [1, 1, 2, 1]
assert [e["exit"] for e in events if e["event"] == "desktop-closed"] == [0, 0]
assert events[-1]["app_removed"] and events[-1]["private_data_removed"]
PY
```

This covers a controlled local service. Installed Release builds, physical desktops, public distribution, remote authentication and network fault tolerance require separate acceptance.
