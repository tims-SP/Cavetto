#!/usr/bin/env python3
"""Exercise the packaged signed workspace in the Rust test's disposable profile."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

from PIL import Image

from foundation_exports import WELCOME_EXPORT
from manager_x11 import button_text, has_phrase, words
from project_sdk import require, sha256, until
from project_x11 import X11, desktop, desktop_env, ocr

# 960 x 680 client at 1x. Every click requires the named control in its
# own visible region. In particular, never click the first Save receiver.
STEPS = (
    ("Apps", (326, 9, 423, 47)),
    ("Choose org.example.archive", (374, 230, 585, 260)),
    ("Review org.example.archive", (739, 326, 926, 357)),
    ("Allow saving", (119, 434, 221, 470)),
    ("Review access", (818, 274, 926, 308)),
    ("Allow sharing", (118, 382, 230, 420)),
    ("Home", (218, 8, 318, 48)),
    ("Reader", (65, 158, 173, 194)),
    ("Add to board", (844, 251, 941, 282)),
    ("Save as", (424, 205, 509, 243)),
    ("Documents", (32, 230, 130, 269)),
    ("Show receipt", (156, 195, 253, 225)),
    ("Activity", (431, 8, 530, 48)),
)
OPEN_FILES = ("Open Files", (34, 218, 126, 257))


def observe(window, path, *, button=None, phrases=()):
    previous = None

    def painted():
        nonlocal previous
        window.active()
        window.screenshot(path)
        with Image.open(path) as source:
            image = source.convert("RGB")
        require(image.size == (960, 680), "Unexpected desktop dimensions")
        pixels = image.tobytes()
        if pixels == previous:
            return False
        previous = pixels
        if button:
            label, area = button
            if words(ocr(button_text(image, area), window.env, 7)) != words(label):
                return False
        if phrases:
            text = ocr(image, window.env)
            if not all(has_phrase(text, phrase) for phrase in phrases):
                return False
        return True

    until(painted, path.stem, timeout=25)
    if button:
        left, top, right, bottom = button[1]
        window.click((left + right) // 2, (top + bottom) // 2)


def persistence(profile):
    tasks = profile / "system/tasks"
    rows = list(tasks.glob("*.json"))
    require(len(rows) == 1, "Expected exactly one registered task")
    row = json.loads(rows[0].read_bytes())
    require(row["caller"]["app"] == "staging-board" and row["provider"]["app"] == "org.example.archive",
            "The save went to the wrong receiver")
    commit = rows[0].with_suffix(".committed")
    index = profile / "system/presentation/registered-save.json"
    require(commit.is_file() and index.is_file(), "Missing commitment or registered checkpoint")
    require(json.loads(index.read_bytes())["task"] == rows[0].stem, "Checkpoint belongs to another task")
    home = profile / "apps/foundation"
    copy = home / "Documents" / f"article-{WELCOME_EXPORT[1][:16]}.txt"
    files = {p for p in home.rglob("*") if p.is_file()}
    require(files == {home / ".save.lock", copy} and all(not p.is_symlink() for p in files),
            "Expected the writer lock and one published copy in Documents")
    paths = (rows[0], commit, index, copy)
    return copy, [(p.name, sha256(p), p.stat().st_mtime_ns) for p in paths]


def run(client, root, mode, work, session):
    profile = root / "profile"
    policy = root / "policy.json"
    require(not list((profile / "system/tasks").glob("*.json")), "Requires a fresh test profile")
    env = dict(desktop_env(session), RUNE_CPU_FIRST="only", VK_DRIVER_FILES="/dev/null")
    command = [client, "--trusted-save-mounts", policy, "--data-dir", profile]

    def launch(arguments):
        return subprocess.Popen(arguments, cwd=work, env=env, stdin=subprocess.DEVNULL,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)

    owner = launch([*command, "--recover-after-crash"])

    def owned_child():
        require(owner.poll() is None, "Manager exited before the test window opened")
        family = Path(f"/proc/{owner.pid}/task/{owner.pid}/children")
        for value in family.read_text().split():
            try:
                if os.path.samefile(f"/proc/{value}/exe", client):
                    return int(value)
            except (FileNotFoundError, ProcessLookupError):
                continue
        return None

    try:
        pid = until(owned_child, "managed child", timeout=15)
        window = X11(session, pid)
        for index, button in enumerate(STEPS):
            observe(window, work / f"input-{index:02d}.png", button=button)
        observe(window, work / "result.png", phrases=("Saved 193 bytes", "No other entries to show"))
        copy, before = persistence(profile)
        require((copy.stat().st_size, sha256(copy)) == WELCOME_EXPORT, "Unexpected article content")
        if mode == "closed":
            window.close()
            require(owner.wait(timeout=20) == 0, "Normal close relaunched or failed")
            owner = launch(command)
        else:
            if mode == "changed":
                # Change one byte in the test's own published copy. Keep the
                # length and timestamp to require content verification.
                stat = copy.stat()
                copy.write_bytes(b"!" + copy.read_bytes()[1:])
                os.utime(copy, ns=(stat.st_atime_ns, stat.st_mtime_ns))
                require(sha256(copy) != WELCOME_EXPORT[1], "The test edit did not take effect")
                _, before = persistence(profile)
            require(pid == owned_child(), "Managed process changed before interruption")
            os.kill(pid, signal.SIGKILL)
        reopened = X11(session, owner.pid)
        observe(reopened, work / "home.png", button=STEPS[-1],
                phrases=("Check Activity for the latest result", "Save a story for later"))
        known = mode == "verified"
        observe(reopened, work / "activity.png", button=OPEN_FILES,
                phrases=("Saved 193 bytes" if known else "Check the destination before retrying",))
        observe(reopened, work / "files.png",
                phrases=("Verified 193 bytes" if known else "Save unconfirmed",))
        reopened.close()
        require(owner.wait(timeout=20) == 0, "Replacement workspace did not close cleanly")
        require(persistence(profile)[1] == before, "Reopen changed the task, commitment, cursors or file")
        outcome = "verified" if known else "unconfirmed"
        print(f"PASS {mode}, selected receiver, Activity and Files {outcome}, one unchanged task and copy")
    finally:
        if owner.poll() is None:
            os.killpg(owner.pid, signal.SIGKILL)
            owner.wait(timeout=10)


if __name__ == "__main__":
    binary, fixture, case = sys.argv[1:]
    require(case in ("verified", "changed", "closed"), "Unknown interruption test")
    with tempfile.TemporaryDirectory() as directory:
        scratch = Path(directory)
        with desktop(scratch, dict(os.environ, OMP_THREAD_LIMIT="1")) as isolated:
            run(Path(binary).resolve(), Path(fixture).resolve(), case, scratch, isolated)
