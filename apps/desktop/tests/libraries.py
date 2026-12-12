"""Drive the actual GPUI desktop on an isolated X server via xdotool."""

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
import zlib


def fixtures(library):
    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    png = library / "scene.png"
    pixels = (b"\x00" + bytes.fromhex("e7b386") * 180 + bytes.fromhex("769488") * 120) * 160
    png.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", 300, 160, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(pixels))
        + chunk(b"IEND", b"")
    )
    (library / "trail.md").write_text(
        "# The north trail\n\nWe followed the river upstream.\n\n"
        "The morning mist rose above the water.\n\n"
        "A heron watched from the bank.\n\n"
        "## Mountain pass\n\nThe view stretched to the coast.\n",
        encoding="utf-8",
    )
    return png.read_bytes()


@contextmanager
def process(args, **kwargs):
    child = subprocess.Popen(args, **kwargs)
    try:
        yield child
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()


def wait_for(check, reason):
    until = time.monotonic() + 15
    while time.monotonic() < until:
        result = check()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(reason)


def drive(binary, root):
    state = root / "state"
    library = root / "library"
    library.mkdir()
    original = fixtures(library)

    @contextmanager
    def launch(tab):
        with process([binary, state, library, tab]) as app:
            def visible_window():
                if app.poll() is not None:
                    raise RuntimeError(f"desktop exited with {app.returncode}")
                return subprocess.run(
                    ["xdotool", "search", "--onlyvisible", "--name", "Cavetto"],
                    capture_output=True,
                    text=True,
                ).stdout.strip()

            window = wait_for(visible_window, "missing Cavetto window")
            subprocess.run(["xdotool", "windowfocus", window], check=True)

            def click(x, y):
                subprocess.run(
                    ["xdotool", "mousemove", "--window", window, str(x), str(y), "click", "1"],
                    check=True,
                )
                time.sleep(0.3)

            time.sleep(1.2)
            yield click

    def snapshot(file):
        path = next(state.rglob(file), None)
        return json.loads(path.read_bytes()) if path else {}

    def type_text(text):
        subprocess.run(["xdotool", "type", "--delay", "35", text], check=True)

    def staged(source):
        return next((entry["content"] for entry in snapshot("board.json").get("items", [])
                     if entry["origin"] == source), None)

    with launch("images") as click:
        click(525, 217)
        type_text("Shore")
        click(665, 217)  # ± Album
        click(500, 296)  # Rotate
        wait_for(lambda: snapshot("images.json").get("scene.png", {}).get("edits", {}).get("rotation") == 1,
                 "rotation was not recorded")
        assert snapshot("images.json")["scene.png"]["albums"] == ["Shore"]
        click(630, 172)  # Export PNG
        out = library / "scene-edited.png"
        wait_for(out.exists, "missing edited image")
        assert struct.unpack(">II", out.read_bytes()[16:24]) == (160, 300)
        assert (library / "scene.png").read_bytes() == original
        click(520, 172)  # Stage original
        item = wait_for(lambda: staged("images"), "file did not reach Board")
        assert item["File"]["relative"] == "scene.png"

    with launch("books") as click:
        click(893, 139)
        type_text("coast")
        subprocess.run(["xdotool", "key", "Return"], check=True)

        def reading():
            return next(iter(snapshot("shelf.json").get("readings", {}).values()), {})

        wait_for(lambda: reading().get("at") == 5, "search did not select the matching passage")
        click(490, 184)  # Bookmark
        click(580, 184)  # Highlight
        click(522, 230)
        type_text("Summit")
        click(774, 226)  # Save note
        assert reading() == {"at": 5, "bookmarks": [5], "highlights": [5], "notes": {"5": "Summit"}}

    # Restart without selecting any passage. Verify actual restored content at the destination.
    with launch("books") as click:
        click(695, 186)  # Stage excerpt
        item = wait_for(lambda: staged("books"), "excerpt did not reach Board")
        assert item["Excerpt"] == {
            "text": "The view stretched to the coast.",
            "title": "trail.md",
            "chapter": "Mountain pass",
            "passage": 6,
            "revision": hashlib.sha256((library / "trail.md").read_bytes()).hexdigest(),
        }


if __name__ == "__main__":
    os.environ.pop("WAYLAND_DISPLAY", None)
    with tempfile.TemporaryDirectory() as root:
        with process(
            ["Xvfb", "-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "1450x1000x24"],
            stdout=subprocess.PIPE,
            text=True,
        ) as server:
            os.environ["DISPLAY"] = ":" + server.stdout.readline().strip()
            drive(Path(sys.argv[1]).resolve(), Path(root))
    print("GPUI image export, annotations, restart and delivery passed")
