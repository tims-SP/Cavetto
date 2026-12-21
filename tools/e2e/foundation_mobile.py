"""Platform evidence for the installed SpiderMonkey Dev Host on a test simulator."""
from contextlib import contextmanager
from contextvars import ContextVar
import re
import json
import shlex
import socket
import threading
import time
import tempfile
import uuid
import subprocess
from pathlib import Path

if __package__:
    from .dev_credentials import android_token, control_env, session_token
else:
    from dev_credentials import android_token, control_env, session_token

PACKAGE = "app.cavetto.devhost"

# The CLI owns the layout polling loop between TestDevice.launch and
# MobileRun.started. Keep the active deadline local to this launch context.
_android_startup = ContextVar("android_startup", default=None)


class _AndroidStartup:
    def __init__(self, args):
        self.args = args
        self.timeout = args.device_ready_timeout
        self.deadline = time.monotonic() + self.timeout
        self.observed = False

    def remaining(self):
        left = self.deadline - time.monotonic()
        if left <= 0:
            raise TimeoutError("Android startup deadline expired")
        return left

    def layout(self):
        # A CLI probe already in flight can return after the polling deadline.
        self.remaining()
        self.observed = True
        self.args.device_ready_timeout = self.timeout


def tap_point(bounds, density):
    # AndroidWindow uses the active density divided by 160, clamped to 1.
    values = re.findall(r"(?:Physical|Override) density:\s*(\d+)", density)
    if not values or int(values[-1]) <= 0:
        raise ValueError("Missing emulator density")
    scale = max(1.0, int(values[-1]) / 160.0)
    if any(bounds[k] <= 0 for k in ("width", "height")) or min(bounds["x"], bounds["y"]) < 0:
        raise ValueError("Invalid tap bounds")
    return (round((bounds["x"] + bounds["width"] / 2) * scale),
            round((bounds["y"] + bounds["height"] / 2) * scale))


def rotation_state(raw):
    parts = raw.strip().split()
    if parts == ["free"] or (len(parts) == 2 and parts[0] == "lock" and parts[1] in ("0", "1", "2", "3")):
        return parts
    raise ValueError("Unable to read current Android rotation lock")


def simulator_profile(devices):
    # Use a runtime/device pairing already supported by this Xcode.
    profiles = []
    for runtime, entries in devices["devices"].items():
        version = re.fullmatch(r"com\.apple\.CoreSimulator\.SimRuntime\.iOS-([0-9]+(?:-[0-9]+)*)", runtime)
        if not version:
            continue
        numbers = tuple(map(int, version.group(1).split("-")))
        if numbers[0] < 16:
            continue
        for device in entries:
            kind = device.get("deviceTypeIdentifier", "")
            if device.get("isAvailable") and kind.startswith("com.apple.CoreSimulator.SimDeviceType.iPhone-"):
                profiles.append((numbers, kind, runtime))
    if not profiles:
        raise RuntimeError("No available iPhone simulator profile for iOS 16 or later")
    return max(profiles)[1:]


@contextmanager
def fresh_iphone():
    """Create and release only this run's simulator, keeping other libraries intact."""
    tool = ["xcrun", "simctl"]
    devices = json.loads(subprocess.check_output([*tool, "list", "devices", "-j"]))
    profile, runtime = simulator_profile(devices)
    label = "Cavetto-" + uuid.uuid4().hex[:12]
    device = subprocess.check_output([*tool, "create", label, profile, runtime], text=True).strip()
    try:
        normalized = str(uuid.UUID(device))
    except ValueError as error:
        raise RuntimeError("Invalid iPhone simulator ID") from error
    if normalized != device.lower() or any(
        entry["udid"].lower() == normalized for group in devices["devices"].values() for entry in group
    ):
        raise RuntimeError("Expected a new iPhone simulator ID")
    try:
        subprocess.check_call([*tool, "bootstatus", device, "-b"], timeout=420)
        # First boot migrates the data volume. Start the measured launches
        # from a subsequent boot of this private device, before installation.
        try:
            subprocess.check_call([*tool, "shutdown", device], timeout=120)
        except subprocess.TimeoutExpired:
            # simctl can time out after CoreSimulator finished or while finishing Shutdown.
            # Only this private device in its original runtime may satisfy it.
            deadline = time.monotonic() + 60
            while True:
                after = json.loads(subprocess.check_output([*tool, "list", "devices", "-j"], timeout=30))
                entry = next((d for d in after["devices"].get(runtime, []) if d.get("udid", "").lower() == normalized), None)
                state = entry.get("state") if entry else None
                if state == "Shutdown":
                    print("Confirmed simulator shutdown after simctl timeout", flush=True)
                    break
                if state != "Shutting Down" or time.monotonic() >= deadline:
                    raise
                time.sleep(2)
        subprocess.check_call([*tool, "bootstatus", device, "-b"], timeout=420)
        yield device
    finally:
        subprocess.run([*tool, "shutdown", device], check=False)
        subprocess.check_call([*tool, "delete", device])


def simulator_pid(output, bundle):
    match = re.fullmatch(re.escape(bundle) + r":\s*([1-9][0-9]*)", output.decode().strip())
    if not match:
        raise RuntimeError("Unexpected simctl launch result")
    return int(match.group(1))


def screen_difference(reference, candidate):
    from PIL import Image, ImageChops, ImageStat
    with Image.open(reference) as first, Image.open(candidate) as second:
        if first.size != second.size:
            raise ValueError("Simulator viewport changed")
        # Exclude the system bars, including the clock.
        w, h = first.size
        area = (0, h // 10, w, h * 9 // 10)
        delta = ImageChops.difference(first.convert("RGB").crop(area), second.convert("RGB").crop(area))
        return max(ImageStat.Stat(delta).mean)


@contextmanager
def writer_process(command, timeout=60):
    """Require the exclusive lock before clicking. EOF also releases it if the driver exits."""
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT) as process:
        ready = threading.Event()
        reply = []

        def handshake():
            reply.append(process.stdout.readline().strip())
            ready.set()

        reader = threading.Thread(target=handshake, daemon=True)
        reader.start()
        try:
            if not ready.wait(timeout):
                raise TimeoutError("Waiting for mobile writer")
            if reply[0] != b"locked" or process.poll() is not None:
                raise RuntimeError(f"Could not take the app library lock: {reply[0]!r}")
            yield
            if process.poll() is not None:
                raise RuntimeError("Competing writer exited early")
            output, _ = process.communicate(b"release\n", timeout=timeout)
            if process.returncode or output.strip() != b"released":
                raise RuntimeError("Missing confirmation from competing writer")
        finally:
            if process.poll() is None:
                process.stdin.close()
                try:
                    process.wait(timeout=timeout)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            reader.join(timeout=timeout)


def writer_script(root):
    # Android mksh can close fd 8 across exec. Duplicate it onto stdout for toybox flock.
    lock = shlex.quote((root / ".save.lock").as_posix())
    return (f"exec 8>>{lock} || exit 1; flock -n 1 >&8 || exit 2; echo locked; "
            'read -r line && [ "$line" = release ] || exit 3; flock -u 1 >&8 && echo released')


class MobileRun:
    """Keep partial evidence if the device disappears between inputs."""
    def __init__(self, directory, platform):
        self.directory = directory
        self.platform = platform
        self.starts = []
        self.actions = []
        self.captures = {}
        self.save()

    def save(self):
        name = self.directory / "mobile-session.json"
        tmp = name.with_suffix(".tmp")
        tmp.write_text(json.dumps({"platform":self.platform, "starts":self.starts,
                                   "routed_inputs":self.actions, "screens":self.captures,
                                   "physical_present_ms":None}, indent=2) + "\n")
        tmp.replace(name)

    def started(self, target, bounds, elapsed_ms):
        if self.starts and target != self.starts[0]["target"]:
            raise ValueError("Mobile target changed during restart")
        if bounds["width"] <= 0 or bounds["height"] <= 0:
            raise ValueError("Missing mobile Shell layout")
        startup = _android_startup.get()
        if self.platform == "android" and startup is not None:
            startup.layout()
        self.starts.append({"target":target, "shell":bounds, "launch_to_probe_ms":elapsed_ms})
        self.save()

    def wait_for_motion(self, cli, until, timeout):
        # A scene query reads shared state. A snapshot also crosses the Rune
        # event loop, which can still be busy submitting its first device frame.
        start = self.starts[-1]
        start["motion_timeouts"] = 0
        before = time.monotonic()

        def probe():
            try:
                data = cli("motion", "snapshot")
            except RuntimeError as error:
                if "motion.snapshot timed out" not in str(error):
                    raise
                start["motion_timeouts"] += 1
                self.save()
                return False
            if not isinstance(data.get("presentation"), dict) or not isinstance(data.get("snapshot"), dict):
                raise ValueError("Missing mobile motion snapshot")
            return True

        until(probe, timeout)
        start["motion_probe_ms"] = round((time.monotonic() - before) * 1000)
        self.save()

    def routed(self, outcome, latency):
        self.actions.append({"id":outcome["routedPublicId"], "route":outcome["route"],
                             "scene_revision":outcome["sceneRevision"], "frame":outcome.get("frameSeq"),
                             "launch":len(self.starts), "cli_act_round_trip_ms":latency})
        self.save()

    def captured(self, name, meta):
        self.captures[name] = meta
        self.save()


class TestDevice:
    def __init__(self, args):
        self.android = bool(args.android_serial)
        if self.android:
            self.args = args
            self.tool = ["adb", "-s", args.android_serial]
            self.root = Path("files/cavetto-dev-data-foundation/apps/foundation")
            self.platform = "android"
        else:
            self.tool = ["xcrun", "simctl"]
            self.udid = args.ios_udid
            self.fresh_install = args.ios_system
            self.ios_out = args.out if self.fresh_install else None
            self.launch_number = 0
            container = self.execute("get_app_container", self.udid, PACKAGE, "data").decode().strip()
            self.root = Path(container, "Documents/cavetto-dev-host-ios-foundation/apps/foundation")
            self.platform = "ios-simulator"

    def execute(self, *args, **options):
        if not self.android and args[0] == "launch":
            # Wait for simctl itself, not EOF on a pipe a child may inherit.
            with tempfile.TemporaryFile() as output:
                subprocess.run([*self.tool, *args], stdout=output, check=True, timeout=180, **options)
                output.seek(0)
                return output.read()
        options.setdefault("timeout", 180)
        return subprocess.check_output([*self.tool, *args], **options)

    def empty(self):
        if self.android:
            return not self.execute("shell", "run-as", PACKAGE, "find", str(self.root),
                                    "-type", "f").strip()
        return not any(p.is_file() for p in self.root.rglob("*"))

    def hold_writer(self):
        if not self.android or self.execute("shell", "getprop", "ro.kernel.qemu").strip() != b"1":
            raise RuntimeError("Android contention checks require a test emulator")
        command = shlex.join(["run-as", PACKAGE, "sh", "-c", writer_script(self.root)])
        return writer_process([*self.tool, "shell", "-T", command])

    def no_files(self):
        if self.android:
            files = self.execute("shell", "run-as", PACKAGE, "find", str(self.root), "-type", "f")
            return not any(line.endswith(b".txt") for line in files.splitlines())
        return not list(self.root.rglob("*.txt"))

    def read(self, path):
        if not re.fullmatch(r"(Documents|Archive)/article-[0-9a-f]{16}\.txt", path.as_posix()):
            raise ValueError("Unexpected file receipt")
        if self.android:
            return self.execute("exec-out", "run-as", PACKAGE, "cat", str(self.root / path))
        return (self.root / path).read_bytes()

    def screenshot(self, path):
        if self.android:
            path.write_bytes(self.execute("exec-out", "screencap", "-p"))
        else:
            self.execute("io", self.udid, "screenshot", str(path))
        from PIL import Image, ImageStat
        with Image.open(path) as image:
            deviation = max(ImageStat.Stat(image.convert("RGB")).stddev)
            assert deviation > 1, "Blank screen"
            return {"width":image.width, "height":image.height, "stddev":round(deviation, 2)}

    @contextmanager
    def launch(self):
        if self.android:
            startup = _AndroidStartup(self.args)
            port = None
            attached = False
            active = _android_startup.set(startup)
            try:
                port = self.execute("forward", "tcp:0", "tcp:8787",
                                    timeout=startup.remaining()).decode().strip()
                self.execute("shell", "am", "start", "-S", "-n", PACKAGE + "/.CavettoDevActivity",
                             "--es", "framework", "foundation", "--es", "tls", "0",
                             timeout=startup.remaining())
                self.token = android_token(self.tool, PACKAGE, "foundation", False,
                                           timeout=startup.remaining())
                # The CLI reads this option immediately after entering launch().
                # Restore the configured budget before motion checks or a restart.
                self.args.device_ready_timeout = startup.remaining()
                attached = True
                yield "http://127.0.0.1:" + port
            except (TimeoutError, subprocess.TimeoutExpired) as error:
                if startup.observed:
                    raise
                if not attached:
                    raise TimeoutError("Android startup timed out before a verified control session attached") from error
                raise TimeoutError("Android control attached but no first frame layout was confirmed in time") from error
            finally:
                _android_startup.reset(active)
                self.args.device_ready_timeout = startup.timeout
                if port:
                    self.execute("forward", "--remove", "tcp:" + port)
        else:
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                listen = "127.0.0.1:" + str(sock.getsockname()[1])
            self.token = session_token()
            env = dict(control_env(), SIMCTL_CHILD_CAVETTO_FRAMEWORK="foundation",
                       SIMCTL_CHILD_CAVETTO_LISTEN=listen, SIMCTL_CHILD_CAVETTO_TLS="0",
                       SIMCTL_CHILD_CAVETTO_DEV_RUNTIME_TOKEN=self.token)
            previous = getattr(self, "pid", None)
            if self.fresh_install:
                if __package__:
                    from .ios_simulator import launched
                else:
                    from ios_simulator import launched
                self.launch_number += 1
                directory = self.ios_out / f"ios-launch-{self.launch_number}"
                with launched(self.udid, PACKAGE, directory, env, previous=previous) as self.pid:
                    yield "http://" + listen
                return
            flags = ["--terminate-running-process"]
            try:
                launch = self.execute("launch", *flags, self.udid, PACKAGE, env=env)
            except subprocess.TimeoutExpired:
                print(f"simctl launch timed out for {PACKAGE} on {self.udid}; retrying once", flush=True)
                subprocess.run([*self.tool, "terminate", self.udid, PACKAGE], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                subprocess.run([*self.tool, "bootstatus", self.udid, "-b"], check=False, timeout=60)
                time.sleep(2)
                self.token = session_token()
                env["SIMCTL_CHILD_CAVETTO_DEV_RUNTIME_TOKEN"] = self.token
                launch = self.execute("launch", "--terminate-running-process", self.udid, PACKAGE, env=env)
            self.pid = simulator_pid(launch, PACKAGE)
            if previous == self.pid:
                raise RuntimeError("Cold launch reused the running simulator process")
            print(f"Simulator launched {PACKAGE} with PID {self.pid}", flush=True)
            yield "http://" + listen

    def verify_ios_lifecycle(self, query, until, title, out):
        """Exercise an actual app switch in a fresh Simulator. No OS touch claim."""
        if self.android:
            raise RuntimeError("Expected iOS Simulator")
        before, resumed = out / "ios-before.png", out / "ios-resumed.png"
        self.screenshot(before)
        other = "com.apple.Preferences"
        simulator_pid(self.execute("launch", self.udid, other), other)
        try:
            with tempfile.TemporaryDirectory() as directory:
                def changed():
                    frame = Path(directory, "current.png")
                    frame.unlink(missing_ok=True)
                    self.execute("io", self.udid, "screenshot", str(frame))
                    diff = screen_difference(before, frame)
                    return diff if diff > 5 else None
                away_delta = until(changed, 20)
        finally:
            pid = simulator_pid(self.execute("launch", self.udid, PACKAGE), PACKAGE)
        if self.pid != pid:
            raise RuntimeError("Unexpected process restart during app switch")

        def returned():
            resumed.unlink(missing_ok=True)
            self.execute("io", self.udid, "screenshot", str(resumed))
            diff = screen_difference(before, resumed)
            return {"delta":diff} if diff < min(2.0, away_delta / 3) else None

        back = until(returned, 20)
        until(lambda: (query("article-title") or {}).get("name") == title, 20)
        return {"input":"Dev CLI host_input", "background_resume":"same process",
                "away_mean_delta":round(away_delta, 3), "resumed_mean_delta":round(back["delta"], 3)}

    def foreground(self):
        status = self.execute("shell", "dumpsys", "window", "displays").decode(errors="replace")
        focused = [line for line in status.splitlines() if "mCurrentFocus=" in line]
        if not focused:
            status = self.execute("shell", "dumpsys", "window").decode(errors="replace")
            focused = [line for line in status.splitlines() if "mCurrentFocus=" in line]
        if not focused:
            raise RuntimeError("Could not determine foreground window")
        return any(PACKAGE + "/" in line for line in focused)

    def verify_android_lifecycle(self, query, until, titles, out):
        """System input on the disposable emulator, separate from Dev CLI clicks."""
        if not self.android or self.execute("shell", "getprop", "ro.kernel.qemu").strip() != b"1":
            raise RuntimeError("The Android system flow requires an emulator")
        until(self.foreground, 20)
        density = self.execute("shell", "wm", "density").decode()
        pid = self.execute("shell", "pidof", PACKAGE).strip()
        assert pid, "No Cavetto process"
        points = []

        def tap(name, expected):
            target = until(lambda: query(name))
            x, y = tap_point(target["bounds"], density)
            assert self.foreground(), "Cavetto lost focus"
            self.execute("shell", "input", "tap", str(x), str(y))
            until(lambda: (query("article-title") or {}).get("name") == expected, 15)
            points.append({"id":name, "x":x, "y":y})

        tap("article-next", titles[1])
        self.screenshot(out / "android-touch.png")
        self.execute("shell", "input", "keyevent", "KEYCODE_HOME")
        until(lambda: not self.foreground(), 15)
        self.execute("shell", "am", "start", "-W", "-n", PACKAGE + "/.CavettoDevActivity")
        until(self.foreground, 20)
        assert self.execute("shell", "pidof", PACKAGE).strip() == pid, "Unexpected process restart"
        until(lambda: (query("article-title") or {}).get("name") == titles[1], 15)
        self.screenshot(out / "android-resumed.png")

        def width():
            shell = query("cavetto-shell")
            return shell["bounds"]["width"] if shell else None

        before = until(width)
        previous = rotation_state(self.execute("shell", "wm", "user-rotation").decode())
        try:
            # Launch on a standard portrait phone AVD. Wait for the rendered
            # Shell width, independent of whether Android returned from wm.
            self.execute("shell", "wm", "user-rotation", "lock", "1")
            def rotated():
                current = width()
                return current if current and current > before + 1 else None
            landscape = until(rotated, 20)
            until(lambda: (query("article-title") or {}).get("name") == titles[1])
            self.screenshot(out / "android-landscape.png")
            self.execute("shell", "wm", "user-rotation", "lock", "0")
            until(lambda: abs((width() or 0) - before) < 1, 20)
        finally:
            self.execute("shell", "wm", "user-rotation", *previous)
        until(lambda: abs((width() or 0) - before) < 1, 20)
        tap("article-prev", titles[0])
        return {"input":"adb input tap", "points":points, "background_resume":"same process",
                "portrait_width":before, "landscape_width":landscape, "orientation_restored":True}
