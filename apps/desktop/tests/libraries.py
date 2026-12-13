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


SAND = bytes.fromhex("e7b386")
SAGE = bytes.fromhex("769488")


def fixtures(library):
    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    png = library / "scene.png"
    pixels = (b"\x00" + SAND * 180 + SAGE * 120) * 160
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


def wait_for(check, reason, *, timeout=15):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        result = check()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(reason)


def desktop_window(app):
    """Wait for this process to map its X window and paint the shell header."""
    def find():
        if app.poll() is not None:
            raise RuntimeError(f"desktop exited with {app.returncode}")
        return subprocess.run(
            ["xdotool", "search", "--all", "--onlyvisible", "--pid", str(app.pid),
             "--name", "^Cavetto$"], capture_output=True, text=True,
        ).stdout.strip()

    # Software GPU initialization can take longer than a normal app action.
    window = wait_for(find, "missing Cavetto window", timeout=60)
    subprocess.run(["xdotool", "windowfocus", window], check=True)

    def painted():
        # The mapped X window can still be blank. Sample just the Cavetto
        # heading, which has light lettering on a dark background in both skins.
        pixels = subprocess.check_output([
            "import", "-window", window, "-crop", "112x52+0+0", "+repage",
            "-depth", "8", "gray:-",
        ])
        return len(pixels) == 112 * 52 and max(pixels) - min(pixels) > 40

    wait_for(painted, "Cavetto shell header stayed blank", timeout=30)
    return window


def drive(binary, root):
    state = root / "state"
    library = root / "library"
    library.mkdir()
    original = fixtures(library)

    @contextmanager
    def launch(tab):
        with process([binary, state, library, tab]) as app:
            window = desktop_window(app)

            def click(x, y):
                subprocess.run(
                    ["xdotool", "mousemove", "--window", window, str(x), str(y), "click", "1"],
                    check=True,
                )
                time.sleep(0.3)

            if tab == "books":
                # Book import runs after the shell is mapped, including on
                # restart. Save note is in a fixed position, unlike the
                # excerpt button which moves when a highlight is restored.
                def book_controls():
                    pixels = subprocess.check_output([
                        "import", "-window", window, "-crop", "78x22+734+216",
                        "+repage", "-depth", "8", "gray:-",
                    ], timeout=5)
                    return len(pixels) == 78 * 22 and max(pixels) - min(pixels) > 80

                wait_for(book_controls, "book controls were not painted")

            yield click, window

    def snapshot(file):
        path = next(state.rglob(file), None)
        return json.loads(path.read_bytes()) if path else {}

    def type_text(text):
        subprocess.run(["xdotool", "type", "--delay", "35", text], check=True)

    def staged(source):
        return next((entry["content"] for entry in snapshot("board.json").get("items", [])
                     if entry["origin"] == source), None)

    with launch("images") as (click, window):
        def preview_at_bottom(color):
            # The fixture's right stripe moves to the bottom on rotation.
            # Export controls disappear while the new preview is rendering.
            pixel = subprocess.check_output([
                "import", "-window", window, "-crop", "1x1+820+640",
                "+repage", "-depth", "8", "rgb:-",
            ])
            return len(pixel) == 3 and all(abs(a - b) < 8 for a, b in zip(pixel, color))

        wait_for(lambda: preview_at_bottom(SAND), "missing original preview")
        click(525, 217)
        type_text("Shore")
        click(665, 217)  # ± Album
        click(500, 296)  # Rotate
        wait_for(lambda: snapshot("images.json").get("scene.png", {}).get("edits", {}).get("rotation") == 1,
                 "rotation was not recorded")
        assert snapshot("images.json")["scene.png"]["albums"] == ["Shore"]
        wait_for(lambda: preview_at_bottom(SAGE), "missing rotated preview")
        click(630, 172)  # Export PNG
        out = library / "scene-edited.png"
        wait_for(out.exists, "missing edited image")
        assert struct.unpack(">II", out.read_bytes()[16:24]) == (160, 300)
        assert (library / "scene.png").read_bytes() == original
        click(520, 172)  # Stage original
        item = wait_for(lambda: staged("images"), "file did not reach Board")
        assert item["File"]["relative"] == "scene.png"

    with launch("books") as (click, _):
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
        expected = {"at": 5, "bookmarks": [5], "highlights": [5], "notes": {"5": "Summit"}}
        wait_for(lambda: reading() == expected, "book annotations were not saved")

    # Restart without selecting any passage. Verify actual restored content at the destination.
    with launch("books") as (click, _):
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
            ["Xvfb", "-noreset", "-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "1450x1000x24"],
            stdout=subprocess.PIPE,
            text=True,
        ) as server:
            os.environ["DISPLAY"] = ":" + server.stdout.readline().strip()
            drive(Path(sys.argv[1]).resolve(), Path(root))
    print("GPUI image export, annotations, restart and delivery passed")
