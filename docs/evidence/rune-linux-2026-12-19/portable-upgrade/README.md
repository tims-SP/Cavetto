# Linux portable installation and upgrade

On 2026-12-20 UTC, an ordinary account on Debian 13 x86-64 ran two different Linux debug desktops with symbols stripped. A disposable home on tmpfs contained the installation and profile. GIO opened each installed menu entry under Xvfb and xfwm4 with CPU rendering. XTEST delivered the clicks. The [run report](summary.json) identifies the two packaged executables, installer scripts and checksum lists, nine PNGs with click points, three clean exits and eight version checks.

1. The first desktop saved a welcome article through Reader, Board and Documents.
2. The installer refused a 4,096-byte copy of the new binary against the original manifest. The driver then killed its own installer with SIGKILL after 2,949,120 of 167,775,472 bytes. Both attempts left the old executable and article selected. A retry cleaned the interrupted copy and installed the new build.
3. The new manager detected a missing menu link. Repair restored it. Replacing the link with an unrelated file caused repair to refuse and preserve that file. After the test removed the replacement and the generated desktop entry, repair restored both missing entries without changing the rollback choice.
4. [The repaired desktop](repaired-saved.png) and [the rolled-back desktop](rolled-back-saved.png) showed the article in Files. Selecting the newer build again, uninstalling, reinstalling and uninstalling once more preserved the 193-byte export. The driver checked its content and digest on disk throughout.

[First-install probes](first-install-probes.json) record separate disposable users. Before the fix, removing the menu shortcut still returned status 0, losing the generated desktop file blocked a reinstall, and an interrupted first copy left one untracked directory after removal. Installing again failed. With the fix, the missing entry produced a diagnostic, repair restored it, and retrying after a real SIGKILL during first installation allowed complete removal and a clean reinstall. Those probes used a pre-existing test note in a path containing spaces and Chinese characters. They checked file preservation without opening a window. Exit codes for intentionally rejected operations are included. The JSON omits diagnostics containing local paths and repeated version identifiers.

## Repeat

Use the prerequisites in the [Linux installation guide](../../../../README.md#install-cavetto-on-linux) and two trusted, extracted, distinct builds. The current installer in this run came from `bb1c94f`. The source input hashes before stripping are in the probe results. Run these commands from the checkout, using a fresh result directory.

```sh
python3 -m unittest tools.tests.test_linux_desktop tools.tests.test_linux_desktop_packages tools.tests.test_linux_manager -v
python3 tools/e2e/run-portable-upgrade.py --previous "$PREVIOUS_DIR" \
  --current "$CURRENT_DIR" --out target/reports/portable-upgrade
```

The targeted test run passed 58 cases, including controlled process exits during activation and rollback. The separate window driver required an observed partial copy before accepting a SIGKILL. These tests cover process interruption and installed behavior. Power loss, a physical GPU, a system-wide package manager, distribution signing and a formal Release upgrade remain separate checks.
