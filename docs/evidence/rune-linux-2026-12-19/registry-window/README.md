# Desktop discovery, update and offline recovery

On 2026-12-20 UTC the [registry window test](../../../../tools/e2e/run-linux-registry.py) at `a151957` exercised two debug desktop processes on Debian 13 x86-64. Each started through the normal Cavetto GUI, navigated to Apps and opened Manage packages. XTEST drove the real Rune windows and GTK portal on isolated Xvfb with xfwm4. Only the publisher, registry operator and independent observer used the CLI. The observer checked package signatures and read application status. No CLI operation selected a version for the GUI user.

The [original report](summary.json) identifies the exact desktop and CLI executables and the packed SDK. It records two independently built versions of one new application signed by the same temporary publisher, three full publisher fingerprint checks, 46 recorded GUI clicks, ten file chooser actions, four app launches, two successful desktop exits and 56 frame digests. Eighteen selected PNGs are included here. All 56 SHA-256 values were rechecked before selecting the excerpts. The desktop received a temporary invitation and independently supplied public keys through the chooser. The report excludes picker images, absolute local paths, access credentials and private keys.

1. [Closing the system picker](discovery-cancelled-picker.png) left Connect unavailable. Choosing the invitation again showed the [address for confirmation](discovery-preview-connect.png). An [unrelated key failed](discovery-wrong-rejected.png). After the correct key produced a [verified review](discovery-preview-review.png), [Cancel left the library empty](discovery-preview-cancel.png). The observer confirmed an empty selection three times.
2. The user chose the verified package again, [installed version 1](discovery-first-installed.png), opened it and [saved maple syrup](discovery-first-saved.png). The publisher then released version 2. The [catalog](discovery-interrupted-listing.png) showed both releases. The operator stopped the real HTTP listener after version and key selection. The [failed download](discovery-offline.png) left version 1 selected. [Reopening offline](discovery-offline-opened.png) restored the first note.
3. A new registry process issued fresh access. A fresh desktop process [reviewed version 2](retry-updated-review.png) and [selected it for first launch](retry-updated-installed.png). The operator stopped the service. [Version 2 restored the existing note](retry-updated-opened.png) and [saved ginger tea](retry-updated-saved.png).
4. Still offline, the user [confirmed rollback](retry-rollback-confirm.png). [The manager restored version 1](retry-rollback-result.png), which [retained the later edit](retry-rolled-back-opened.png). [Uninstall and delete](retry-delete-result.png) left no selected package or retained sandbox according to the public status command.

The first image records a misleading file portal error in the tested desktop. A separate GTK probe observed response 1 when clicking Cancel and response 2 on Escape and Alt+F4. The latter can also signal a refused or incomplete request. Gateway change `2a9720b` keeps explicit cancellation silent and identifies an incomplete selection separately. Six focused file dialog tests and the three real chooser actions passed against the updated Gateway alone. The original desktop run predates this change.

## Repeat

Follow the [registry instructions and prerequisites](../../../product/features/FTR-ECO-005-independent-apps.md#discover-and-update-in-the-linux-manager). The recorded test used a populated npm cache, an unpacked CLI and the debug desktop. Supply an executable temporary directory and a fresh output directory. A standard system portal uses the default prefix.

```sh
python3 tools/e2e/run-linux-registry.py --offline \
  --desktop "$CAVETTO_DESKTOP" --dev-home "$CAVETTO_DEV_HOME" \
  --sdk "$SDK_TARBALL" --portal-prefix "$PORTAL_PREFIX" \
  --out target/reports/registry-window
```

For this archived run, verify the report and the included image digests from the repository root.

```sh
python3 - <<'PY'
from pathlib import Path
from hashlib import sha256
import json
folder = Path("docs/evidence/rune-linux-2026-12-19/registry-window")
raw = (folder / "summary.json").read_bytes()
assert sha256(raw).hexdigest() == "f8709d292f60778d66729ddc5bf83667f5e3069d37e07bd6dbb36b6ab1b640d3"
events = json.loads(raw)["events"]
images = {e["image"]: e["sha256"] for e in events if e["event"] == "frame"}
stored = list(folder.glob("*.png"))
assert len(images) == 56 and len(stored) == 18
assert all(sha256(p.read_bytes()).hexdigest() == images[p.name] for p in stored)
assert [e["version"] for e in events if e["event"] == "opened-selection"] == [1, 1, 2, 1]
assert events[-1]["event"] == "complete"
PY
```

This result covers a local numeric loopback service and virtual X11 display. Formal installed Release builds, physical hardware, public distribution, remote network deployment and long-running service recovery require separate evidence.
