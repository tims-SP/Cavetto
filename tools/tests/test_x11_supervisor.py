"""Exercise the session supervisor without starting X11 or touching a user display."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest


SUPERVISOR = Path(__file__).resolve().parents[1] / "e2e" / "x11_supervisor.py"
WORKER = """
import os, signal, time, sys
from pathlib import Path
signal.alarm(18)
folder = Path(sys.argv[1])

def ready(name):
    # Observers may terminate us as soon as they see the marker.
    pending = folder / (name + '.tmp')
    pending.write_text(str(os.getpid()))
    pending.replace(folder / name)

if not os.fork():
    os.setsid()
    signal.alarm(18)
    if sys.argv[2] == 'ignore':
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
    ready('worker')
    signal.pause()
while not (folder / 'worker').exists():
    time.sleep(0.01)
ready('leader')
if sys.argv[2] == 'error':
    sys.exit(17)
signal.pause()
"""


@unittest.skipUnless(sys.platform == "linux", "Linux isolated display supervisor")
class X11SupervisorTest(unittest.TestCase):
    def launch(self, folder, mode, parent=None):
        return subprocess.Popen(
            [sys.executable, "-I", SUPERVISOR, str(parent or os.getpid()),
             sys.executable, "-c", WORKER, folder, mode],
            stdin=subprocess.DEVNULL, start_new_session=True,
        )

    def scenario(self, mode):
        with tempfile.TemporaryDirectory() as root, self.launch(root, mode) as proc:
            leader = Path(root) / "leader"
            worker = Path(root) / "worker"
            deadline = time.monotonic() + 8
            try:
                while not leader.exists() and proc.poll() is None and time.monotonic() < deadline:
                    time.sleep(0.02)
                self.assertTrue(leader.is_file())
                if mode != "error":
                    proc.terminate()
                self.assertEqual(proc.wait(timeout=10), 17 if mode == "error" else 0)
                for marker in (leader, worker):
                    pid = int(marker.read_text())
                    self.assertFalse(Path(f"/proc/{pid}").exists(), "Child remained after shutdown")
            finally:
                if proc.poll() is None:
                    proc.kill()

    def test_stopping_one_session_leaves_sibling_processes_running(self):
        with subprocess.Popen([sys.executable, "-c", "import signal; signal.pause()"]) as sibling:
            try:
                self.scenario("stop")
                self.assertIsNone(sibling.poll())
            finally:
                sibling.kill()

    def test_detached_child_ignoring_termination_is_reaped(self):
        self.scenario("ignore")

    def test_launcher_exit_status_and_adopted_children(self):
        self.scenario("error")

    def test_already_gone_parent_prevents_launch(self):
        with tempfile.TemporaryDirectory() as root, self.launch(root, "stop", parent=os.getpid() + 1) as proc:
            try:
                self.assertEqual(proc.wait(timeout=6), 1)
                self.assertFalse(list(Path(root).iterdir()))
            finally:
                if proc.poll() is None:
                    proc.kill()
