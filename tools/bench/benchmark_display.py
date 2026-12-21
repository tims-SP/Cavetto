"""Linux benchmark isolation and per-process screenshot evidence."""

from contextlib import contextmanager
from pathlib import Path
import sys
import tempfile

from PIL import Image, ImageStat

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "e2e"))
from dev_credentials import control_env
from project_x11 import desktop, X11


@contextmanager
def private_display():
    """Each run owns its Xauthority, session bus, WM, HOME and ephemeral profiles."""
    with tempfile.TemporaryDirectory(prefix="cavetto-perf-") as directory:
        env = control_env()
        env.pop("WAYLAND_SOCKET", None)
        with desktop(Path(directory), env) as session:
            yield session


def screenshot(session, pid, path, *, browser=False):
    """Exclude desktop and decorations, plus Chrome's title area, from the blank-frame check."""
    X11(session, pid).screenshot(path)
    with Image.open(path) as image:
        rgb = image.convert("RGB")
    width, height = rgb.size
    top = 80 if browser else 0
    if width < 320 or height - top < 160:
        raise ValueError(f"Expected benchmark content, got {width} x {height}")
    frame = rgb.crop((2, top + 2, width - 2, height - 2))
    deviation = round(max(ImageStat.Stat(frame).stddev), 2)
    if deviation <= 1:
        raise ValueError(f"Blank benchmark client image (stddev={deviation})")
    return {"width": width, "height": height, "max_stddev": deviation}
