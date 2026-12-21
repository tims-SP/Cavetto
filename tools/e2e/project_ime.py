"""Fcitx5 keyboard composition on a disposable X11 desktop for both SDK hosts."""

from contextlib import contextmanager
from pathlib import Path
import subprocess

from project_sdk import require, until


@contextmanager
def pinyin(temp, env):
    """Configure Fcitx only within the disposable desktop."""
    profile = Path(env["XDG_CONFIG_HOME"]) / "fcitx5/profile"
    profile.parent.mkdir(parents=True, exist_ok=True)
    profile.write_text("""[Groups/0]
Name=Default
Default Layout=us
DefaultIM=pinyin

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=pinyin
Layout=

[GroupOrder]
0=Default
""")
    env["XMODIFIERS"] = "@im=fcitx"
    with (temp / "fcitx.log").open("w") as log:
        process = subprocess.Popen(
            ["fcitx5", "-D", "--disable=wayland,waylandim,ibusfrontend,kimpanel,notifications,notificationitem"],
            env=env, stdout=log, stderr=subprocess.STDOUT,
        )
    try:
        def started():
            require(process.poll() is None, "Fcitx exited before XIM startup")
            info = subprocess.check_output(["xprop", "-root", "XIM_SERVERS"], env=env, text=True, timeout=10)
            return "@server=fcitx" in info

        until(started, "Fcitx XIM", timeout=30)
        yield
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


def compose_pinyin(window, output, before, value, record):
    def method(name):
        subprocess.run(["fcitx5-remote", "-s", name], env=window.env, check=True, timeout=10)
        until(lambda: subprocess.check_output(["fcitx5-remote", "-n"], env=window.env, timeout=10,
                                              text=True).strip() == name, "input method " + name, timeout=15)

    def candidates(visible):
        def matches():
            found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^Fcitx5 Input Window$"],
                                   env=window.env, capture_output=True, check=False, timeout=10)
            require(found.returncode in (0, 1) and not found.stderr, "could not inspect Fcitx candidates")
            return bool(found.stdout.strip()) == visible

        until(matches, "Fcitx candidates " + ("shown" if visible else "hidden"), timeout=15)

    def preedit(keys, expected, filename):
        window.type(keys, delay=140)
        candidates(True)
        value(expected)
        window.active()
        # XIM draws a separate window. Capture the visible client rectangle on
        # this private desktop, otherwise the candidates can be solid black.
        subprocess.run(["import", "-screen", "-window", window.wid, output / filename],
                       env=window.env, check=True, timeout=20)

    # Rune groups adjacent deletes and IME commits as typing. Move the
    # caret away and back so undo must revert only this composition.
    window.key("Left", "Right")
    method("pinyin")
    preedit("nihao", before, "composing.png")
    window.key("space")
    candidates(False)
    value(before + "你好")
    preedit("zhong", before + "你好", "cancelling.png")
    window.key("Escape")
    candidates(False)
    value(before + "你好")
    method("keyboard-us")
    window.key("ctrl+z")
    value(before)
    window.key("ctrl+shift+z")
    value(before + "你好")
    record("composed", language="zh-CN", cancelled_second_preedit=True, atomic_undo_redo=True)
    return before + "你好"
