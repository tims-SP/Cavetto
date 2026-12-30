"""Exercise visible text selection in the bundled Linux apps on a private X11 display."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image

from manager_x11 import Screen, running
from project_sdk import require, sha256, until
from project_x11 import X11, desktop


def exercise(window, screen):
    env = window.env
    clip = ["xclip", "-selection", "clipboard"]
    marker = b"external owner"

    def read():
        return subprocess.check_output([*clip, "-out"], env=env, timeout=5)

    def reset():
        subprocess.run([*clip, "-in"], input=marker, check=True, env=env, timeout=5,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        until(lambda: read() == marker, "external clipboard owner", timeout=5)

    def see(*labels):
        screen.read(window, labels[0], conditions=labels, size=(1400, 1030))

    def select(name, start, y, end, expected):
        # Wait for the selected row to repaint, not a caret or animation elsewhere.
        def row():
            with Image.open(window.screenshot(screen.path)) as frame:
                return frame.convert("RGB").crop((min(start, end), y - 4, max(start, end), y + 4)).tobytes()

        reset()
        before = row()
        window.drag(start, y, end, y)
        until(lambda: row() != before, name + " highlight", timeout=5)
        screen.save(name, screen.path)
        require(read() == marker, name + " changed the clipboard without Copy")
        window.key("ctrl+c")
        until(lambda: read() == expected, name + " exact selection", timeout=5)
        print(name, "copied", len(expected), "bytes")

    def cleared(name):
        reset()
        window.key("ctrl+c")
        screen.save(name, window.screenshot(screen.path))
        require(read() == marker, name + " copied a stale selection")

    window.resize(1400, 1030)
    see("Open Reader")
    window.click(240, 160)
    see("Amber river garden")
    select("Reader title", 389, 176, 520, b"Harbor")
    select("Reader reverse selection", 415, 285, 378, b"river")
    window.click(202, 184)
    see("Blue spruce orchard")
    cleared("Reader changed article")
    window.click(60, 184)
    see("Amber river garden")
    window.click(273, 184)
    see("Search article titles", "Copper Valley")
    window.active()
    window.command("mousemove", "--window", window.wid, 120, 325, "click", "--repeat", 4, 5)
    see("Winter Lake", "Amber river garden")
    window.click(273, 184)
    see("Titles", "Amber river garden")

    window.click(1331, 218)
    see("Staging board", "Silver Harbor")
    window.click(42, 74)
    see("Amber river garden")
    window.click(202, 184)
    see("Blue spruce orchard")
    window.click(1331, 218)
    see("Staging board", "Copper Valley")
    select("Board title", 476, 179, 600, b"Valley")
    window.click(242, 184)
    see("Staging board", "Silver Harbor")
    cleared("Board changed item")

    window.click(162, 76)
    see("Filter by name", "Imports/Amber.txt")
    select("Files basename", 76, 360, 165, b"Amber.txt")
    window.click(60, 322)
    window.type("Cedar")
    see("Imports/Cedar.txt", "Clear")
    cleared("Files filtered list")
    select("Files filtered basename", 76, 399, 165, b"Cedar.txt")
    window.click(60, 322)
    window.key("ctrl+a")
    window.type("Missing")
    see("No matches")
    cleared("Files no results")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cavetto", type=Path)
    parser.add_argument("--frames", type=Path)
    args = parser.parse_args()
    if args.frames:
        args.frames.mkdir(mode=0o700)

    def save(name, path):
        digest = sha256(path)
        if args.frames:
            (args.frames / (digest + ".png")).write_bytes(path.read_bytes())
        print(name, digest)

    exe = args.cavetto.resolve(strict=True)
    print("cavetto", sha256(exe))
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        profile = root / "profile"
        imports = profile / "apps/foundation/Imports"
        imports.mkdir(parents=True)
        for name in ("Amber.txt", "Cedar.txt"):
            (imports / name).write_text("Green grass")
        feed = root / "feed.xml"
        items = [("Silver Harbor", "Amber river garden"), ("Copper Valley", "Blue spruce orchard"),
                 ("Pine Hill", "One"), ("Forest Park", "Two"), ("Rocky Trail", "Three"), ("Winter Lake", "Four")]
        feed.write_text('<rss version="2.0"><channel><title>Local Only</title>' + "".join(
            f"<item><title>{title}</title><description>{body}</description></item>" for title, body in items
        ) + "</channel></rss>")
        env = dict(PATH=os.environ["PATH"], LANG="C.UTF-8", OMP_THREAD_LIMIT="1", TMPDIR=temp,
                   XDG_STATE_HOME=str(root / "state"), LD_LIBRARY_PATH=os.getenv("LD_LIBRARY_PATH", ""))
        with desktop(root, env) as session:
            with running([exe, "--data-dir", profile, "--feed", feed], root, session) as app:
                window = X11(session, app.pid)
                exercise(window, Screen(root / "client.png", session, save))
                window.close()
                require(app.wait(timeout=20) == 0, "unexpected host exit")


if __name__ == "__main__":
    main()
