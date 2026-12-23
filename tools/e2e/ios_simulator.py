"""Observe an installed Rune app on a disposable iPhone Simulator only."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time
import uuid


def launch_progress(console: bytes) -> dict:
    """Return only typed launch markers. Never retain raw output, app data or credentials."""
    progress = {"stage": "launch", "pid": None, "frame": None}
    stages = ("START", "RUNTIME", "WINDOW", "FRAME", "HOME_DRAWN")
    for line in console.splitlines():
        event = re.fullmatch(rb"CAVETTO_IOS_(START|RUNTIME|CONTROL|WINDOW|FRAME|HOME_DRAWN|ERROR):"
                             rb"([1-9]\d{0,9})(?::([1-9]\d{0,19}))?", line)
        if not event:
            continue
        stage = event[1].decode()
        pid = int(event[2])
        if progress["pid"] and progress["pid"] != pid:
            raise RuntimeError("Simulator changed process during startup")
        if progress.get("app_error"):
            raise RuntimeError("Event after terminal iOS failure")
        if stage == "ERROR" and not event[3] and progress["pid"]:
            progress["app_error"] = True
            continue
        if (stage == "CONTROL" and not event[3] and progress["stage"] == "RUNTIME"
                and not progress.get("control_attached")):
            progress["control_attached"] = True
            continue
        if stage not in stages:
            raise RuntimeError("Invalid iOS control or error marker")
        expected = "launch" if stage == "START" else stages[stages.index(stage) - 1]
        if progress["stage"] != expected or bool(event[3]) != (stage == "HOME_DRAWN"):
            raise RuntimeError("Inconsistent iOS launch markers")
        progress.update(stage=stage, pid=pid, frame=int(event[3]) if event[3] else None)
    return progress


def capture(udid: str, path: Path) -> None:
    subprocess.run(["xcrun", "simctl", "io", udid, "screenshot", str(path)],
                   check=True, timeout=20, stderr=subprocess.DEVNULL)


def alive(pid):
    """Check an attributed Simulator PID without sending a signal."""
    if not pid or pid > 2**31 - 1:
        return None
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return None
    return True


def launch_error(data):
    # simctl can include arguments and arbitrary application output. Keep only
    # documented error domain names and numeric codes, never the surrounding text.
    match = re.search(rb"\b(FBSOpenApplicationServiceErrorDomain|FBSOpenApplicationErrorDomain|"
                      rb"RBSRequestErrorDomain|NSPOSIXErrorDomain|NSMachErrorDomain|"
                      rb"IXErrorDomain|NSCocoaErrorDomain)[, ]+code[= ]+(-?\d{1,10})\b", data, re.I)
    return {"domain": match[1].decode(), "code": int(match[2])} if match else None


def receipt_progress(path):
    try:
        with path.open("rb") as f:
            data = f.read(4097)
    except FileNotFoundError:
        return launch_progress(b"")
    if len(data) > 4096:
        raise RuntimeError("Exceeded iOS launch receipt limit")
    return launch_progress(data[:data.rfind(b"\n") + 1])


@contextmanager
def launched(udid: str, bundle: str, out: Path, env: dict, *, previous=None, timeout=180,
             verify_resume=False):
    """Separate simctl acknowledgement, process lifetime and real Rune draw evidence."""
    if __package__:
        from .foundation_mobile import simulator_pid
    else:
        from foundation_mobile import simulator_pid
    tool = ["xcrun", "simctl"]
    out.mkdir(parents=True, exist_ok=False)
    report = out / "launch.json"
    nonce = uuid.uuid4().hex
    started = time.monotonic()
    progress = launch_progress(b"")
    progress.update(simctl_pid=None, simctl_exit=None, stage="container")
    process = None
    receipt = None
    with tempfile.TemporaryFile() as output, tempfile.TemporaryFile() as errors:
        try:
            container = subprocess.check_output([*tool, "get_app_container", udid, bundle, "data"],
                                                text=True, timeout=20, stderr=subprocess.DEVNULL).strip()
            if not Path(container).is_absolute():
                raise RuntimeError("Missing iOS Simulator application container")
            receipt = Path(container, "tmp", f"cavetto-{nonce}.launch")
            progress["stage"] = "launch"
            process = subprocess.Popen([*tool, "launch", udid, bundle], stdout=output, stderr=errors,
                                       env=dict(env, SIMCTL_CHILD_CAVETTO_IOS_ATTEMPT=nonce))
            while time.monotonic() - started < timeout:
                progress.update(receipt_progress(receipt))
                if progress["simctl_exit"] is None:
                    progress["simctl_exit"] = process.poll()
                    if progress["simctl_exit"] is not None:
                        if progress["simctl_exit"]:
                            errors.seek(0)
                            progress["simctl_error"] = launch_error(errors.read(8192))
                            raise RuntimeError("simctl launch failed")
                        output.seek(0)
                        progress["simctl_pid"] = simulator_pid(output.read(4096), bundle)
                pid = progress["simctl_pid"]
                if progress.get("app_error"):
                    raise RuntimeError(f"Application startup failed after {progress['stage']}")
                if pid and progress["pid"] and pid != progress["pid"]:
                    raise RuntimeError("Application and simctl PIDs differ")
                if pid and previous == pid:
                    raise RuntimeError("Cold launch reused the running simulator process")
                if alive(pid or progress["pid"]) is False:
                    # Catch a terminal marker written between the read and exit.
                    progress.update(receipt_progress(receipt))
                    raise RuntimeError(f"Simulator app exited during {progress['stage']}")
                if pid and progress["frame"] is not None:
                    if env.get("SIMCTL_CHILD_CAVETTO_LISTEN") and not progress.get("control_attached"):
                        raise RuntimeError("Missing iOS control attachment")
                    break
                time.sleep(0.2)
            else:
                raise TimeoutError(f"Simulator startup timed out after {progress['stage']}")
            progress["launch_to_home_ms"] = round((time.monotonic() - started) * 1000)
            report.write_text(json.dumps(progress, indent=2) + "\n")
            yield pid
            if verify_resume:
                # A cached screenshot can outlive the process. Recheck this
                # attempt before teardown removes its receipt or stops the app.
                final = receipt_progress(receipt)
                if final.get("app_error"):
                    progress["app_error"] = True
                    raise RuntimeError("Application failed during foreground switch")
                if final["pid"] != pid or final["frame"] != progress["frame"]:
                    raise RuntimeError("Changed iOS launch receipt during foreground switch")
                running = alive(pid)
                if running is False:
                    raise RuntimeError("Simulator app exited during foreground switch")
                if running is None:
                    raise RuntimeError("Could not verify simulator process after foreground switch")
        except Exception as error:
            progress["failure"] = type(error).__name__
            if process is not None and progress["simctl_exit"] is None:
                progress["simctl_exit"] = process.poll()
            progress["app_pid_alive"] = alive(progress["pid"] or progress["simctl_pid"])
            try:
                capture(udid, out / "failure.png")
            except (OSError, subprocess.SubprocessError):
                progress["screenshot_unavailable"] = True
            report.write_text(json.dumps(progress, indent=2) + "\n")
            raise
        finally:
            if process is not None:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=5)
                try:
                    subprocess.run([*tool, "terminate", udid, bundle], timeout=30,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                except subprocess.TimeoutExpired:
                    if "failure" not in progress:
                        raise
            if receipt is not None:
                receipt.unlink(missing_ok=True)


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
        with launched(udid, bundle, out, control_env(), verify_resume=True) as pid:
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
