"""XTEST against bundled cavetto, with synthetic data and a private X11 selection."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from manager_x11 import Screen, running
from project_sdk import require, sha256, until
from project_x11 import X11, desktop


def check(window, root, frames):
    env = window.env

    def save(name, path):
        digest = sha256(path)
        if frames:
            (frames / (digest + ".png")).write_bytes(path.read_bytes())
        print(name, digest)

    screen = Screen(root / "client.png", env, save)
    clip = ["xclip", "-selection", "clipboard"]
    marker = b"unchanged"
    sample = "Maple 花01".encode()
    missing = []

    def read():
        result = subprocess.run([*clip, "-out"], env=env, capture_output=True, timeout=5)
        if result.returncode:
            require(b"not available" in result.stderr, "xclip read failed")
            return None
        return result.stdout

    def offer(data):
        # A one-shot owner consumed here leaves no text for the next paste.
        once = ["-loops", "1"] if data is None else []
        subprocess.run([*clip, "-in", *once], env=env, input=data or marker, timeout=5,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
        if data is None:
            require(read() == marker, "one-shot owner missing")
        until(lambda: read() == data, "X11 selection", timeout=5)

    def see(*labels):
        screen.read(window, labels[0], conditions=labels, size=(1400, 1030))

    def static(page, x, y, right, expected):
        offer(marker)
        window.drag(x, y, right, y)
        window.key("ctrl+c")
        try:
            until(lambda: read() == expected, page, timeout=3)
        except TimeoutError:
            require(read() == marker, page + " copied unexpected data")
            missing.append(page)
        save(page + " drag+copy", window.screenshot(screen.path))
        print(page, "static", "unchanged" if page in missing else "copied")

    def field(page, *point):
        if point:
            window.click(*point)
        offer(sample)
        window.key("ctrl+v")
        see("Maple")

        def copy(expected, *keys):
            offer(marker)
            window.key(*keys, "ctrl+c")
            until(lambda: read() == expected, page + " copy", timeout=5)

        copy(sample, "ctrl+a")
        copy(sample[-2:], "End", "shift+Left", "shift+Left")
        offer(None)
        window.key("ctrl+v")
        see("Maple")
        require(read() is None, "unexpected X11 owner")
        copy(sample, "ctrl+a")
        print(page, "field: paste, full copy, partial copy, unavailable paste preserved text")
        window.key("BackSpace")

    window.resize(1400, 1030)
    see("Open Reader")
    window.click(240, 160)
    see("Amber river garden")
    static("Reader", 317, 285, 487, b"Amber river garden")
    see("Find text")
    window.click(928, 138)
    see("Close search")
    # Opening the inline search hands focus directly to its input.
    field("Reader")
    window.click(928, 138)
    see("Find text")
    window.click(1331, 218)
    see("Staging board", "Silver Harbor")
    window.click(42, 74)
    see("Amber river garden")
    window.click(202, 184)
    see("Blue spruce orchard")
    window.click(1331, 218)
    see("Staging board", "Copper Valley")
    static("Board", 385, 179, 544, b"Copper Valley")
    window.click(341, 183)
    see("Search collected titles")
    field("Board", 69, 225)
    window.click(162, 76)
    see("Filter by name", "Imports/Amber.txt")
    static("Files", 23, 360, 140, b"Imports/Amber.txt")
    field("Files", 68, 322)
    return missing


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cavetto", type=Path)
    parser.add_argument("--require-static", action="store_true")
    parser.add_argument("--frames", type=Path)
    args = parser.parse_args()
    if args.frames:
        args.frames.mkdir(mode=0o700)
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
        feed.write_text('<rss version="2.0"><channel><title>Local Only</title>'
                        '<item><title>Silver Harbor</title><description>Amber river garden</description></item>'
                        '<item><title>Copper Valley</title><description>Blue spruce orchard</description></item>'
                        '</channel></rss>')
        env = dict(PATH=os.environ["PATH"], LANG="C.UTF-8", OMP_THREAD_LIMIT="1", TMPDIR=temp,
                   XDG_STATE_HOME=str(root / "state"), LD_LIBRARY_PATH=os.getenv("LD_LIBRARY_PATH", ""))
        with desktop(root, env) as session:
            with running([exe, "--data-dir", profile, "--feed", feed], root, session) as app:
                window = X11(session, app.pid)
                missing = check(window, root, args.frames)
                window.close()
                require(app.wait(timeout=20) == 0, "unexpected host exit")
        if args.require_static and missing:
            raise SystemExit("Static text not copied: " + ", ".join(missing))


if __name__ == "__main__":
    main()
