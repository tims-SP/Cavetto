# Managing signed applications on an installed Linux release

On 2026-12-20 UTC the standard and compact checks ran against the same per-user installation of `Cavetto-0.1.0-linux-x86_64.tar.gz` on Debian 13 x86-64. Both ran the installed executable outside the source tree. The installation came from the 0115 build, before controlled registry browsing and one-file picker permissions were added to the desktop.

| Input | Identifier |
| --- | --- |
| Portable archive SHA-256 | `4868eb6f3435ae2c3f43cc16a96a78354987e54aea1447ee1b32a4ed0020a6fb` |
| Installed executable SHA-256 | `25878af665347750618fcccbafb92c4cf97494de0d9a8df02e0d633426ce1abf` |
| Installed executable GNU Build ID | `63d040e42d4a8c1843ef62d4a816628ba1595933` |
| Debug developer CLI SHA-256 | `a33ebb3ec664920e989e0b4ef0299ad748a5bffcca59869fa13e85aaa6cf586b` |
| Packed SDK SHA-256 | `79599cecf39a32e02b0698debcc91fc2f0a4f1a1685dddd2e07f5ab0d17c3655` |

The [test driver](../../../../tools/e2e/run-linux-manager.py) used a fresh publisher, signed note-taking app, user profile and independent Xvfb session with xfwm4 for each check. The CLI created the external project and packages, verified signatures and read installation status. XTEST operated the installed desktop and its application windows. The [desktop environment](../../../../tools/e2e/project_x11.py) excluded developer paths, library overrides, control credentials and renderer overrides. Verification included every digit of each displayed publisher fingerprint before trust. The displayed notes are temporary test inputs. No private keys, absolute login paths or chooser images are included.

## Standard window

The [original report](standard/summary.json) records 53 clicks, 12 GTK portal selections or dismissals, four trust decisions and five launches.

1. From [Apps](standard/apps.png) the user opened Manage packages. [Dismissing the picker](standard/cancelled.png) left installation unavailable. This build displays a misleading portal error on Escape. Retrying worked. The [registry record](../registry-window/README.md) describes the subsequent GTK diagnosis and fix.
2. An [unrelated key](standard/wrong-key-rejected.png) and a [damaged package](standard/broken-copy-rejected.png) were both rejected. The original package passed [review](standard/install-review.png). The user also resized the review to 320 × 568 and back, checked the wrapped fingerprint and scrolled to the trust controls.
3. The user installed version 1 and [saved maple syrup](standard/first-saved.png). After [reviewing version 2](standard/update-review.png), the user [reopened the note](standard/updated-opened.png), [saved ginger tea](standard/updated-saved.png) and [rolled back](standard/rollback-result.png). [Version 1 retained the later edit](standard/rolled-back-opened.png).
4. The user [disabled](standard/disabled-result.png) and [enabled](standard/enabled-result.png) the app, [cancelled an uninstall](standard/keep-cancelled.png), then uninstalled with data retained. A [version 2 reinstall](standard/retained-opened.png) recovered the edit. After [deleting private data](standard/delete-result.png) the next [reinstall opened empty](standard/empty-opened.png). [Cleanup](standard/cleanup-result.png) left no selected package or retained private data.

## Compact window

The [separate report](compact/summary.json) records 17 clicks and two clean desktop exits. The driver preselected the package and key through `--install` and `--publisher-key` in each process. It resized the manager to 320 × 568, [verified the selection](compact/initial-preselected.png), checked the [wrapped fingerprint](compact/initial-review.png) and [scrolled to the install action](compact/initial-actions.png).

The first process [saved a note](compact/initial-application-saved.png), [uninstalled with data kept](compact/initial-keep.png), opened the [deletion warning](compact/initial-purge-confirm.png), [cancelled](compact/initial-purge-cancel.png) and [confirmed deletion on retry](compact/initial-purged.png). A second process [reviewed the same package](compact/reinstall-review.png), opened a [fresh, empty note](compact/reinstall-application-opened.png) and [removed the app and its data](compact/reinstall-purged.png).

## Repeat and verify

Follow the [manager prerequisites](../../../specs/devtools-and-ci-runbook.md) with a per-user portable installation, executable temporary directory, unpacked CLI and matching SDK. The recorded runs used a populated npm cache. Each output directory must be new.

```sh
for mode in standard compact
do
    set --
    if [ "$mode" = compact ]; then set -- --compact; fi
    python3 tools/e2e/run-linux-manager.py --offline "$@" \
        --desktop "$HOME/.local/bin/cavetto" --dev-home "$CAVETTO_DEV_HOME" \
        --sdk "$SDK_TARBALL" --portal-prefix "${PORTAL_PREFIX:-/usr}" \
        --out "target/reports/release-manager-$mode" || exit 1
done
```

All 93 frame hashes were checked before selecting these 29 images. From the repository root, verify the original reports and the retained images with this command.

```sh
python3 - <<'PY'
import json
from hashlib import sha256
from pathlib import Path
root = Path("docs/evidence/rune-linux-2026-12-19/release-manager")
for mode, expected, total, included, versions in [
    ("standard", "fd2c8a57d65b6befa028ddf7f14ea22fe715547d3486a52f78ef106ca6b42aca", 66, 18, [1, 2, 1, 2, 2]),
    ("compact", "8f4968db25171cff097770a79bc43a0b912c21963baf9eca447b826362f044de", 27, 11, [1, 1]),
]:
    folder = root / mode
    report = (folder / "summary.json").read_bytes()
    assert sha256(report).hexdigest() == expected
    data = json.loads(report)
    assert data["desktop_sha256"] == "25878af665347750618fcccbafb92c4cf97494de0d9a8df02e0d633426ce1abf"
    events = data["events"]
    hashes = {e["image"]: e["sha256"] for e in events if e["event"] == "frame"}
    stored = list(folder.glob("*.png"))
    assert len(hashes) == total and len(stored) == included
    assert all(sha256(p.read_bytes()).hexdigest() == hashes[p.name] for p in stored)
    assert [e["version"] for e in events if e["event"] == "opened-selection"] == versions
    result = events[-1]
    assert result["event"] == "complete" and result["desktop_exit"] == 0
    assert result["app_removed"] and result["private_data_removed"]
PY
```

The results cover a virtual X11 display, a release desktop and test-signed applications built with a debug CLI. They leave physical displays, production credentials, other operating systems and newer desktop revisions for separate verification.
