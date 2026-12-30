#!/usr/bin/env python3
"""Exercise the bundled desktop as a native Wayland client of a disposable Sway."""

import argparse
from contextlib import contextmanager
from importlib import import_module
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

from project_sdk import require, sha256, until
from project_x11 import desktop, desktop_env

installed = import_module("run-linux-desktop")
APP_ID = installed.packages.desktop.installer.APP
SIZE = (1024, 768)


def client_environment(session):
    # Only Sway uses our private X display. No fallback to Xwayland, driver
    # overrides, development libraries, inherited sockets or user profiles.
    env = desktop_env(session)
    for name in ("DISPLAY", "XAUTHORITY", "WINIT_X11_SCALE_FACTOR"):
        env.pop(name)
    env.update(WAYLAND_DISPLAY=session["WAYLAND_DISPLAY"], XDG_SESSION_TYPE="wayland",
               XDG_CURRENT_DESKTOP="sway")
    return env


def clients(node):
    if node.get("shell") or node.get("window") is not None:
        yield node
    for key in ("nodes", "floating_nodes"):
        for child in node.get(key, []):
            yield from clients(child)


def check_surface(node, pid):
    require(node["pid"] == pid and node["app_id"] == APP_ID and node["shell"] == "xdg_shell"
            and node["window"] is None and node["focused"] is True,
            "Unexpected Wayland client, protocol or focus")
    require(tuple(node["rect"][k] for k in ("x", "y", "width", "height")) == (0, 0, *SIZE),
            "Wayland client must occupy the full test output")


def check_disconnect(status, stderr):
    require(status == 1 and "The application window closed unexpectedly" in stderr
            and "Wayland display" in stderr and "panicked" not in stderr
            and "Could not open the application window" not in stderr,
            "Display loss must report an interruption after a successful draw")


def tool(env, *args):
    return subprocess.check_output(args, env=env, timeout=20, text=True)


@contextmanager
def child(argv, env, folder, log):
    with log.open("wb") as stream:
        process = subprocess.Popen(argv, env=env, cwd=folder, stdout=stream, stderr=subprocess.STDOUT)
    try:
        yield process
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=10)


class Compositor:
    def __init__(self, process, env):
        self.process = process
        self.env = env
        runtime = Path(env["XDG_RUNTIME_DIR"])

        def ready():
            require(process.poll() is None, "Private Sway exited before opening its sockets")
            ipc = [p for p in runtime.glob(f"sway-ipc.*.{process.pid}.sock") if p.is_socket()]
            displays = [p for p in runtime.glob("wayland-*") if p.is_socket()]
            if len(ipc) == len(displays) == 1:
                return str(ipc[0]), displays[0].name

        env["SWAYSOCK"], env["WAYLAND_DISPLAY"] = until(ready, "private Wayland sockets", timeout=30)
        until(lambda: any(seat["name"] == "seat0" and seat["capabilities"] & 1
                          for seat in self.message("-t", "get_seats")), "Wayland pointer")
        require(not self.windows(), "Private compositor already has clients")

    def message(self, *args):
        require(self.process.poll() is None, "The Wayland compositor is no longer running")
        raw = tool(self.env, "swaymsg", "-s", self.env["SWAYSOCK"], "-r", *args)
        return json.loads(raw)

    def command(self, *args):
        results = self.message(*args)
        require(len(results) == 1 and results[0]["success"] is True, "Sway command failed")

    def windows(self):
        return list(clients(self.message("-t", "get_tree")))


class Window:
    def __init__(self, compositor, app, binary):
        self.env = compositor.env
        self.wm = compositor
        self.process = app
        self.binary = binary
        self.node = until(self.surface, "visible native Wayland window")
        self.active()

    def surface(self):
        require(self.process.poll() is None, "Wayland application exited during the test")
        current = self.wm.windows()
        require(len(current) <= 1, "Another window is covering the Wayland session")
        if current and current[0]["focused"] is True:
            return current[0]

    def active(self):
        surface = self.surface()
        require(surface is not None and surface["id"] == self.node["id"], "Window lost focus")
        check_surface(surface, self.process.pid)
        require(Path(f"/proc/{self.process.pid}/exe").samefile(self.binary), "Unexpected executable")

    def screenshot(self, path):
        tool(self.env, "grim", "-s", "1", path)
        self.active()

    def click(self, x, y):
        require(0 <= x < SIZE[0] and 0 <= y < SIZE[1], "Pointer outside Wayland output")
        self.active()
        command = self.wm.command
        command("seat", "seat0", "cursor", "set", str(x), str(y))
        self.active()
        command("seat", "seat0", "cursor", "press", "button1")
        command("seat", "seat0", "cursor", "release", "button1")
        # Sway's software pointer can cover the next label in a grim
        # capture (Save as → Documents). Park it inside the blank margin.
        command("seat", "seat0", "cursor", "set", "1", "1")
        self.active()

    def close(self):
        self.active()
        # Sway's container command sends xdg_toplevel.close to this client.
        self.wm.command(f"[con_id={self.node['id']}]", "kill")
        result = self.process.wait(timeout=45)
        require(result == 0, "Native client refused a normal compositor close")
        until(lambda: not self.wm.windows(), "closed surface")
        return result


def run(binary, out, temp, session):
    config = temp / "sway.conf"
    config.write_text("xwayland disable\ndefault_border none\nfocus_follows_mouse no\n"
                      "swaybg_command -\nfont monospace 10\noutput X11-1 mode 1024x768\n")
    profile = temp / "profile"
    report = {"desktop_sha256": sha256(binary), "protocol": "xdg_shell", "input": "Sway seat0 cursor",
              "display": "nested Sway with Xvfb and Pixman", "size": SIZE, "physical_present": None,
              "sway": tool(session, "sway", "--version").strip(), "frames": [], "launches": []}
    for stage in ("save", "disconnect", "reopen", "mixed", "inherited"):
        runtime = temp / stage
        runtime.mkdir(mode=0o700)
        env = dict(session, XDG_RUNTIME_DIR=str(runtime), WLR_BACKENDS="x11", WLR_RENDERER="pixman",
                   WLR_X11_OUTPUTS="1", WLR_NO_HARDWARE_CURSORS="1", OMP_THREAD_LIMIT="1")
        for name in ("SWAYSOCK", "I3SOCK", "WAYLAND_SOCKET", "WAYLAND_DISPLAY"):
            env.pop(name, None)
        log = runtime / "app.log"
        with child(["sway", "-c", config], env, temp, runtime / "sway.log") as server:
            wm = Compositor(server, env)
            args = [binary, "--data-dir", profile]
            client = client_environment(env)
            if stage == "mixed":
                # An unusable X11 endpoint must not mask a valid compositor.
                client["DISPLAY"] = ":cavetto-missing"
            elif stage == "inherited":
                args = [sys.executable, "-I", Path(__file__).with_name("wayland_socket.py").resolve(), *args]
            with child(args, client, temp, log) as process:
                window = Window(wm, process, binary)
                launch = {"stage": stage, "app_id": window.node["app_id"], "shell": window.node["shell"]}
                if stage == "save":
                    for state, label in (("home", "Reader"), ("reader", "Add to board"),
                                         ("board", "Save as"), ("picker", "Documents")):
                        if state == "picker":
                            require(not list(profile.glob("apps/foundation/Documents/*")),
                                    "The receipt already existed before the click")
                        installed.frame(window, out, report, state, click=label)
                    installed.frame(window, out, report, "saved", first=True)
                else:
                    installed.frame(window, out, report, stage + "-home", click="Files")
                    installed.frame(window, out, report, stage + "-files")
                window.active()
                launch["export"] = installed.saved_file(profile)
                if stage == "disconnect":
                    server.kill()
                    require(server.wait(timeout=10) == -signal.SIGKILL, "Display interruption failed")
                    launch["exit"] = process.wait(timeout=45)
                    launch["error"] = next((line for line in log.read_text().splitlines()
                                            if line.startswith("Cavetto: ")), "")
                    check_disconnect(launch["exit"], log.read_text())
                else:
                    launch["exit"] = window.close()
                require(installed.saved_file(profile) == launch["export"], "Export changed during shutdown")
                report["launches"].append(launch)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop", type=Path, required=True, help="Bundled Cavetto executable")
    parser.add_argument("--out", type=Path, required=True, help="A new evidence directory")
    args = parser.parse_args()
    binary = args.desktop.resolve(strict=True)
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    # Sway binds a Unix socket below each stage. A long build TMPDIR can
    # overflow sun_path at "disconnect" even if "save" started successfully.
    with tempfile.TemporaryDirectory(prefix="cv-wl-", dir="/tmp") as directory:
        temp = Path(directory)
        with desktop(temp, os.environ.copy(), size=(1280, 960)) as session:
            report = run(binary, out, temp, session)
    (out / "summary.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
