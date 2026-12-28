"""Check native Wayland identity, lifecycle and archived frame validation."""

import copy
import importlib
import json
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import Mock, call, patch


if sys.platform == "linux":
    tools = Path(__file__).resolve().parents[1]
    with patch.object(sys, "path", [str(tools), str(tools / "e2e"), *sys.path]):
        wayland = importlib.import_module("run-linux-wayland")


@unittest.skipUnless(sys.platform == "linux", "Linux Wayland client")
class WaylandTests(unittest.TestCase):
    def test_long_temporary_root_does_not_truncate_sway_ipc_path(self):
        def bind_ipc(binary, output, temp, session):
            runtime = temp / "disconnect"
            runtime.mkdir(mode=0o700)
            with socket.socket(socket.AF_UNIX) as ipc:
                ipc.bind(str(runtime / "sway-ipc.1000.123456.sock"))
            return {}

        with tempfile.TemporaryDirectory() as root:
            parent = Path(root) / ("workspace-" * 10)
            parent.mkdir()
            args = ["run-linux-wayland.py", "--desktop", sys.executable, "--out", str(parent / "frames")]
            with patch.object(tempfile, "tempdir", str(parent)), patch.object(sys, "argv", args), \
                    patch.object(wayland, "desktop"), patch.object(wayland, "run", side_effect=bind_ipc) as run:
                wayland.main()
            run.assert_called_once()
            self.assertFalse(run.call_args.args[2].exists())

    def test_cursor_parks_inside_the_window_only_after_button_release(self):
        window = Mock()
        wayland.Window.click(window, 63, 222)
        self.assertEqual(window.mock_calls, [
            call.active(), call.wm.command("seat", "seat0", "cursor", "set", "63", "222"),
            call.active(), call.wm.command("seat", "seat0", "cursor", "press", "button1"),
            call.wm.command("seat", "seat0", "cursor", "release", "button1"),
            call.wm.command("seat", "seat0", "cursor", "set", "1", "1"), call.active(),
        ])
        for point in ((-1, 42), (0, 768), (1024, 0)):
            with self.assertRaises(AssertionError):
                wayland.Window.click(window, *point)

    def test_no_x11_fallback_driver_options_or_inherited_session_secrets(self):
        allowed = ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR",
                   "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DISPLAY")
        excluded = ("DISPLAY", "XAUTHORITY", "WINIT_X11_SCALE_FACTOR", "LD_LIBRARY_PATH", "WAYLAND_SOCKET",
                    "SWAYSOCK", "WLR_BACKENDS", "RUNE_CPU_FIRST", "VK_DRIVER_FILES", "CAVETTO_TOKEN")
        app = wayland.client_environment({name: name for name in (*allowed, *excluded)})
        self.assertEqual(app["XDG_SESSION_TYPE"], "wayland")
        self.assertEqual(app["WAYLAND_DISPLAY"], "WAYLAND_DISPLAY")
        self.assertEqual(app["PATH"], "/usr/bin:/bin")
        self.assertFalse(set(excluded) & app.keys())

    def test_cannot_reuse_focus_or_input_from_another_window(self):
        node = dict(pid=7, app_id=wayland.APP_ID, shell="xdg_shell", window=None,
                    focused=True, rect=dict(x=0, y=0, width=1024, height=768))
        hidden = dict(node, pid=8, focused=False)
        tree = {"nodes": [{"nodes": [node]}], "floating_nodes": [hidden]}
        self.assertEqual(list(wayland.clients(tree)), [node, hidden])
        wayland.check_surface(node, 7)
        for invalid in (hidden, dict(node, focused=False), dict(node, app_id="Other"),
                        dict(node, pid=9), dict(node, shell="xwayland"), dict(node, window=8),
                        dict(node, rect=dict(node["rect"], x=2))):
            with self.subTest(invalid=invalid), self.assertRaises(AssertionError):
                wayland.check_surface(invalid, 7)

    def test_disconnect_is_not_a_startup_failure_or_abort(self):
        message = "Cavetto: The application window closed unexpectedly: Wayland display read error"
        wayland.check_disconnect(1, message)
        for status, reason in [(0, message), (-9, message), (1, message + " panicked"),
                               (1, "Could not open the application window: Wayland display read error"),
                               (1, "The application window closed unexpectedly")]:
            with self.subTest(reason=reason), self.assertRaises(AssertionError):
                wayland.check_disconnect(status, reason)

    def test_launcher_hands_the_client_a_connected_fd_without_a_display_name(self):
        with tempfile.TemporaryDirectory() as d, socket.socket(socket.AF_UNIX) as listener:
            listener.bind(str(Path(d) / "wayland-test"))
            listener.listen()
            listener.settimeout(5)
            script = tools / "e2e/wayland_socket.py"
            client = ("import os, socket\n"
                      "assert 'DISPLAY' not in os.environ and 'WAYLAND_DISPLAY' not in os.environ\n"
                      "with socket.socket(fileno=int(os.environ['WAYLAND_SOCKET'])) as connection:\n"
                      "    connection.sendall(b'client')\n")
            cmd = [sys.executable, "-I", script, sys.executable, "-I", "-c", client]
            env = dict(XDG_RUNTIME_DIR=d, WAYLAND_DISPLAY="wayland-test")
            subprocess.run(cmd, env=env, check=True, timeout=10)
            connection, _ = listener.accept()
            with connection:
                self.assertEqual(connection.recv(32), b"client")
            for name in ("DISPLAY", "WAYLAND_SOCKET"):
                rejected = subprocess.run(cmd, env=dict(env, **{name: "stale"}), timeout=10,
                                          capture_output=True)
                self.assertNotEqual(rejected.returncode, 0)
                self.assertIn(b"isolated Wayland session", rejected.stderr)

    def test_wayland_receipt_requires_original_binary_file_frames_and_all_five_launches(self):
        # The fixture only exercises offline validation. The originating
        # live session, its rendering path and limitations are documented.
        source = tools.parent / "docs/evidence/rune-linux-2026-12-19/wayland-inherited"
        data = json.loads((source / "summary.json").read_bytes())
        elf = data["desktop_sha256"]
        validate = wayland.installed.wayland_evidence
        self.assertEqual(validate(source, elf)["summary"], "wayland/summary.json")
        with self.assertRaises(AssertionError):
            validate(source, "0" * 64)

        with tempfile.TemporaryDirectory() as d:
            folder = Path(d) / "frames"
            shutil.copytree(source, folder)
            for group, index, field, value in (
                ("launches", 0, "app_id", "org.example.desktop"),
                ("launches", 1, "exit", 0),
                ("launches", 1, "error", "Could not open the application window"),
                ("launches", 2, "export", {"bytes": 193, "sha256": "0" * 64}),
                ("launches", 3, "shell", "xwayland"),
                ("launches", 4, "stage", "reopen"),
                ("launches", 4, None, None),
                ("frames", 0, "click", "Files"),
                ("frames", 2, "point", [-1, 7]),
                ("frames", 3, "image", "../foreign.png"),
                ("frames", 4, "sha256", "0" * 64),
                ("frames", -1, None, None),
                ("launches", 1, None, None),
            ):
                bad = copy.deepcopy(data)
                if field is None:
                    bad[group].pop(index)
                else:
                    bad[group][index][field] = value
                (folder / "summary.json").write_text(json.dumps(bad))
                with self.subTest(group=group, field=field), self.assertRaises(AssertionError):
                    validate(folder, elf)
            (folder / "summary.json").write_text(json.dumps(data))
            stale = data["frames"][1]
            first = data["frames"][0]
            shutil.copyfile(folder / first["image"], folder / stale["image"])
            stale["sha256"] = first["sha256"]
            (folder / "summary.json").write_text(json.dumps(data))
            with self.assertRaises(AssertionError):
                validate(folder, elf)
