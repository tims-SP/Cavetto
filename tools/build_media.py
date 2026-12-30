#!/usr/bin/env python3
"""Build the embedded video decoder from pinned, unmodified source.

Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
The native Cargo build and the Web worker both consume this configuration.
Only this program downloads dependencies. Playback has no URL protocols.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
NATIVE = ROOT / "crates" / "cavetto-host-video" / "native"
FFMPEG = "ffmpeg-8.1.4"
ARCHIVE = f"{FFMPEG}.tar.xz"
AUDIO = "miniaudio.h"
PINS = {
    ARCHIVE: (f"https://ffmpeg.org/releases/{ARCHIVE}",
              "8155bdaf6640bfcec206d543a152832d1737a225eb64edf7d9e4f912f0f04bac"),
    AUDIO: ("https://raw.githubusercontent.com/mackron/miniaudio/0.11.23/miniaudio.h",
            "7e4f3f13c8fe66df2080ac3dd12a89193e3c2463cb7f067c798abd7331cd8ee6"),
}
LIBS = ("avformat", "avcodec", "swresample", "swscale", "avutil")
EXPORTS = ("open", "close", "next", "seek", "duration_us", "has_audio", "pts_us",
           "video_end_us", "data", "len", "width", "height")
# Keep one format/codec list for every target. No file, network, playlist or
# dynamic plugin fallback. A consumer only supplies already authorized bytes.
COMMON = (
    "--disable-everything", "--disable-autodetect", "--disable-network", "--disable-protocols",
    "--disable-devices", "--disable-doc", "--disable-programs", "--disable-debug",
    "--disable-iconv", "--disable-bzlib", "--disable-zlib", "--disable-lzma",
    "--disable-avdevice", "--disable-avfilter", "--disable-shared", "--enable-static",
    "--enable-pic", "--enable-small", "--disable-x86asm", "--disable-inline-asm",
    "--disable-pthreads", "--disable-w32threads", "--disable-symver", "--enable-swscale",
    "--enable-swresample", "--enable-avformat", "--enable-avcodec", "--enable-avutil",
    "--enable-demuxer=mov,matroska",
    "--enable-decoder=h264,mpeg4,hevc,vp8,vp9,aac,opus,vorbis,mp3,flac,pcm_s16le,pcm_s24le",
    "--enable-parser=aac,h264,hevc,mpeg4video,vp8,vp9,opus,vorbis,mpegaudio,flac",
)
WASM = "wasm32-wasip1"


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def cache_dir() -> Path:
    base = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    return Path(os.environ.get("CAVETTO_MEDIA_CACHE") or base / "cavetto" / "media").resolve()


def fetch(cache: Path, name: str, offline: bool) -> Path:
    if name not in PINS:
        raise ValueError("Unrecognized media source")
    url, expected = PINS[name]
    if not url.startswith("https://"):
        raise ValueError("Media sources require HTTPS")
    path = cache / expected / name
    if path.parent.is_symlink():
        raise ValueError("Media source directory must not be a symlink")
    if path.is_symlink() or path.exists():
        if path.is_symlink() or not path.is_file() or digest(path) != expected:
            raise ValueError(f"Media source failed SHA-256 verification: {path}")
        return path
    if offline:
        raise ValueError(f"Missing verified media source {path}. Preload with tools/build_media.py fetch")
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    print(f"Fetching {url}", file=sys.stderr)
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        dest = Path(tmp) / name
        request = Request(url, headers={"User-Agent": "Cavetto media dependency builder"})
        with urlopen(request, timeout=120) as source, dest.open("xb") as out:
            if not source.geturl().startswith("https://"):
                raise ValueError("Media downloads require HTTPS")
            while chunk := source.read(1024 * 1024):
                if out.tell() + len(chunk) > 32 * 1024 * 1024:
                    raise ValueError("Media source exceeded its size limit")
                out.write(chunk)
        if digest(dest) != expected:
            raise ValueError(f"Media source failed SHA-256 verification: {url}")
        os.replace(dest, path)
    return path


def run(command, *, cwd=None):
    # SDK and host include paths must never mix (notably glibc with WASI).
    env = os.environ.copy()
    for key in ("CPATH", "C_INCLUDE_PATH", "CPLUS_INCLUDE_PATH", "LIBRARY_PATH",
                "MAKEFLAGS", "MFLAGS", "CFLAGS", "CPPFLAGS", "LDFLAGS", "PKG_CONFIG_PATH"):
        env.pop(key, None)
    subprocess.run(list(map(str, command)), check=True, cwd=cwd, env=env, stdout=sys.stderr)


@dataclass(frozen=True)
class Target:
    triple: str
    compiler: str
    flags: tuple[str, ...]
    in_tree: bool = False

    @property
    def msvc(self):
        return self.triple.endswith("-windows-msvc")

    def key(self):
        key = {"schema": 1, "target": self.triple, "compiler": self.compiler,
               "ffmpeg_sha256": PINS[ARCHIVE][1], "configure": list(COMMON + self.flags)}
        if self.in_tree:
            key["source_path"] = "."
        return key

    def archive(self, lib):
        return f"{lib}.lib" if self.msvc else f"lib{lib}.a"


def llvm_options(binary: Path):
    return tuple(f"--{name}={binary / ('llvm-' + name)}" for name in ("ar", "ranlib", "nm", "strip"))


def select_target(triple: str, host: str | None = None) -> Target:
    arch = triple.split("-")[0]
    if triple == WASM:
        sdk = os.environ.get("WASI_SDK_PATH")
        if not sdk:
            raise ValueError("WASI_SDK_PATH is required to build the video Worker")
        binary = Path(sdk).resolve() / "bin"
        cc = str(binary / "wasm32-wasip1-clang")
        return Target(triple, cc, (
            "--disable-asm", "--disable-runtime-cpudetect", "--arch=wasm32", "--target-os=none",
            "--enable-cross-compile", f"--cc={cc}", *llvm_options(binary),
            "--extra-cflags=-Wno-deprecated-declarations"), in_tree=True)
    if arch not in ("x86_64", "aarch64", "i686", "armv7"):
        raise ValueError(f"Unsupported media architecture {arch}")
    ffarch = {"i686": "x86", "armv7": "arm"}.get(arch, arch)
    if "-android" in triple:
        ndk = os.environ.get("ANDROID_NDK_HOME") or os.environ.get("ANDROID_NDK_ROOT")
        if not ndk:
            raise ValueError("Android media requires ANDROID_NDK_HOME")
        tag = {"Darwin": "darwin-x86_64", "Linux": "linux-x86_64"}.get(platform.system())
        if not tag:
            raise ValueError("Use a Linux or macOS NDK build host")
        tool = Path(ndk).resolve() / "toolchains/llvm/prebuilt" / tag / "bin"
        prefix = "armv7a-linux-androideabi" if arch == "armv7" else f"{arch}-linux-android"
        api = os.environ.get("CAVETTO_ANDROID_API", "31")
        if not api.isdecimal() or int(api) < 21:
            raise ValueError("Invalid Android API level")
        cc = str(tool / f"{prefix}{api}-clang")
        return Target(triple, cc, ("--enable-cross-compile", "--target-os=android", f"--arch={ffarch}",
                                   f"--cc={cc}", *llvm_options(tool), "--enable-pthreads"))
    if "-apple-" in triple:
        simulator = triple.endswith("-sim") or arch == "x86_64" and "-ios" in triple
        sdk = ("iphonesimulator" if simulator else "iphoneos") if "-ios" in triple else "macosx"
        sysroot = subprocess.check_output(["xcrun", "--sdk", sdk, "--show-sdk-path"], text=True).strip()
        cc = subprocess.check_output(["xcrun", "--sdk", sdk, "--find", "clang"], text=True).strip()
        cpu = "arm64" if arch == "aarch64" else arch
        abi = "ios" if sdk != "macosx" else "macos"
        version = os.environ.get("IPHONEOS_DEPLOYMENT_TARGET" if abi == "ios"
                                 else "MACOSX_DEPLOYMENT_TARGET") or ("13.0" if abi == "ios" else "11.0")
        target = f"-target {cpu}-apple-{abi}{version}" + ("-simulator" if simulator else "")
        return Target(triple, cc, ("--enable-cross-compile", "--target-os=darwin", f"--arch={ffarch}",
                                   f"--sysroot={sysroot}", f"--cc={cc}", f"--extra-cflags={target}",
                                   f"--extra-ldflags={target}", "--enable-pthreads"), in_tree=abi == "macos")
    if "-windows-" in triple:
        if triple.endswith("-msvc"):
            return Target(triple, "cl", ("--toolchain=msvc", f"--arch={ffarch}", "--target-os=win32",
                                         "--enable-w32threads"), in_tree=True)
        if triple.endswith("-gnu"):
            prefix = (f"--cross-prefix={arch}-w64-mingw32-", "--enable-cross-compile") if host != triple else ()
            return Target(triple, "gcc", (*prefix, f"--arch={ffarch}", "--target-os=mingw32",
                                          "--enable-w32threads"))
    if "-linux-" in triple and host == triple:
        return Target(triple, "gcc", ("--enable-pthreads",), in_tree=True)
    raise ValueError(f"No media toolchain for {triple} on {host}")


def validate_components(build: Path, target: Target):
    settings = {}
    for name in ("config.h", "config_components.h"):
        text = (build / name).read_text("utf-8")
        settings.update(re.findall(r"^#define (\w+) ([01])$", text, re.M))
    required = {"CONFIG_STATIC", "CONFIG_SAFE_BITSTREAM_READER", "CONFIG_MOV_DEMUXER",
                "CONFIG_MATROSKA_DEMUXER", "CONFIG_SWSCALE", "CONFIG_SWRESAMPLE"}
    for option in COMMON:
        if option.startswith("--enable-decoder="):
            required.update(f"CONFIG_{name.upper()}_DECODER" for name in option.split("=")[1].split(","))
    if target.triple != WASM:
        required.add("HAVE_THREADS")
    forbidden = {"CONFIG_GPL", "CONFIG_NONFREE", "CONFIG_VERSION3", "CONFIG_SHARED", "CONFIG_NETWORK"}
    bad = {key for key in required if settings.get(key) != "1"}
    bad.update(key for key in forbidden if settings.get(key) != "0")
    for key, value in settings.items():
        if value == "1" and key.endswith(("_PROTOCOL", "_DEMUXER", "_ENCODER", "_MUXER")) and key not in required:
            bad.add(key)
    if bad:
        raise ValueError("Unexpected FFmpeg configuration: " + ", ".join(sorted(bad)))


def receipt(root: Path, target: Target):
    paths = [root / "lib" / target.archive(lib) for lib in LIBS]
    paths.extend((root / "include").rglob("*.h"))
    paths.append(root / "COPYING.LGPLv2.1")
    if not (root / "include/libavformat/avformat.h").is_file():
        raise ValueError("Incomplete FFmpeg headers")
    for p in paths:
        if p.resolve() != p or not p.is_file():
            raise ValueError(f"Invalid FFmpeg output {p}")
    return {"target": target.key(), "files": {str(p.relative_to(root)): digest(p) for p in paths}}


def destination(cache: Path, target: Target):
    key = json.dumps(target.key(), sort_keys=True).encode()
    return cache / target.triple / hashlib.sha256(key).hexdigest()


def publish(build: Path, source: Path, target: Target, root: Path):
    validate_components(build, target)
    output = build / "install"
    shutil.copyfile(source / "COPYING.LGPLv2.1", output / "COPYING.LGPLv2.1")
    data = receipt(output, target)
    (output / "receipt.json").write_text(json.dumps(data, sort_keys=True, indent=2), encoding="utf-8")
    root.parent.mkdir(parents=True, exist_ok=True)
    try:
        output.rename(root)
    except OSError:
        # Another complete build can win the rename race. Verify it below.
        if not root.exists():
            raise


def msvc_makefiles(build: Path):
    # Native Windows make can collapse the backslash pair in FFmpeg's
    # inline awk regex. Keep the program out of the shell command line.
    (build / "cavetto-msvc.awk").write_text(
        r'/including/ { sub(/^.*file: */, ""); sub(/\r$/, ""); gsub(/\\/, "/"); if (!/ /) print obj ":", $0 }' + "\n",
        encoding="ascii", newline="\n")
    # Only replace dependency recipes that use cl's -showIncludes. Keep
    # configure's tool and flags, including distinct host/assembler choices.
    (build / "cavetto-msvc.mak").write_text("".join(
        f"ifneq (,$(findstring -showIncludes,$({tool}DEP_FLAGS)))\n"
        f"{tool}DEP = $(DEP$(1)) $(DEP$(1)FLAGS) $($(1)DEP_FLAGS) $< 2>&1 "
        "| awk -v obj=$@ -f cavetto-msvc.awk > $(@:.o=.d)\n"
        "endif\n"
        for tool in ("CC", "CXX", "HOSTCC", "AS")
    ), encoding="ascii", newline="\n")
    return ["-f", "Makefile", "-f", "cavetto-msvc.mak"]


def library(cache, target, archive, jobs):
    root = destination(cache, target)
    if not root.exists():
        with tempfile.TemporaryDirectory(dir=cache) as tmp:
            with tarfile.open(archive, "r:xz") as source:
                source.extractall(tmp, filter="data")
            src = Path(tmp) / FFMPEG
            # FFmpeg rejects out-of-tree source paths with whitespace. Keep
            # MSYS drive letters and desktop cache paths out of configure,
            # make recipes and __FILE__ by using the disposable extraction.
            build = src if target.in_tree else Path(tmp) / "build"
            if not target.in_tree:
                build.mkdir()
            prefix = "install" if target.in_tree else (build / "install").as_posix()
            configure = "./configure" if target.in_tree else src / "configure"
            run(["sh", configure, f"--prefix={prefix}", *COMMON, *target.flags], cwd=build)
            validate_components(build, target)
            makefiles = msvc_makefiles(build) if target.msvc else []
            run(["make", *makefiles, f"-j{jobs}", "install-libs", "install-headers"], cwd=build)
            publish(build, src, target, root)
    if json.loads((root / "receipt.json").read_text("utf-8")) != receipt(root, target):
        raise ValueError(f"Changed FFmpeg cache at {root}")
    return root


def link_worker(out: Path, root: Path, target: Target):
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as temp:
        wasm = Path(temp) / out.name
        run([target.compiler, "-std=c11", "-O2", "-mexec-model=reactor", "-I", root / "include",
             NATIVE / "decoder.c", NATIVE / "convert.c",
             *(root / "lib" / target.archive(lib) for lib in LIBS), "-lwasi-emulated-process-clocks",
             "-Wl,--strip-all", "-Wl,-z,stack-size=2097152", "-Wl,--max-memory=268435456",
             *(f"-Wl,--export=cv_{name}" for name in EXPORTS), "-o", wasm])
        license_path = wasm.with_suffix(".LICENSE.txt")
        shutil.copyfile(root / "COPYING.LGPLv2.1", license_path)
        notice = wasm.with_suffix(".RELINK.txt")
        url, sha = PINS[ARCHIVE]
        notice.write_text(
            f"Cavetto video uses {FFMPEG}, unmodified, under LGPL 2.1 or later.\n"
            f"Source: {url}\nSHA-256: {sha}\n"
            "Replace the WebAssembly file independently of the application.\n"
            "With the corresponding Cavetto source, Python 3.11+, GNU make and WASI SDK 35, "
            "set WASI_SDK_PATH to the SDK root. Run python3 tools/build_media.py fetch, then "
            "python3 tools/build_media.py wasm --offline --out cavetto_video.wasm.\n"
            "For a modified library, build the replacement using the configuration below and "
            "point the linker inputs in tools/build_media.py link_worker to its headers and archives. "
            "The bridge sources are crates/cavetto-host-video/native/{decoder.c,convert.c,decoder.h,internal.h,orientation.h}.\n"
            + " ".join(COMMON + tuple(flag.replace(os.environ["WASI_SDK_PATH"], "$WASI_SDK_PATH")
                                      for flag in target.flags)) + "\n", encoding="utf-8")
        for p in (license_path, notice, wasm):
            os.replace(p, out.parent / p.name)


def notices(out: Path, archive: Path, audio: Path):
    """Emit notices from the same digest-checked sources used by Cargo."""
    with tarfile.open(archive, "r:xz") as source:
        license_text = source.extractfile(f"{FFMPEG}/COPYING.LGPLv2.1").read()
    header = audio.read_text("utf-8")
    start = header.rindex("ALTERNATIVE 2 - MIT No Attribution")
    mit = header[start:header.index("*/", start)]
    url, sha = PINS[ARCHIVE]
    notice = (
        f"Cavetto links {FFMPEG} statically, unmodified, under LGPL 2.1 or later.\n"
        "FFmpeg is copyright the FFmpeg developers. See FFmpeg.LICENSE.txt.\n"
        "You may modify the libraries and reverse engineer for debugging those modifications.\n"
        f"FFmpeg source: {url}\nSHA-256: {sha}\n"
        f"miniaudio 0.11.23 source: {PINS[AUDIO][0]}\nSHA-256: {PINS[AUDIO][1]}\n"
        "To relink, use the corresponding Cavetto source and the build instructions for the target desktop. "
        "Run python3 tools/build_media.py fetch. To use modified FFmpeg, replace the "
        "archive and its expected SHA-256 in tools/build_media.py (PINS) in your local "
        f"copy, preserving the {FFMPEG}/ source layout. Place that archive at "
        "$CAVETTO_MEDIA_CACHE/<new-sha256>/" + ARCHIVE + ". Set CAVETTO_MEDIA_OFFLINE=1. "
        "Rebuild with cargo build --locked --release -p cavetto-dev-host "
        "--bin cavetto --no-default-features --features bundled-desktop. "
        "Cargo runs crates/cavetto-host-video/build.rs and links the new archives.\n"
        "Shared FFmpeg configuration: " + " ".join(COMMON) + "\n"
        "Platform flags: see select_target() in tools/build_media.py.\n"
    )
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        for name, data in (("FFmpeg.LICENSE.txt", license_text),
                           ("FFmpeg.RELINK.txt", notice.encode()),
                           ("miniaudio.LICENSE.txt", mit.encode())):
            path = Path(tmp) / name
            path.write_bytes(data)
            os.replace(path, out / name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("fetch", "native", "wasm", "notices"))
    parser.add_argument("--out", type=Path)
    parser.add_argument("--target")
    parser.add_argument("--host")
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    offline = args.offline or os.getenv("CAVETTO_MEDIA_OFFLINE") == "1" or os.getenv("CARGO_NET_OFFLINE") == "true"
    if args.mode == "native" and not (args.target and args.host):
        parser.error("native requires --target and --host")
    if args.mode == "wasm" and (not args.out or args.out.suffix != ".wasm"):
        parser.error("wasm requires --out <file.wasm>")
    cache = cache_dir()
    archive = fetch(cache, ARCHIVE, offline)
    if args.mode != "wasm":
        audio = fetch(cache, AUDIO, offline)
    if args.mode == "notices":
        if not args.out:
            parser.error("notices requires --out <dir>")
        notices(args.out, archive, audio)
        return
    if args.mode == "fetch":
        return
    target = select_target(WASM if args.mode == "wasm" else args.target, args.host)
    root = library(cache, target, archive, max(1, args.jobs))
    if args.mode == "wasm":
        link_worker(args.out, root, target)
    else:
        print(root)
        print(audio.parent)


if __name__ == "__main__":
    main()
