"""Isolated Linux desktop and real client-window input for SDK and package tests."""

from contextlib import contextmanager
import io
import os
from pathlib import Path
import signal
import subprocess
import sys

from PIL import Image

from project_sdk import require, until


def desktop_env(session):
    """Pass just the isolated X11 login session to a user-facing application.

    The driver may require private tool paths, dynamic libraries, or diagnostics.
    None of them belong in a desktop install or its child applications.
    """
    allowed = ("HOME", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR",
               "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
               "XDG_CACHE_HOME", "WINIT_X11_SCALE_FACTOR")
    return dict({key: session[key] for key in allowed}, PATH="/usr/bin:/bin", LANG="C.UTF-8")


def ocr(image, env, mode=6, *, options=()):
    """Recognize text on a captured client image without changing the evidence file."""
    data = io.BytesIO()
    image.save(data, "PNG")
    return subprocess.check_output(
        ["tesseract", "stdin", "stdout", "-l", "eng", "--psm", str(mode), *options],
        env=env, timeout=30, input=data.getvalue(), stderr=subprocess.DEVNULL,
    ).decode().strip()


@contextmanager
def desktop(temp, environment, *, size=(1920, 1300)):
    """Run a fresh Xvfb, D-Bus session and window manager without touching the user's session."""
    width, height = size
    if any(type(n) is not int or n <= 0 for n in (width, height)):
        raise ValueError("Expected a positive integer X11 display size")
    home = temp / "desktop"
    runtime = home / "run"
    runtime.mkdir(parents=True, mode=0o700)
    env = dict(environment, HOME=str(home), XDG_RUNTIME_DIR=str(runtime), XDG_SESSION_TYPE="x11",
               XDG_CONFIG_HOME=str(home / ".config"), XDG_CACHE_HOME=str(home / ".cache"),
               XDG_DATA_HOME=str(home / ".local/share"), XDG_CURRENT_DESKTOP="XFCE",
               WINIT_X11_SCALE_FACTOR="1", GDK_BACKEND="x11", LIBGL_ALWAYS_SOFTWARE="1")
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "SESSION_MANAGER",
                 "XMODIFIERS", "XAUTHORITY"):
        env.pop(name, None)
    # xvfb-run keeps its random MIT cookie private. Pass paths to this process
    # via the disposable runtime directory, never via the evidence log.
    settings = runtime / "display"
    script = ('printf "%s\\n" "$DISPLAY" "$XAUTHORITY" "$DBUS_SESSION_BUS_ADDRESS" > "$1.tmp" && '
              'mv "$1.tmp" "$1" && exec xfwm4 --compositor=off')
    command = [
        "xvfb-run", "-a", "-s", f"-screen 0 {width}x{height}x24 -noreset +extension GLX +render",
        "dbus-run-session", "--", "sh", "-eu", "-c", script, "desktop", settings,
    ]
    supervised = sys.platform == "linux"
    if supervised:
        helper = Path(__file__).resolve().with_name("x11_supervisor.py")
        command = [sys.executable, "-I", helper, str(os.getpid()), *command]
    with (temp / "desktop.log").open("w") as log:
        server = subprocess.Popen(command, env=dict(env, TMPDIR=str(runtime)), start_new_session=True,
                                  stdout=log, stderr=subprocess.STDOUT)
    try:
        until(lambda: server.poll() is not None or settings.exists(), "private display", timeout=25)
        require(server.poll() is None, "could not launch xvfb-run with D-Bus")
        env["DISPLAY"], env["XAUTHORITY"], env["DBUS_SESSION_BUS_ADDRESS"] = settings.read_text().splitlines()

        def managed():
            require(server.poll() is None, "window manager exited during startup")
            result = subprocess.run(["xprop", "-root", "_NET_SUPPORTING_WM_CHECK"], env=env,
                                    timeout=5, capture_output=True, text=True)
            return result.returncode == 0 and "window id #" in result.stdout

        until(managed, "xfwm4", timeout=30)
        yield env
        require(server.poll() is None, "private X11 session stopped unexpectedly")
    finally:
        if server.poll() is None:
            if supervised:
                server.terminate()
            else:
                os.killpg(server.pid, signal.SIGTERM)
            try:
                code = server.wait(timeout=10)
            except subprocess.TimeoutExpired:
                os.killpg(server.pid, signal.SIGKILL)
                server.wait()
                raise TimeoutError("Private X11 session did not shut down") from None
            require(not supervised or code == 0, "Could not clean up the private X11 session")


class X11:
    """Only drive the client owned by the expected PID on a dedicated display."""

    def __init__(self, env, pid):
        self.env = env

        def window():
            result = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(pid)],
                                    env=env, capture_output=True, text=True, timeout=5)
            matches = result.stdout.splitlines()
            return matches[-1] if result.returncode == 0 and matches else None

        self.wid = until(window, "visible X11 client window")
        self.command("windowactivate", "--sync", self.wid)
        until(lambda: self.command("getactivewindow") == self.wid, "active X11 client window")

    def command(self, *arguments):
        return subprocess.check_output(["xdotool", *map(str, arguments)], text=True,
                                       env=self.env, timeout=20).strip()

    def active(self):
        require(self.command("getactivewindow") == self.wid, "unexpected change of input focus")

    def key(self, *names):
        self.active()
        self.command("key", "--clearmodifiers", *names)

    def type(self, text, delay=35):
        self.active()
        self.command("type", "--clearmodifiers", "--delay", delay, "--", text)

    def click(self, x, y):
        self.active()
        self.command("mousemove", "--window", self.wid, round(x), round(y), "click", "1")

    def drag(self, x0, y0, x1, y1):
        self.active()
        self.command("mousemove", "--window", self.wid, round(x0), round(y0), "mousedown", "1",
                     "mousemove", "--window", self.wid, round(x1), round(y1), "mouseup", "1")

    def screenshot(self, path):
        # The WM frame and neighboring windows are not part of the comparison.
        # The first consistent layout can precede X11 presentation by seconds.
        def painted():
            subprocess.run(["import", "-window", self.wid, path], env=self.env, check=True, timeout=20)
            with Image.open(path) as image:
                extrema = image.convert("RGB").getextrema()
            return path if any(high - low > 1 for low, high in extrema) else None

        return until(painted, "painted X11 client pixels")

    def resize(self, width, height):
        self.active()
        self.command("windowsize", "--sync", self.wid, width, height)

    def close(self):
        self.key("alt+F4")
