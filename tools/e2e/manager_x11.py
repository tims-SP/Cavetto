"""Drive the release application with XTEST and a real GTK portal, without a control server."""
from contextlib import ExitStack, contextmanager, suppress
import io
from pathlib import Path
import re
import shutil
import subprocess

from PIL import Image, ImageOps

from project_sdk import require, until
from project_x11 import X11, desktop, ocr


@contextmanager
def running(arguments, cwd, env):
    """Keep child logs private. Never copy process arguments or GTK history into a report."""
    process = subprocess.Popen(arguments, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        yield process
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


@contextmanager
def portal_desktop(root, environment, prefix):
    """Start the portal in the same isolated bus, display and HOME as the app."""
    env = dict(environment, XDG_DATA_DIRS=f"{prefix}/share:/usr/share",
               XDG_DESKTOP_PORTAL_DIR=str(prefix / "share/xdg-desktop-portal/portals"),
               XDG_CONFIG_DIRS="/etc/xdg", GTK_USE_PORTAL="0", GTK_MODULES="",
               GSETTINGS_BACKEND="memory", NO_AT_BRIDGE="1", LANG="C.UTF-8", LC_ALL="C.UTF-8",
               XDG_STATE_HOME=str(root / "state"), OMP_THREAD_LIMIT="1", LP_NUM_THREADS="2")
    env.pop("CAVETTO_DEV_HOME", None)
    with desktop(root, env) as env, ExitStack() as services:
        settings = Path(env["XDG_CONFIG_HOME"]) / "xdg-desktop-portal"
        settings.mkdir(parents=True, exist_ok=True)
        (settings / "portals.conf").write_text("[preferred]\ndefault=gtk\n")
        for service, bus in (
            ("xdg-permission-store", "org.freedesktop.impl.portal.PermissionStore"),
            ("xdg-desktop-portal-gtk", "org.freedesktop.impl.portal.desktop.gtk"),
            ("xdg-desktop-portal", "org.freedesktop.portal.Desktop"),
        ):
            roots = [prefix / directory / service for directory in ("libexec", "lib/xdg-desktop-portal", "lib")]
            executable = next((p for p in roots if p.is_file()), None) or shutil.which(service)
            require(executable, f"Install {service} or supply --portal-prefix")
            process = services.enter_context(running([executable], root, env))
            subprocess.run(["gdbus", "wait", "--session", "--timeout", "40", bus], check=True,
                           env=env, timeout=45, capture_output=True)
            require(process.poll() is None, f"Failed to start {service}")
        methods = subprocess.check_output(
            ["gdbus", "introspect", "--session", "--dest", "org.freedesktop.portal.Desktop",
             "--object-path", "/org/freedesktop/portal/desktop"], env=env, timeout=15, text=True)
        require("interface org.freedesktop.portal.FileChooser" in methods, "No system FileChooser")
        yield env


def child_window(window, executable):
    """Select a direct child client of this Cavetto ELF, never an unrelated window."""
    owner = window.command("getwindowpid", window.wid)

    def find():
        try:
            wid = window.command("getactivewindow")
            if wid == window.wid:
                return None
            pid = window.command("getwindowpid", wid)
            status = Path(f"/proc/{pid}/status").read_text().splitlines()
            parent = next(line.split()[1] for line in status if line.startswith("PPid:"))
            if parent == owner and Path(f"/proc/{pid}/exe").samefile(executable):
                return int(pid)
        except (FileNotFoundError, subprocess.CalledProcessError):
            return None

    pid = until(find, "Cavetto child window", timeout=90)
    return pid, X11(window.env, pid)


def focus(window):
    window.command("windowactivate", "--sync", window.wid)
    window.active()


@contextmanager
def app_child(owner, executable):
    """Keep the owning window alive until it has reaped the child."""
    pid, window = child_window(owner, executable)

    def close():
        focus(window)
        window.close()
        until(lambda: not Path(f"/proc/{pid}").exists(), "app child released", timeout=45)
        focus(owner)

    try:
        yield window
    except BaseException:
        with suppress(Exception):
            close()
        raise
    else:
        close()


def choose(window, title, path):
    """Only type a test path after the expected GTK chooser owns focus. No chooser screenshots."""
    def active_picker():
        wid = window.command("getactivewindow")
        if wid != window.wid and window.command("getwindowname", wid).startswith(title):
            return wid

    wid = until(active_picker, title, timeout=40)
    if path is None:
        window.command("key", "Escape")
    else:
        window.command("key", "--clearmodifiers", "ctrl+l")
        require(window.command("getactivewindow") == wid, "File chooser lost focus")
        window.command("key", "--clearmodifiers", "ctrl+a")
        window.command("type", "--clearmodifiers", "--delay", 20, "--", str(path))

        def entered():
            # GTK can consume Return while autocompleting a path. Wait for
            # the rendered basename first. Keep the absolute path in memory.
            require(window.command("getactivewindow") == wid, "File chooser lost focus")
            raw = subprocess.check_output(["import", "-window", wid, "png:-"],
                                          env=window.env, timeout=20)
            with Image.open(io.BytesIO(raw)) as picker:
                entry = picker.crop((155, 0, picker.width, 46)).convert("L")
            text = ocr(entry.resize((entry.width * 2, entry.height * 2)), window.env, 7)
            return words(path.name) in words(text)

        until(entered, "selected test filename in GTK", timeout=45)
        require(window.command("getactivewindow") == wid, "File chooser lost focus")
        window.command("key", "Return")
    until(lambda: window.command("getactivewindow") == window.wid, "File chooser returned", timeout=45)


def manager_buttons(image, *, min_width=72, height_range=(35, 40)):
    """Find solid rounded action surfaces at the managed 1x scale, without hard-coded positions."""
    gray = image.convert("L")
    raw, width, height = gray.tobytes(), gray.width, gray.height
    require(min_width >= 24 and 12 <= height_range[0] <= height_range[1], "Invalid button dimensions")
    runs = re.compile(rb"(.)\1{" + str(min_width - 18).encode() + rb",}", re.DOTALL)
    found = []
    for y in range(height):
        row = raw[y * width:(y + 1) * width]
        for run in runs.finditer(row):
            x, end = run.span()
            shade = row[x]
            if shade < 26 or end - x > width // 2 or any(a <= x < c and b <= y < d for a, b, c, d in found):
                continue
            # At the outer end of a wide uninterrupted run, measure the
            # vertical extent. Skip borders, text and the surrounding cards.
            probe = x + 2
            top = bottom = y
            while top > 0 and gray.getpixel((probe, top - 1)) == shade:
                top -= 1
            while bottom < height and gray.getpixel((probe, bottom)) == shade:
                bottom += 1
            if not height_range[0] <= bottom - top <= height_range[1]:
                continue
            inset = (top + min(9, (bottom - top) // 4)) * width
            left = right = probe
            while left > 0 and raw[inset + left - 1] == shade:
                left -= 1
            while right < width and raw[inset + right] == shade:
                right += 1
            # A scan along a rounded corner can make a regular control
            # look compact. The center must end at the same top and bottom.
            center = (left + right) // 2
            if right - left < min_width:
                continue
            if ((top > 0 and gray.getpixel((center, top - 1)) == shade)
                    or (bottom < height and gray.getpixel((center, bottom)) == shade)):
                continue
            found.append((left, top, right, bottom))
    return sorted(found, key=lambda b: (b[1], b[0]))


def words(text):
    # OCR can join a version number to its label on a 1x surface.
    return " ".join(re.findall(r"[a-z]+|[0-9]+", text.lower()))


def button_text(image, bounds):
    left, top, right, bottom = bounds
    cut = image.crop((left + 5, top + 4, right - 5, bottom - 4)).convert("L")
    if cut.getpixel((5, 3)) < 128:
        cut = ImageOps.invert(cut)
    return ImageOps.autocontrast(cut).resize((cut.width * 3, cut.height * 3), Image.Resampling.LANCZOS)


def note_card(image):
    """Enlarge the 1x SDK card, keeping the release, input and save receipt in one crop."""
    card = image.crop((28, 28, min(570, image.width - 28), min(188, image.height))).convert("L")
    if card.getpixel((4, 4)) < 128:
        card = ImageOps.invert(card)
    return ImageOps.autocontrast(card).resize((card.width * 3, card.height * 3), Image.Resampling.LANCZOS)



def text_point(image, label, env):
    """Locate a launch button in the original client image, even when Apps was rearranged."""
    data = ocr(image, env, 6, options=("tsv",))
    entries = []
    for line in data.splitlines()[1:]:
        row = line.split("\t")
        if len(row) == 12 and row[0] == "5":
            entries.append((words(row[11]), tuple(map(int, row[6:10]))))
    parts = words(label).split()
    for start in range(len(entries) - len(parts) + 1):
        group = entries[start:start + len(parts)]
        if [name for name, _ in group] == parts:
            x, y, _, h = group[0][1]
            right, top, w, _ = group[-1][1]
            if abs(top - y) < h:
                return (x + right + w) // 2, y + h // 2


def matches_digest(row, expected, env, *, text=""):
    """Read a full SHA-256 from one captured dark-theme line. Never accept a partial match."""
    require(re.fullmatch("[0-9a-f]{64}", expected), "Expected a full lowercase SHA-256")

    def matches(reading):
        # Rune's small 1x text can turn 6 into G and 5 into S in OCR.
        # Only normalize non-hex glyphs. A wrong hex digit fails the check.
        aliases = str.maketrans("ilo|gs", "110165")
        return any("".join(line.lower().split()).translate(aliases) == expected
                   for line in reading.splitlines())

    if matches(text):
        return True
    line = ImageOps.autocontrast(ImageOps.invert(row.convert("L")))
    for scale in (3, 2, 4):
        enlarged = line.resize((line.width * scale, line.height * scale), Image.Resampling.LANCZOS)
        result = ocr(enlarged, env, 7, options=("-c", "tessedit_char_whitelist=0123456789abcdefILOilo|GS"))
        if matches(result):
            return True
    return False


def fingerprint(image, text, expected, env):
    # At 1x the fingerprint occupies one line. Keep edges and nearby
    # headings out of the retry image if full-screen text was inconclusive.
    row = image.crop((32, 198, image.width - 32, 229))
    require(matches_digest(row, expected, env, text=text),
            "The complete displayed publisher fingerprint could not be verified")


class Screen:
    def __init__(self, path, env, save):
        self.path, self.env, self.save = path, env, save
        self.labels = {}

    def read(self, window, name, *, conditions=(), buttons=(), missing=(), locate=None, note=False):
        last = None

        def frame():
            nonlocal last
            window.active()
            window.screenshot(self.path)
            with Image.open(self.path) as source:
                image = source.convert("RGB")
            pixels = image.tobytes()
            if pixels == last:
                return None
            last = pixels
            if locate:
                point = text_point(image, locate, self.env)
                if not point:
                    return None
                self.save(name, self.path)
                return point
            controls = {}
            if buttons or missing:
                for bounds in manager_buttons(image):
                    cut = button_text(image, bounds)
                    key = (cut.size, cut.tobytes())
                    if key not in self.labels:
                        self.labels[key] = words(ocr(cut, self.env, 7))
                    left, top, right, bottom = bounds
                    controls[self.labels[key]] = ((left + right) // 2, (top + bottom) // 2)
                if not all(words(b) in controls for b in buttons) or any(words(b) in controls for b in missing):
                    return None
            readings = []
            if conditions:
                variants = [(image, 6), (image, 11)]
                if note:
                    variants.insert(0, (note_card(image), 6))
                for pixels, mode in variants:
                    readings.append(ocr(pixels, self.env, mode))
                    if all(any(words(term) in words(text) for text in readings) for term in conditions):
                        break
                else:
                    return None
            self.save(name, self.path)
            self.image, self.text, self.controls = image, "\n".join(readings), controls
            return True
        try:
            return until(frame, name, timeout=120)
        except TimeoutError:
            if last:
                self.save(name + "-timeout", self.path)
            raise

    def click(self, window, label):
        window.click(*self.controls[words(label)])
