"""Run from the patched Cavetto checkout with the normal verified FFmpeg cache.

Use Python 3.12+ in an MSVC developer shell with the same sh, awk and make
as the failing job. Linux x64 runs a separate GCC check of the same objects.
No downloads, installation, published cache entries or Cargo build.
"""
import os
from pathlib import Path
import platform
import subprocess
import sys
import tarfile
import tempfile

sys.path.insert(0, str(Path.cwd()))
from tools import build_media as media

if platform.machine().lower() not in {"x86_64", "amd64"}:
    raise SystemExit("This repro is for x64")
if sys.platform == "win32":
    triple = "x86_64-pc-windows-msvc"
elif sys.platform == "linux":
    triple = "x86_64-unknown-linux-gnu"
else:
    raise SystemExit("Expected Windows or Linux")
target = media.select_target(triple, triple)
cache = media.cache_dir()
archive = media.fetch(cache, media.ARCHIVE, offline=True)
objects = ["libavformat/av1.o", "libavformat/allformats.o"]
with tempfile.TemporaryDirectory(dir=cache) as directory:
    with tarfile.open(archive, "r:xz") as source:
        source.extractall(directory, filter="data")
    root = Path(directory) / media.FFMPEG
    media.run(["sh", "./configure", "--prefix=install", *media.COMMON, *target.flags], cwd=root)
    media.validate_components(root, target)
    flags = media.msvc_makefiles(root) if target.msvc else []
    make = ["make", *flags, "-j2", "V=1", *objects]
    if target.msvc:
        dry = subprocess.check_output([*make, "-n"], cwd=root)
        for obj in objects:
            if f"awk -v obj={obj} -f cavetto-msvc.awk".encode() not in dry:
                raise RuntimeError(f"Missing file-based dependency scan for {obj}")
    media.run(make, cwd=root)
    for obj in objects:
        path = root / obj
        dep = path.with_suffix(".d").read_bytes()
        if not path.stat().st_size or (obj + ":").encode() not in dep:
            raise RuntimeError("Expected a compiled object with dependencies for " + obj)
        if target.msvc and b"\\" in dep:
            raise RuntimeError("Unnormalized header path for " + obj)
        print(triple, obj, "object bytes", path.stat().st_size, "dependency bytes", len(dep))
