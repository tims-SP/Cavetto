"""Exercise Home with real GPUI pointer input in an isolated Linux display."""

from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from libraries import process, wait_for


def drive(binary, root):
    state = root / "state"
    library = root / "library"
    library.mkdir()
    (library / "estuary.txt").write_text("Private text")
    portable = library / "dashboard.home.json"

    def active():
        last = next(state.glob("desktop/*/last.json"), None)
        return last and json.loads(last.read_bytes())

    @contextmanager
    def launch():
        with process([binary, state, library, "home"]) as app:
            def window_id():
                if app.poll() is not None:
                    raise RuntimeError(f"desktop exited with {app.returncode}")
                return subprocess.run(
                    ["xdotool", "search", "--onlyvisible", "--name", "^Cavetto$"],
                    capture_output=True, text=True,
                ).stdout.strip()

            window = wait_for(window_id, "missing Cavetto window")
            subprocess.run(["xdotool", "windowfocus", window], check=True)

            def click(x, y):
                subprocess.run(
                    ["xdotool", "mousemove", "--window", window, str(x), str(y), "click", "1"],
                    check=True,
                )
                time.sleep(0.35)

            def badge(expected, y=172, x=305):
                # Only sample the small fixed header rectangle. Test data and
                # screenshots never enter the Shell inspection interface.
                pixels = subprocess.check_output([
                    "import", "-window", window, "-crop", f"40x30+{x}+{y}",
                    "+repage", "-depth", "8", "rgb:-",
                ])
                assert len(pixels) == 40 * 30 * 3
                count = pixels.count(bytes.fromhex("314939"))
                assert (count > 100) == expected, (x, y, expected, count)

            time.sleep(1.2)
            yield click, badge
            assert app.poll() is None

    with launch() as (click, badge):
        assert active() == "home"
        badge(False)
        click(343, 393)  # Share files count
        badge(True)
        click(343, 393)
        badge(False)
        click(827, 393)  # Share RSS count
        badge(True, x=815)
        click(827, 393)
        badge(False, x=815)
        click(343, 393)
        click(255, 393)  # Open files
        wait_for(lambda: active() == "files", "file provider did not open")
        click(910, 32)  # Close provider and return Home
        subprocess.run(["xdotool", "key", "ctrl+0"], check=True)
        wait_for(lambda: active() == "home", "Home did not resume")
        time.sleep(0.4)
        badge(False)
        click(343, 393)
        badge(True)
        click(330, 96)  # Edit
        click(538, 225)  # Duplicate first
        click(939, 225)  # Hide second
        click(398, 225)  # Widen first
        click(624, 94)  # Preview
        badge(False)
        click(338, 725)  # Only the preview copy is granted
        badge(True, y=507)
        assert not list(state.rglob("home.json"))
        click(350, 96)  # Save
        badge(True)
        badge(False, y=507)
        saved = wait_for(lambda: next(state.glob("desktop/home-sidebar/*/home.json"), None),
                         "layout missing")
        layout = json.loads(saved.read_bytes())
        assert set(layout) == {"version", "next_id", "placements"}
        assert layout["version"] == 1 and layout["next_id"] == 4
        placements = layout["placements"]
        assert all(set(p) == {"id", "provider", "contract", "size", "hidden"} for p in placements)
        assert [(p["provider"], p["size"], p["hidden"], p["id"]) for p in placements] == [
            ("Files", "Wide", False, 1), ("News", "Standard", True, 2),
            ("Files", "Standard", False, 3),
        ]
        click(827, 96)  # Export
        assert json.loads(portable.read_bytes()) == layout
        portable.write_text(json.dumps({**layout, "version": 999}))
        click(754, 96)  # Invalid import leaves live mount unchanged
        badge(True)
        portable.write_text(json.dumps(layout))
        click(754, 96)  # Valid import starts fresh even with identical IDs
        badge(False)
        click(350, 96)
        badge(False)
        click(343, 453)
        badge(True)
    with launch() as (click, badge):
        badge(False)
        click(343, 728)  # Restored second copy grants independently
        badge(False)
        badge(True, y=507)
        click(330, 96)
        click(540, 95)  # Defaults
        click(624, 94)
        click(350, 96)
        assert len(json.loads(saved.read_bytes())["placements"]) == 2
        assert json.loads(saved.with_name("home.previous.json").read_bytes()) == layout
        click(442, 96)  # Preview previous and discard
        click(541, 96)
        assert len(json.loads(saved.read_bytes())["placements"]) == 2

    # A corrupt provider leaves a removable placeholder. The Files panel
    # remains usable, and an explicit Open app retries once the provider heals.
    subscriptions = next(state.rglob("subscriptions.json"))
    cache = subscriptions.read_bytes()
    subscriptions.write_text("{")
    with launch() as (click, badge):
        click(343, 393)
        badge(True)
        click(827, 393)
        badge(False, x=815)
        subscriptions.write_bytes(cache)
        click(757, 262)
        wait_for(lambda: active() == "feeds", "provider recovery failed")
        subprocess.run(["xdotool", "key", "ctrl+0"], check=True)
        wait_for(lambda: active() == "home", "could not return to recovered panel")
        time.sleep(0.4)
        click(827, 393)
        badge(True, x=815)
        click(442, 96)  # Apply previous
        click(350, 96)
        assert json.loads(saved.read_bytes()) == layout
        click(442, 96)  # Swap back
        click(350, 96)
        assert len(json.loads(saved.read_bytes())["placements"]) == 2

    saved.write_text("{")
    portable.unlink()
    with launch() as (click, _):
        click(827, 96)
        assert json.loads(portable.read_bytes()) == layout  # Recovered previous


if __name__ == "__main__":
    os.environ.pop("WAYLAND_DISPLAY", None)
    with tempfile.TemporaryDirectory() as root:
        os.environ["XDG_RUNTIME_DIR"] = root
        with process(
            ["Xvfb", "-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "1280x900x24"],
            stdout=subprocess.PIPE, text=True,
        ) as server:
            os.environ["DISPLAY"] = ":" + server.stdout.readline().strip()
            drive(Path(sys.argv[1]).resolve(), Path(root))
    print("GPUI Home editing, provider lifecycle, count consent and recovery passed")
