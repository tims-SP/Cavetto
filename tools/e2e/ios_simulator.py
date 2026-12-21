"""Observe an installed Rune app on a disposable iPhone Simulator only."""
from contextlib import contextmanager
import json
from pathlib import Path
import re
import subprocess
import tempfile
import time


def launch_progress(console: bytes) -> dict:
    """Return only typed launch markers. Never retain raw output, app data or credentials."""
    progress = {"stage": "launch", "pid": None, "frame": None}
    stages = ("START", "RUNTIME", "WINDOW", "FRAME", "HOME_DRAWN")
    for line in console.splitlines():
        event = re.fullmatch(rb"CAVETTO_IOS_(START|RUNTIME|WINDOW|FRAME|HOME_DRAWN):([1-9]\d{0,9})(?::([1-9]\d{0,19}))?", line)
        if not event:
            continue
        stage = event[1].decode()
        pid = int(event[2])
        if progress["pid"] and progress["pid"] != pid:
            raise RuntimeError("Simulator changed process during startup")
        expected = "launch" if stage == "START" else stages[stages.index(stage) - 1]
        if progress["stage"] != expected or bool(event[3]) != (stage == "HOME_DRAWN"):
            raise RuntimeError("Inconsistent iOS launch markers")
        progress.update(stage=stage, pid=pid, frame=int(event[3]) if event[3] else None)
    return progress


def capture(udid: str, path: Path) -> None:
    subprocess.run(["xcrun", "simctl", "io", udid, "screenshot", str(path)],
                   check=True, timeout=20, stderr=subprocess.DEVNULL)


@contextmanager
def launched(udid: str, bundle: str, out: Path, env: dict, *, previous=None, timeout=180):
    """Keep simctl attached. A returned PID alone does not prove a drawable window."""
    tool = ["xcrun", "simctl"]
    out.mkdir(parents=True, exist_ok=False)
    report = out / "launch.json"
    started = time.monotonic()
    progress = launch_progress(b"")
    with tempfile.TemporaryDirectory() as tmp, (Path(tmp) / "launch.log").open("wb") as console:
        process = subprocess.Popen([*tool, "launch", "--console-pty", udid, bundle],
                                   env=env, stdout=console, stderr=subprocess.STDOUT)
        try:
            while time.monotonic() - started < timeout:
                # A separate open leaves the live child's file offset untouched.
                with open(console.name, "rb") as reader:
                    data = reader.read(1024 * 1024)
                if len(data) >= 1024 * 1024:
                    raise RuntimeError("Exceeded iOS launch output limit")
                progress = launch_progress(data[:data.rfind(b"\n") + 1])
                if process.poll() is not None:
                    raise RuntimeError(f"Simulator app exited during {progress['stage']}")
                if progress["frame"] is not None:
                    break
                time.sleep(0.2)
            else:
                raise TimeoutError(f"Simulator did not draw Home after {progress['stage']}")
            if previous == progress["pid"]:
                raise RuntimeError("Cold launch reused the running simulator process")
            progress["launch_to_home_ms"] = round((time.monotonic() - started) * 1000)
            report.write_text(json.dumps(progress, indent=2) + "\n")
            yield progress["pid"]
        except Exception as error:
            progress["failure"] = type(error).__name__
            progress["console_exit"] = process.poll()
            try:
                capture(udid, out / "failure.png")
            except (OSError, subprocess.SubprocessError):
                progress["screenshot_unavailable"] = True
            report.write_text(json.dumps(progress, indent=2) + "\n")
            raise
        finally:
            try:
                subprocess.run([*tool, "terminate", udid, bundle], timeout=30,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)


def smoke(archive: Path, bundle: str, out: Path) -> None:
    """Check the packaged application's Home frame and a real app switch without RPC."""
    from PIL import Image, ImageStat
    if __package__:
        from .foundation_mobile import fresh_iphone, screen_difference, simulator_pid
        from .dev_credentials import control_env
    else:
        from foundation_mobile import fresh_iphone, screen_difference, simulator_pid
        from dev_credentials import control_env

    def switched(path, test):
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            path.unlink(missing_ok=True)
            capture(udid, path)
            delta = screen_difference(before, path)
            if test(delta):
                return delta
            time.sleep(0.2)
        raise TimeoutError("Simulator frame did not reflect the app switch")

    with tempfile.TemporaryDirectory(prefix="cavetto-installed-") as td, fresh_iphone() as udid:
        app = Path(td, "Cavetto.app")
        subprocess.run(["ditto", "-x", "-k", archive, td], check=True, timeout=90)
        subprocess.run(["codesign", "--verify", "--strict", app], check=True, timeout=30)
        tool = ["xcrun", "simctl"]
        subprocess.run([*tool, "install", udid, app], check=True, timeout=180)
        before = out / "home.png"
        with launched(udid, bundle, out, control_env()) as pid:
            capture(udid, before)
            with Image.open(before) as image:
                w, h = image.size
                content = image.convert("RGB").crop((0, h // 10, w, h * 9 // 10))
                if max(ImageStat.Stat(content).stddev) <= 1:
                    raise RuntimeError("Blank iOS product screenshot")
            other = "com.apple.Preferences"
            simulator_pid(subprocess.check_output([*tool, "launch", udid, other], timeout=60), other)
            away = switched(out / "away.png", lambda d: d > 5)
            returned = simulator_pid(subprocess.check_output([*tool, "launch", udid, bundle], timeout=60), bundle)
            if pid != returned:
                raise RuntimeError("iOS product restarted during foreground switch")
            resumed = switched(out / "resumed.png", lambda d: d < min(2.0, away / 3))
            (out / "resume.json").write_text(json.dumps({
                "platform": "ios-simulator", "pid": pid, "bundle": bundle,
                "away_mean_delta": away, "resumed_mean_delta": resumed,
                "physical_present_ms": None,
            }, indent=2) + "\n")
