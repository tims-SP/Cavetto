"""Verify the bundled Shell's displayed release identity and real launch controls."""
from pathlib import Path
import re
import shutil

from PIL import Image, ImageOps

from manager_x11 import Screen, button_text, has_phrase, manager_buttons, matches_digest, text_point, words
from project_sdk import require, sha256, until
from project_x11 import ocr


def installed_archive(files, digest):
    """Locate exactly one regular, unshared file under this disposable profile."""
    base = files / "profile" / "installed-apps" / "system" / "installs"
    matches = [p for p in base.glob("*/release-1.bin")
               if p.resolve() == p and p.is_file() and p.stat().st_nlink == 1 and sha256(p) == digest]
    require(len(matches) == 1, "Expected exactly one matching test release")
    return matches[0]


def corrupt_archive(files, digest):
    """Keep signed metadata intact and invalidate only a disposable SDK test archive."""
    path = installed_archive(files, digest)
    original = path.read_bytes()
    require(bool(original), "Cannot use an empty test release")
    altered = original[:-1] + bytes([original[-1] ^ 1])
    path.write_bytes(altered)
    require(sha256(path) != digest, "Failed to inject an archive read error")
    return path, altered


def identity_rows(image):
    """Extract complete fingerprint and package lines from the expanded dark details card."""
    gray = image.convert("L")
    width = gray.width
    rows = gray.tobytes()
    # Width and location vary with the user's window size. Identify the
    # uninterrupted dark group background above/below the expanded details.
    spans = [(run.start() % width, run.start() // width, len(run[0]))
             for run in re.finditer(rb"\x20{500,}", rows)]
    if not spans:
        return []
    left, _, size = max(spans, key=lambda item: item[2])
    edges = [y for x, y, n in spans if abs(x - left) <= 6 and n >= size - 12]
    if len(edges) < 2:
        return []
    card = gray.crop((left + 7, min(edges), left + size - 7, max(edges)))
    # Body copy and captions are muted. Only the two digest strings have
    # bright ink spanning more than 400 pixels in this 1x wide client.
    bright = card.point(lambda value: 255 if value >= 220 else 0)
    result = []
    for band in re.finditer(rb"\x01+", bytes(bright.getprojection()[1])):
        start, end = band.span()
        ink = bright.crop((0, start, card.width, end)).getbbox()
        if ink and ink[2] - ink[0] >= 400 and end - start >= 7:
            result.append(card.crop((0, max(0, start - 5), card.width, min(card.height, end + 5))))
    return result


def selected_command(pid, app_id, digest):
    """Inspect only the trusted child's identity arguments, never log the command line."""
    command = Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
    for option, expected in ((b"--app", app_id), (b"--expect-digest", digest)):
        index = command.index(option) if command.count(option) == 1 else len(command)
        require(index + 1 < len(command) and command[index + 1] == expected.encode(),
                "Launched child did not pin the exact displayed app and digest")


class ShellScreen(Screen):
    def __init__(self, project, files, env):
        self.project = project
        super().__init__(files / "latest.png", env, self.save_frame)

    def save_frame(self, name, path):
        target = self.project.output / (name + ".png")
        shutil.copyfile(path, target)
        self.project.record("frame", image=target.name, sha256=sha256(target))

    def open_apps(self, window):
        # windowsize --sync waits for the X11 dimensions, not the first
        # repaint. Require both the resized footer and the actual Apps label.
        size = (1240, 960)
        window.resize(*size)

        def ready():
            window.active()
            window.screenshot(self.path)
            with Image.open(self.path) as source:
                image = source.convert("RGB")
            if image.size != size:
                return None
            w, h = image.size
            if image.crop((w - 125, h - 48, w, h)).convert("L").getextrema()[1] < 200:
                return None
            point = text_point(image.crop((0, 0, w, 45)), "Apps", self.env)
            return point if point and w // 3 < point[0] < w // 2 else None

        x, y = until(ready, "Apps after resizing the desktop")
        self.save_frame("home", self.path)
        window.click(x, y)

    def launch_controls(self, image):
        controls = {}
        for bounds in manager_buttons(image, min_width=40, height_range=(21, 30)):
            x1, y1, x2, y2 = bounds
            if x1 <= image.width // 2 or x2 - x1 > 85:
                continue
            key = image.crop(bounds).tobytes()
            if key not in self.labels:
                self.labels[key] = words(ocr(button_text(image, bounds), self.env, 7))
            point = ((x1 + x2) // 2, (y1 + y2) // 2)
            # A rounded edge may yield multiple solid horizontal runs for
            # the same press target. Never merge different button centers.
            points = controls.setdefault(self.labels[key], [])
            if point not in points:
                points.append(point)
        return controls

    def catalog(self, window, name, *, count, present=(), absent=(), details=False):
        """Count actual Open controls and verify the corresponding visible rows."""
        last = None

        def read():
            nonlocal last
            window.active()
            window.screenshot(self.path)
            with Image.open(self.path) as source:
                image = source.convert("RGB")
            pixels = image.tobytes()
            if pixels == last:
                return False
            last = pixels
            controls = self.launch_controls(image)
            if len(controls.get("open", [])) != count:
                return False
            if details and (len(controls.get("close", [])) != 1 or len(identity_rows(image)) != 2):
                return False
            if not details and sum(len(controls.get(k, [])) for k in ("details", "close")) < count:
                return False
            # The right-hand pane and full-width warning are both relevant.
            # Exclude neighboring windows, the tab strip and the dock.
            card = image.crop((image.width // 4, 48, image.width - 10, image.height - 50))
            body = ImageOps.autocontrast(ImageOps.invert(card.convert("L")))
            missing = set(present)
            for mode in (6, 11):
                text = ocr(body, self.env, mode)
                if any(has_phrase(text, term) for term in absent):
                    return False
                missing = {term for term in missing if not has_phrase(text, term)}
                if not missing and not absent:
                    break
            if missing:
                return False
            self.save_frame(name, self.path)
            self.image = image
            self.controls = {k: v[0] for k, v in controls.items() if len(v) == 1}
            return True

        try:
            until(read, name, timeout=120)
        except TimeoutError:
            if last:
                self.save_frame(name + "-timeout", self.path)
            raise

    def identity(self, info):
        rows = identity_rows(self.image)
        require(len(rows) == 2, "Expected a complete, unobscured pair of SHA-256 values")
        for row, field in zip(rows, ("publisher", "digest")):
            require(matches_digest(row, info[field], self.env), f"Could not verify the displayed {field}")
        self.project.record("verified-on-screen", version=info["version"], publisher=info["publisher"],
                            digest=info["digest"])
