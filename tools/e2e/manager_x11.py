"""Drive the release application with XTEST and a real GTK portal, without a control server."""
from contextlib import ExitStack, contextmanager, suppress
import io
import os
from pathlib import Path
import re
import shutil
import subprocess

from PIL import Image, ImageOps

from project_sdk import require, until
from project_x11 import X11, desktop, ocr


PORTAL_HINT = ("Install xdg-desktop-portal and xdg-desktop-portal-gtk with their runtime "
               "dependencies or pass --portal-prefix pointing at the prefix with libexec and share.")


def portal_services(prefix):
    """Check the actual portal executables and the GTK backend before starting the SDK."""
    require((prefix / "share/xdg-desktop-portal/portals/gtk.portal").is_file(),
            "GTK portal registration is missing. " + PORTAL_HINT)
    require(shutil.which("gdbus"), "Install gdbus (libglib2.0-bin) to check the FileChooser portal")
    services = []
    for service, bus in (
        ("xdg-permission-store", "org.freedesktop.impl.portal.PermissionStore"),
        ("xdg-desktop-portal-gtk", "org.freedesktop.impl.portal.desktop.gtk"),
        ("xdg-desktop-portal", "org.freedesktop.portal.Desktop"),
    ):
        roots = [prefix / directory / service for directory in ("libexec", "lib/xdg-desktop-portal", "lib")]
        executable = next((p for p in roots if p.is_file() and os.access(p, os.X_OK)), None)
        executable = executable or shutil.which(service)
        require(executable, f"Missing {service}. " + PORTAL_HINT)
        services.append((service, executable, bus))
    return services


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
    providers = portal_services(prefix)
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
        for service, executable, bus in providers:
            process = services.enter_context(running([executable], root, env))
            result = subprocess.run(["gdbus", "wait", "--session", "--timeout", "40", bus],
                                    env=env, timeout=45, capture_output=True)
            require(result.returncode == 0 and process.poll() is None,
                    f"Failed to start {service} in the X11 session. " + PORTAL_HINT)
        methods = subprocess.check_output(
            ["gdbus", "introspect", "--session", "--dest", "org.freedesktop.portal.Desktop",
             "--object-path", "/org/freedesktop/portal/desktop"], env=env, timeout=15, text=True)
        require("interface org.freedesktop.portal.FileChooser" in methods,
                "No system FileChooser on the isolated bus. " + PORTAL_HINT)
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


def scroll_actions(window, *, up=False):
    """Use the mouse wheel to reach actions beyond the visible area."""
    window.active()
    window.command("mousemove", "--window", window.wid, 174, 425,
                   "click", "--repeat", 6, "--delay", 100, 4 if up else 5)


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


def _cancel_button(image, env):
    # GTK deployments can have a header bar or a bottom action row.
    # Read only the controls, never the filenames in the main list.
    for edge in (0, image.height - 84):
        strip = image.crop((0, edge, image.width, edge + 84))
        enlarged = strip.resize((2 * strip.width, 2 * strip.height))
        for mode in (11, 6):
            point = text_point(enlarged, "Cancel", env, mode=mode)
            if point:
                return point[0] // 2, edge + point[1] // 2


def choose(window, title, path, *, cancel_button=False):
    """Only type a test path after the expected GTK chooser owns focus. No chooser screenshots."""
    require(not cancel_button or path is None, "Cannot both cancel and select a file")

    def active_picker():
        # xfwm4 can briefly have no active client while mapping a dialog.
        with suppress(subprocess.CalledProcessError):
            wid = window.command("getactivewindow")
            if wid != window.wid and window.command("getwindowname", wid).startswith(title):
                return wid

    def returned():
        with suppress(subprocess.CalledProcessError):
            return window.command("getactivewindow") == window.wid

    wid = until(active_picker, title, timeout=40)
    if cancel_button:
        # Escape may close GTK with a generic incomplete response. Click
        # the rendered Cancel action for an unambiguous user cancellation.
        def locate():
            require(window.command("getactivewindow") == wid, "File chooser lost focus")
            raw = subprocess.check_output(["import", "-window", wid, "png:-"],
                                          env=window.env, timeout=20)
            with Image.open(io.BytesIO(raw)) as picker:
                return _cancel_button(picker, window.env)

        x, y = until(locate, "Cancel button in GTK", timeout=45)
        require(window.command("getactivewindow") == wid, "File chooser lost focus")
        window.command("mousemove", "--window", wid, x, y, "click", 1)
    elif path is None:
        window.command("key", "Escape")
    else:
        require(shutil.which("xclip"), "Install xclip to check the GTK file entry on X11")
        window.command("key", "--clearmodifiers", "ctrl+l")
        require(window.command("getactivewindow") == wid, "File chooser lost focus")
        window.command("key", "--clearmodifiers", "ctrl+a")
        window.command("type", "--clearmodifiers", "--delay", 20, "--", str(path))

        # Tesseract can read Journal 1 as Journal l. Select the actual entry
        # on this private X11 display and compare the entire path in memory.
        # PRIMARY is the current selection, not the user's clipboard.
        require(window.command("getactivewindow") == wid, "File chooser lost focus")
        window.command("key", "--clearmodifiers", "ctrl+a")

        # During autocomplete GTK can swallow Return. Require the same exact
        # selection across successive polls before submitting it.
        matched = False

        def entered():
            nonlocal matched
            require(window.command("getactivewindow") == wid, "File chooser lost focus")
            selected = subprocess.run(["xclip", "-selection", "primary", "-out"],
                                      env=window.env, capture_output=True, timeout=5)
            previous = matched
            matched = selected.returncode == 0 and selected.stdout == os.fsencode(path)
            return previous and matched

        until(entered, "selected test filename in GTK", timeout=45)
        require(window.command("getactivewindow") == wid, "File chooser lost focus")
        window.command("key", "End")
        require(window.command("getactivewindow") == wid, "File chooser lost focus")
        window.command("key", "Return")
    until(returned, "File chooser returned", timeout=45)


def manager_buttons(image, *, min_width=72, height_range=(35, 40)):
    """Find solid rounded action surfaces at the managed 1x scale, without hard-coded positions."""
    gray = image.convert("L")
    raw, width, height = gray.tobytes(), gray.width, gray.height
    require(min_width >= 24 and 12 <= height_range[0] <= height_range[1], "Invalid button dimensions")
    runs = re.compile(rb"(.)\1{" + str(min_width - 18).encode() + rb",}", re.DOTALL)

    # A narrow window can have one button occupying most of a row.
    # Limit the vertical scan of cards and backgrounds to one pixel
    # beyond the tallest action we can accept.
    def span(probe, top, bottom, shade):
        while top > 0 and bottom - top <= height_range[1] and raw[(top - 1) * width + probe] == shade:
            top -= 1
        while bottom < height and bottom - top <= height_range[1] and raw[bottom * width + probe] == shade:
            bottom += 1
        return top, bottom

    found = []
    for y in range(height):
        row = raw[y * width:(y + 1) * width]
        for run in runs.finditer(row):
            x, end = run.span()
            shade = row[x]
            if shade < 26 or end - x == width or any(a <= x < c and b <= y < d for a, b, c, d in found):
                continue
            # At the outer end of a wide uninterrupted run, measure the
            # vertical extent. Skip borders, text and the surrounding cards.
            probe = x + 2
            top, bottom = span(probe, y, y, shade)
            if not height_range[0] <= bottom - top <= height_range[1]:
                continue
            inset = (top + min(9, (bottom - top) // 4)) * width
            left = right = probe
            while left > 0 and raw[inset + left - 1] == shade:
                left -= 1
            while right < width and raw[inset + right] == shade:
                right += 1
            # A scan along a rounded corner can make a regular control
            # look compact. Measure the whole bar at its center.
            center = (left + right) // 2
            if right - left < min_width:
                continue
            top, bottom = span(center, top, bottom, shade)
            if not height_range[0] <= bottom - top <= height_range[1]:
                continue
            found.append((left, top, right, bottom))
    return sorted(found, key=lambda b: (b[1], b[0]))


def words(text):
    # OCR can join a version number to its label on a 1x surface.
    return " ".join(re.findall(r"[a-z]+|[0-9]+", text.lower()))


def has_phrase(text, expected):
    phrase = words(expected)
    return bool(phrase) and f" {phrase} " in f" {words(text)} "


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


def text_point(image, label, env, *, mode=6):
    """Locate a launch button in the original client image, even when Apps was rearranged."""
    data = ocr(image, env, mode, options=("tsv",))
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


def matches_digest(row, expected, env, *, wrapped=False):
    """Read a full SHA-256 from a captured field. Never accept a partial match."""
    require(re.fullmatch("[0-9a-f]{64}", expected), "Expected a full lowercase SHA-256")

    def digits(reading):
        # Rune's small 1x text can turn 6 into G and 5 into S in OCR.
        # Only normalize non-hex glyphs. A wrong hex digit fails the check.
        aliases = str.maketrans("ilo|gs", "110165")
        lines = ["".join(line.lower().split()).translate(aliases) for line in reading.splitlines()
                 if line.strip()]
        if wrapped:
            # At 320 px each row contains whole groups of eight hex digits.
            if len(lines) < 2 or any(len(line) % 8 for line in lines):
                return ""
        elif len(lines) != 1:
            return ""
        return "".join(lines)

    line = ImageOps.autocontrast(ImageOps.invert(row.convert("L")))
    views = [(line, 3), (line, 2), (line, 4)]
    if not wrapped:
        # The review has more padding than ink. Keep the whole line first,
        # then trim only blank margins. Tightly framed Shell text needs more zoom.
        ink = ImageOps.invert(line).getbbox()
        if ink and 2 * (ink[3] - ink[1]) < line.height:
            views = [(line, 2), (line.crop(ink), 3), (line, 3), (line, 4), (None, 3)]
        else:
            views = [(line, 3), (line, 4), (line, 2)]
    # Binarizing before enlargement can separate narrow neighboring digits.
    binary = line.point(lambda value: 255 if value > 141 else 0)
    for source, scale in (*views, (binary, 2), (binary, 3)):
        strict = source is None
        if strict:
            source = ImageOps.invert(ImageOps.autocontrast(row.convert("L")))
        enlarged = source.resize((source.width * scale, source.height * scale), Image.Resampling.LANCZOS)
        whitelist = "0123456789abcdef" if strict else "0123456789abcdefILOilo|GS"
        result = ocr(enlarged, env, 6 if wrapped else 7,
                     options=("-c", "tessedit_char_whitelist=" + whitelist))
        # The reference must not select among conflicting full readings.
        if strict:
            lines = [line for line in result.splitlines() if line.strip()]
            value = "".join(lines[0].split()) if len(lines) == 1 else ""
        else:
            value = digits(result)
        if re.fullmatch("[0-9a-f]{64}", value):
            return value == expected
    return False


def fingerprint(image, expected, env):
    # Read the actual fingerprint field at 1x scale. A title or other
    # page text must never substitute for a missing or incorrect key.
    narrow = image.size == (320, 568)
    row = image.crop((32, 218, 288, 281) if narrow else (32, 198, image.width - 32, 229))
    require(matches_digest(row, expected, env, wrapped=narrow),
            "The complete displayed publisher fingerprint could not be verified")


class Screen:
    def __init__(self, path, env, save):
        self.path, self.env, self.save = path, env, save
        self.labels = {}

    def read(self, window, name, *, conditions=(), buttons=(), missing=(), locate=None, note=False, size=None):
        last = None

        def frame():
            nonlocal last
            window.active()
            window.screenshot(self.path)
            with Image.open(self.path) as source:
                image = source.convert("RGB")
            if size is not None and image.size != size:
                return None
            pixels = image.tobytes()
            if pixels == last:
                return None
            last = pixels
            if locate:
                point = text_point(image, locate, self.env)
                # The primary action can be dark text on a light surface
                # against the dark Apps page. Whole-page OCR may omit it.
                if not point:
                    for bounds in manager_buttons(image, min_width=40, height_range=(25, 40)):
                        if words(ocr(button_text(image, bounds), self.env, 7)) == words(locate):
                            left, top, right, bottom = bounds
                            point = (left + right) // 2, (top + bottom) // 2
                            break
                if not point:
                    return None
                self.save(name, self.path)
                return point
            positions = {}
            if buttons or missing:
                for bounds in manager_buttons(image):
                    cut = button_text(image, bounds)
                    key = (cut.size, cut.tobytes())
                    if key not in self.labels:
                        self.labels[key] = words(ocr(cut, self.env, 7))
                    left, top, right, bottom = bounds
                    label = self.labels[key]
                    point = ((left + right) // 2, (top + bottom) // 2)
                    points = positions.setdefault(label, [])
                    if point not in points:
                        points.append(point)
                if not all(words(b) in positions for b in buttons) or any(words(b) in positions for b in missing):
                    return None
            readings = []
            if conditions:
                variants = [(image, 6), (image, 11)]
                if note:
                    # A short release number can merge with the edge of the
                    # full card. Re-read its actual line from the same frame.
                    subtitle = image.crop((25, 65, 260, 85)).resize((705, 60))
                    variants[:0] = [(note_card(image), 6), (subtitle, 7)]
                for pixels, mode in variants:
                    readings.append(ocr(pixels, self.env, mode))
                    if all(any(has_phrase(text, term) for text in readings) for term in conditions):
                        break
                else:
                    return None
            self.save(name, self.path)
            self.image = image
            self.positions = positions
            return True
        try:
            return until(frame, name, timeout=120)
        except TimeoutError:
            if last:
                self.save(name + "-timeout", self.path)
            raise

    def click(self, window, label, *, app_id=None):
        points = self.positions.get(words(label), [])
        if app_id is not None:
            # Read only the metadata line above each action on the 1x library
            # card. Titles are untrusted and may be identical across apps.
            def matches(point):
                _, y = point
                row = self.image.crop((34, y - 50, self.image.width - 34, y - 23))
                line = ImageOps.invert(row.convert("L")).resize((row.width * 3, row.height * 3))
                return ocr(line, self.env, 7).split()[:1] == [app_id]

            points = [point for point in points if matches(point)]
        require(len(points) == 1, f"Expected a unique {label} action for {app_id or 'the current screen'}")
        window.click(*points[0])
        return points[0]
