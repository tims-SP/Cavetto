"""Drive the Linux shell as a user and observe only the opt-in structural cache.

Run python3 -B apps/desktop/tests/inspect_desktop.py target/debug/cavetto-desktop
after building cavetto-desktop. Needs Xvfb and xdotool.
"""

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from uuid import UUID

from libraries import process, wait_for


FLAG = "CAVETTO_DESKTOP_INSPECT"


def test_shell(binary, root):
    state = root / "state"
    library = root / "PRIVATE-library"
    library.mkdir()
    (library / "PRIVATE-file.txt").write_text("PRIVATE-body")
    key = hashlib.sha256(os.fsencode(library.resolve())).hexdigest()
    folder = state / "desktop" / key
    path = folder / "inspect.json"

    @contextmanager
    def open_shell(mode=None):
        env = os.environ.copy()
        env.pop(FLAG, None)
        if mode is not None:
            env[FLAG] = mode
        env.update(CAVETTO_WEBDAV_URL="https://example.invalid/PRIVATE-folder/",
                   CAVETTO_WEBDAV_USER="PRIVATE-account",
                   CAVETTO_WEBDAV_PASSWORD="PRIVATE-password")
        with process([binary, state, library, "files"], env=env) as app:
            def visible_window():
                if app.poll() is not None:
                    raise RuntimeError(f"Shell exited with {app.returncode}")
                return subprocess.run(
                    ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid),
                     "--name", "^Cavetto$"], capture_output=True, text=True,
                ).stdout.strip()

            window = wait_for(visible_window, "missing Cavetto window")
            subprocess.run(["xdotool", "windowfocus", window], check=True)

            def click(x, y, count=1):
                subprocess.run([
                    "xdotool", "mousemove", "--window", window, str(x), str(y),
                    "click", "--repeat", str(count), "--delay", "100", "1",
                ], check=True)
                time.sleep(0.2)

            def read(active, layout="sidebar", pinned=False):
                def check():
                    if not path.exists():
                        return
                    raw = path.read_bytes()
                    assert b"PRIVATE-" not in raw and os.fsencode(root) not in raw
                    report = json.loads(raw)
                    assert set(report) == {
                        "schema", "process_id", "revision", "committed",
                        "pending", "active_app", "applications",
                    }
                    assert report["schema"] == "cavetto.desktop.inspect/1"
                    if report["process_id"] != app.pid or report["pending"] is not None:
                        return
                    committed = report["committed"]
                    assert set(committed) == {"skin", "app_id", "generation_id"}
                    if committed["app_id"] != layout or report["active_app"] != active:
                        return
                    assert committed["skin"] == ("Rows" if layout == "tabs" else "Columns")
                    if layout is None:
                        assert committed["generation_id"] is None
                    else:
                        UUID(committed["generation_id"])
                    apps = {row["app_id"]: row for row in report["applications"]}
                    assert len(apps) == len(report["applications"])
                    assert set(apps) <= {"feeds", "files", "board", "books", "images", "video", "home"}
                    for row in apps.values():
                        assert set(row) == {"app_id", "generation_id", "view_id", "mount", "visible"}
                        UUID(row["generation_id"])
                        assert row["visible"] == (row["mount"] is not None)
                    assert apps[active]["mount"] == "primary"
                    assert apps[active]["view_id"] is not None
                    expected = {active}
                    if pinned:
                        expected.add("board")
                    if {k for k, v in apps.items() if v["visible"]} != expected:
                        return
                    if pinned:
                        assert apps["board"]["mount"] == "pinned_board"
                    return report["revision"], apps

                return wait_for(check, f"missing {active} with layout={layout} pinned={pinned}")

            wait_for(lambda: (folder / "last.json").exists(), "no shell state")
            time.sleep(0.7)
            yield click, read

    # No writer, even for plausible noncanonical truthy values.
    for mode in [None, "true"]:
        with open_shell(mode) as (click, _):
            click(80, 134)
            wait_for(lambda: json.loads((folder / "last.json").read_bytes()) == "board",
                     "board did not open")
            assert not path.exists()

    with open_shell("1") as (click, read):
        revision, apps = read("files")
        assert path.stat().st_mode & 0o077 == 0
        assert state.stat().st_mode & 0o077 == 0
        original = apps["files"]
        modified = path.stat().st_mtime_ns
        click(325, 226, 2)  # Preview private text.
        click(80, 176)  # Render the same shell structure again.
        assert read("files")[0] == revision
        assert path.stat().st_mtime_ns == modified

        click(1006, 30)
        split_revision, split = read("files", pinned=True)
        assert split_revision > revision and split["files"] == original
        click(1000, 30)
        _, hidden = read("files")
        assert hidden["board"]["view_id"] == split["board"]["view_id"]
        assert hidden["board"]["mount"] is None
        click(80, 134)
        _, board = read("board")
        assert not board["files"]["visible"]
        assert board["board"]["generation_id"] == split["board"]["generation_id"]
        click(80, 176)
        assert read("files")[1]["files"] == original

        click(910, 31)  # Close the active app.
        _, closed = read("board")
        assert "files" not in closed
        click(80, 176)
        _, reopened = read("files")
        assert reopened["files"]["generation_id"] != original["generation_id"]
        assert reopened["files"]["view_id"] != original["view_id"]
        click(1084, 32)
        _, tabs = read("files", "tabs")
        assert tabs["files"] == reopened["files"]

    with open_shell("1") as (click, read):
        _, restored = read("files", "tabs")
        assert restored["files"]["generation_id"] != tabs["files"]["generation_id"]
        click(1158, 31)
        read("files", None)

        def key(chord):
            subprocess.run(["xdotool", "key", "--clearmodifiers", chord], check=True)
            time.sleep(0.25)

        key("ctrl+1")
        read("feeds", None)
        key("Tab")
        key("Escape")
        key("ctrl+b")
        read("feeds", None, pinned=True)
        key("ctrl+l")
        read("feeds", "tabs", pinned=True)
        key("alt+Left")
        read("files", "tabs", pinned=True)
        key("ctrl+shift+r")
        read("files", None)
        key("ctrl+0")
        _, home = read("home", None)
        key("ctrl+l")
        _, replacement = read("home", "tabs")
        assert replacement["home"]["generation_id"] != home["home"]["generation_id"]
        assert replacement["files"]["generation_id"] == home["files"]["generation_id"]
        key("alt+Left")
        read("files", "tabs")

    # Disabled launches do not publish or edit an earlier process's last cache.
    previous = path.read_bytes()
    with open_shell() as (click, _):
        click(80, 134)
        assert path.read_bytes() == previous


if __name__ == "__main__":
    os.environ.pop("WAYLAND_DISPLAY", None)
    with tempfile.TemporaryDirectory() as work, process(
        ["Xvfb", "-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "1280x900x24"],
        stdout=subprocess.PIPE, text=True,
    ) as server:
        display = server.stdout.readline().strip()
        if not display.isdigit():
            raise RuntimeError("missing private X display")
        os.environ["DISPLAY"] = f":{display}"
        os.environ["XDG_RUNTIME_DIR"] = work
        test_shell(Path(sys.argv[1]).resolve(), Path(work))
    print("GPUI opt-in shell inspection, privacy, mounts, skin and generation checks passed")
