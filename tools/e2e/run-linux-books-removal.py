#!/usr/bin/env python3
"""Check Books candidate changes and explicit removal on a private Linux desktop.

Spec: FTR-ECO-002, M1-SELECTION. Use a fresh Home with four ordinary text files.
"""
import json

from books_removal import exercise_removal, sources
from foundation_x11 import FoundationWindow, run_linux_check


def drive(options, env, *, host, cli, storage, read_file, **_):
    view = FoundationWindow(options, env, host, cli)
    originals = sources()
    storage.mkdir(parents=True, exist_ok=True)
    for name, data in originals.items():
        with (storage / name).open("xb") as handle:
            handle.write(data)

    try:
        exercise_removal(view, view.session, originals, lambda name: read_file(storage / name))
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_BOOKS_REMOVAL_PASS", len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 1080, 1080)
