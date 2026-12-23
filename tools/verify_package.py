#!/usr/bin/env python3
"""Independent binary/package verifier (R02) across Linux, Windows, macOS, iOS, Android, Web."""
import argparse
import json
import os
import plistlib
import stat
import struct
import subprocess
import tarfile
import zipfile
from pathlib import Path

if __package__:
    from .e2e.android_elf import verify_android_library
else:
    from e2e.android_elf import verify_android_library

ELF_MACHINES = {
    0x3E: "x86_64",
    0xB7: "aarch64",
}

PE_MACHINES = {
    0x8664: "x86_64",
    0xAA64: "aarch64",
}

MACHO_CPUTYPES = {
    0x01000007: "x86_64",
    0x0100000C: "arm64",
}


def inspect_elf(data: bytes) -> str:
    if len(data) < 20 or data[:4] != b"\x7fELF":
        raise ValueError("Not a valid ELF binary")
    endian = "<" if data[5] == 1 else ">"
    machine = struct.unpack(endian + "H", data[18:20])[0]
    arch = ELF_MACHINES.get(machine)
    if not arch:
        raise ValueError(f"Unsupported ELF e_machine=0x{machine:x}")
    return arch


def inspect_pe(data: bytes) -> str:
    if len(data) < 64 or data[:2] != b"MZ":
        raise ValueError("Not a valid PE executable (missing MZ)")
    pe_offset = struct.unpack("<I", data[60:64])[0]
    if len(data) < pe_offset + 6 or data[pe_offset : pe_offset + 4] != b"PE\x00\x00":
        raise ValueError("Invalid PE signature")
    machine = struct.unpack("<H", data[pe_offset + 4 : pe_offset + 6])[0]
    arch = PE_MACHINES.get(machine)
    if not arch:
        raise ValueError(f"Unsupported PE machine=0x{machine:x}")
    return arch


def inspect_macho(data: bytes) -> list[str]:
    if len(data) < 16:
        raise ValueError("Truncated Mach-O file")
    magic_be = struct.unpack(">I", data[:4])[0]
    magic_le = struct.unpack("<I", data[:4])[0]
    if magic_be in (0xCAFEBABE, 0xCAFEBABF):
        nfat = struct.unpack(">I", data[4:8])[0]
        arches = []
        stride = 20 if magic_be == 0xCAFEBABE else 32
        for i in range(nfat):
            off = 8 + i * stride
            cputype = struct.unpack(">I", data[off : off + 4])[0]
            arches.append(MACHO_CPUTYPES.get(cputype, f"0x{cputype:x}"))
        return arches
    if magic_le == 0xFEEDFACF:
        cputype = struct.unpack("<I", data[4:8])[0]
        return [MACHO_CPUTYPES.get(cputype, f"0x{cputype:x}")]
    if magic_be == 0xFEEDFACF:
        cputype = struct.unpack(">I", data[4:8])[0]
        return [MACHO_CPUTYPES.get(cputype, f"0x{cputype:x}")]
    raise ValueError(f"Not a valid 64-bit/fat Mach-O binary (magic=0x{magic_be:08x})")


def verify_linux_dir(pkg_dir: Path, expected_arch: str) -> dict:
    exe = pkg_dir / "cavetto-dev-host"
    if not exe.is_file():
        exe = pkg_dir / "cavetto-bench-runner"
    if not exe.is_file():
        raise ValueError(f"Missing Linux executable under {pkg_dir}")
    if not os.access(exe, os.X_OK):
        raise ValueError(f"Linux executable lacks +x permission: {exe}")
    actual_arch = inspect_elf(exe.read_bytes()[:64])
    if actual_arch != expected_arch:
        raise ValueError(f"Linux ELF arch mismatch: expected {expected_arch}, got {actual_arch}")
    return {"platform": "linux", "arch": actual_arch, "binary_bytes": exe.stat().st_size}


DESKTOP_BUNDLE_ID = "app.cavetto.desktop"


def _desktop_file(root: Path, name: str) -> Path:
    path = root / name
    if root.is_symlink() or root.resolve() / name != path.resolve() or not path.is_file():
        raise ValueError(f"Missing or redirected desktop file {name}")
    return path


def macos_file(root: Path, relative: str, executable=False) -> Path:
    """Reject redirects and mode-bit unreadability even when inspecting as root."""
    path = root / relative
    for directory in (root, *[root / p for p in Path(relative).parents if p != Path('.')]):
        if (directory.is_symlink() or not directory.is_dir()
                or not directory.stat().st_mode & 0o111 or not os.access(directory, os.X_OK)):
            raise ValueError(f"Missing, redirected or unsearchable directory: {directory}")
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Missing or redirected file: {relative}")
    mode = path.stat().st_mode
    if not stat.S_ISREG(mode) or not mode & 0o444 or not os.access(path, os.R_OK):
        raise ValueError(f"Unreadable file: {relative}")
    if executable and (not mode & 0o111 or not os.access(path, os.X_OK)):
        raise ValueError(f"Invalid executable mode: {relative}")
    if not path.stat().st_size:
        raise ValueError(f"Empty file: {relative}")
    return path


def _check_macos_icon(root: Path, info: dict) -> None:
    """Check an explicit icon file in the public app layout."""
    if "CFBundleIconFile" not in info:
        return
    name = info["CFBundleIconFile"]
    if (not isinstance(name, str) or not name.strip() or name in (".", "..")
            or any(char in name for char in ("/", "\\", "\0"))):
        raise ValueError("Invalid macOS CFBundleIconFile")
    if not Path(name).suffix:
        name += ".icns"
    macos_file(root, "Contents/Resources/" + name)


def macos_binary(root: Path, relative: str, arches: list[str]) -> list[str]:
    path = macos_file(root, relative, executable=True)
    with path.open('rb') as stream:
        actual = _macho_slices(stream, path.stat().st_size, relative)
    if sorted(actual) != sorted(arches):
        raise ValueError(f"Mach-O architecture mismatch for {relative}: {actual}, expected {arches}")
    return actual


def _macho_slices(file, size, relative):
    """Check each executable, including its real CPU type, rather than trusting a fat index."""
    header = file.read(80)
    if len(header) < 32:
        raise ValueError("Truncated desktop Mach-O")
    magic, count = struct.unpack_from(">II", header)
    slices = []
    if magic in (0xCAFEBABE, 0xCAFEBABF):
        stride = 20 if magic == 0xCAFEBABE else 32
        if count != 2:
            raise ValueError("Expected two universal desktop slices")
        end = 8 + stride * count
        if len(header) < end:
            raise ValueError("Truncated universal desktop slice table")
        for index in range(count):
            cpu, _, offset, length, align = struct.unpack_from(
                ">IIIII" if stride == 20 else ">IIQQI", header, 8 + index * stride)
            if (align > 31 or offset % (1 << align) or offset < end or length < 32
                    or offset + length > size):
                raise ValueError("Invalid universal desktop slice")
            slices.append((offset, length, cpu))
        (start, length, _), (other, _, _) = sorted(slices)
        if start + length > other:
            raise ValueError("Overlapping universal desktop slices")
    else:
        slices.append((0, size, None))
    arches = []
    for offset, length, cpu in slices:
        file.seek(offset)
        header = file.read(32)
        magic, actual, _, kind, commands, total = struct.unpack_from("<6I", header)
        if (magic != 0xFEEDFACF or kind != 2 or not commands or total < commands * 8
                or total + 32 > length or (cpu is not None and actual != cpu)
                or actual not in MACHO_CPUTYPES or MACHO_CPUTYPES[actual] in arches):
            raise ValueError("Expected a 64-bit desktop Mach-O executable matching its index")
        _macos_commands(file, relative, offset, length, commands, total)
        arches.append(MACHO_CPUTYPES[actual])
    return arches


def _macos_commands(stream, relative, offset, length, commands, remaining):
    position = offset + 32
    macos = False
    for _ in range(commands):
        if remaining < 8:
            raise ValueError(f"Truncated Mach-O load command: {relative}")
        stream.seek(position)
        cmd, size = struct.unpack("<II", stream.read(8))
        if size < 8 or size % 8 or size > remaining:
            raise ValueError(f"Invalid Mach-O load command size: {relative}")
        if cmd == 0x19:  # LC_SEGMENT_64, file offsets are relative to this slice.
            if size < 72:
                raise ValueError(f"Truncated Mach-O segment command: {relative}")
            stream.seek(position + 40)
            fileoff, filesize, _, _, sections = struct.unpack("<QQIII", stream.read(28))
            if size != 72 + 80 * sections or fileoff + filesize > length:
                raise ValueError(f"Invalid Mach-O segment extent: {relative}")
        elif cmd == 0x32:  # LC_BUILD_VERSION
            if size < 24:
                raise ValueError(f"Truncated Mach-O build version: {relative}")
            platform, _, _, tools = struct.unpack("<4I", stream.read(16))
            if platform != 1 or size != 24 + tools * 8:
                raise ValueError(f"Expected macOS build version: {relative}")
            macos = True
        elif cmd == 0x24 and size == 16:  # LC_VERSION_MIN_MACOSX
            macos = True
        elif cmd in (0x24, 0x25, 0x2F, 0x30):
            raise ValueError(f"Invalid macOS minimum version command: {relative}")
        position += size
        remaining -= size
    if remaining or not macos:
        raise ValueError(f"Expected macOS platform in Mach-O: {relative}")


def verify_desktop_dir(root: Path, system: str, arches: list[str]) -> dict:
    """Inspect the packaged application. Never fall back to a dev host or benchmark."""
    result = {"platform": system, "inspection": "desktop-structure", "signature": "unchecked"}
    if system == "windows":
        exe = _desktop_file(root, "Cavetto.exe")
        with exe.open("rb") as stream:
            data = stream.read(65536)
        arch = inspect_pe(data)
        if [arch] != arches or arch != "x86_64":
            raise ValueError("Expected the supported x86_64 Windows desktop")
        pe = struct.unpack_from("<I", data, 60)[0]
        if pe < 64 or pe + 26 > len(data):
            raise ValueError("Truncated Windows desktop PE")
        sections = struct.unpack_from("<H", data, pe + 6)[0]
        size, flags, magic = struct.unpack_from("<HHH", data, pe + 20)
        if (magic != 0x20B or flags & 0x2002 != 2 or size < 112 or sections == 0
                or pe + 24 + size + 40 * sections > len(data)):
            raise ValueError("Expected a PE32+ Windows desktop executable")
        result["arch"] = arch
    elif system == "macos":
        plist = macos_file(root, "Contents/Info.plist")
        info = plistlib.loads(plist.read_bytes())
        if (not isinstance(info, dict) or info.get("CFBundleExecutable") != "Cavetto"
                or info.get("CFBundleIdentifier") != DESKTOP_BUNDLE_ID
                or info.get("CFBundlePackageType") != "APPL"
                or info.get("CFBundleSupportedPlatforms") != ["MacOSX"]
                or not info.get("CFBundleShortVersionString") or not info.get("CFBundleVersion")):
            raise ValueError("Invalid Cavetto desktop Info.plist")
        _check_macos_icon(root, info)
        exe = root / "Contents/MacOS/Cavetto"
        actual = macos_binary(root, "Contents/MacOS/Cavetto", arches)
        result.update(arches=actual, version=info["CFBundleShortVersionString"])
    else:
        raise ValueError("Desktop package inspection requires windows or macos")
    result["binary_bytes"] = exe.stat().st_size
    return result


def verify_windows_dir(pkg_dir: Path, expected_arch: str) -> dict:
    exe = pkg_dir / "cavetto-dev-host.exe"
    if not exe.is_file():
        exe = pkg_dir / "cavetto-bench-runner.exe"
    if not exe.is_file():
        raise ValueError(f"Missing Windows executable under {pkg_dir}")
    actual_arch = inspect_pe(exe.read_bytes()[:512])
    if actual_arch != expected_arch:
        raise ValueError(f"Windows PE arch mismatch: expected {expected_arch}, got {actual_arch}")
    return {"platform": "windows", "arch": actual_arch, "binary_bytes": exe.stat().st_size}


def verify_macos_dir(pkg_dir: Path, expected_arches: list[str]) -> dict:
    exe = pkg_dir / "cavetto-dev-host"
    if not exe.is_file():
        exe = pkg_dir / "cavetto-bench-runner"
    if not exe.is_file():
        raise ValueError(f"Missing macOS Mach-O executable under {pkg_dir}")
    actual_arches = inspect_macho(exe.read_bytes()[:256])
    if sorted(actual_arches) != sorted(expected_arches):
        raise ValueError(f"macOS Mach-O arch mismatch: expected {expected_arches}, got {actual_arches}")
    return {"platform": "macos", "arches": actual_arches, "binary_bytes": exe.stat().st_size}


def verify_ios_archive(archive: Path, expected_arches: list[str], expected_bundle_id: str) -> dict:
    if not archive.is_file():
        raise ValueError(f"Missing iOS archive: {archive}")
    with zipfile.ZipFile(archive) as zf:
        names = zf.namelist()
        info_paths = [n for n in names if n.endswith("/Info.plist") and n.count("/") <= 2]
        if not info_paths:
            raise ValueError(f"Missing Info.plist in iOS archive {archive}")
        with zf.open(info_paths[0]) as pf:
            pl = plistlib.load(pf)
        bid = pl.get("CFBundleIdentifier")
        if expected_bundle_id and bid != expected_bundle_id:
            raise ValueError(f"iOS CFBundleIdentifier mismatch: expected {expected_bundle_id}, got {bid}")
        exe_name = pl.get("CFBundleExecutable", "cavetto_dev_host_ios")
        exe_candidates = [n for n in names if n.endswith(f"/{exe_name}")]
        if not exe_candidates:
            raise ValueError(f"Missing {exe_name} binary in {archive}")
        arches = inspect_macho(zf.read(exe_candidates[0])[:256])
        if sorted(arches) != sorted(expected_arches):
            raise ValueError(f"iOS Mach-O arch mismatch: expected {expected_arches}, got {arches}")
    return {
        "platform": "ios",
        "arches": arches,
        "bundle_id": bid,
        "archive_name": archive.name,
        "archive_bytes": archive.stat().st_size,
    }


def verify_android_apk(apk: Path, expected_abi: str, expected_app_id: str) -> dict:
    if not apk.is_file():
        raise ValueError(f"Missing Android APK: {apk}")
    with zipfile.ZipFile(apk) as zf:
        names = set(zf.namelist())
        host_so = f"lib/{expected_abi}/libcavetto_dev_host_android.so"
        bench_so = f"lib/{expected_abi}/libcavetto_bench_android.so"
        primary_so = host_so if host_so in names else bench_so
        required_sos = [primary_so, f"lib/{expected_abi}/libc++_shared.so"]
        missing = [so for so in required_sos if so not in names]
        if missing:
            raise ValueError(f"Android APK missing native libs: {missing}")
        elf_arch = verify_android_library(zf, primary_so, expected_abi)
        verify_android_library(zf, required_sos[1], expected_abi)
    return {"platform": "android-apk", "abi": expected_abi, "elf_arch": elf_arch, "app_id": expected_app_id, "bytes": apk.stat().st_size}


def verify_android_aab(aab: Path, expected_abis: list[str]) -> dict:
    if not aab.is_file():
        raise ValueError(f"Missing Android AAB: {aab}")
    with zipfile.ZipFile(aab) as zf:
        names = set(zf.namelist())
        found = {}
        for abi in expected_abis:
            host_so = f"base/lib/{abi}/libcavetto_dev_host_android.so"
            bench_so = f"base/lib/{abi}/libcavetto_bench_android.so"
            so = host_so if host_so in names else bench_so
            libcxx = f"base/lib/{abi}/libc++_shared.so"
            for req in (so, libcxx):
                if req not in names:
                    raise ValueError(f"Android AAB missing {req}")
            found[abi] = verify_android_library(zf, so, abi)
            verify_android_library(zf, libcxx, abi)
    return {"platform": "android-aab", "abis": found, "bytes": aab.stat().st_size}


def verify_web_dir(pkg_dir: Path) -> dict:
    if not (pkg_dir / "cavetto-web-runtime.html").is_file() and not (pkg_dir / "index.html").is_file():
        raise ValueError(f"Missing Web HTML in {pkg_dir}")
    wasms = list(pkg_dir.glob("*.wasm"))
    if not wasms:
        raise ValueError(f"Expected Web .wasm assets in {pkg_dir}")
    for w in wasms:
        if w.read_bytes()[:4] != b"\x00asm":
            raise ValueError(f"Invalid WASM magic in {w}")
    return {"platform": "web", "arch": "wasm32", "wasm_files": [w.name for w in sorted(wasms)]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--kind", required=True, choices=("linux", "windows", "macos", "ios", "android-apk", "android-aab", "web"))
    ap.add_argument("--path", required=True, type=Path)
    ap.add_argument("--arch", default="")
    ap.add_argument("--arches", default="")
    ap.add_argument("--bundle-id", default="")
    ap.add_argument("--abis", default="arm64-v8a,x86_64")
    ap.add_argument("--variant", default="")
    ap.add_argument("--desktop", action="store_true",
                    help="Inspect a Windows release directory or macOS .app without launching it")
    ap.add_argument("--out", type=Path)
    args = ap.parse_args()

    if args.desktop:
        if args.kind not in ("windows", "macos"):
            ap.error("--desktop requires --kind windows or macos")
        default = "x86_64" if args.kind == "windows" else "arm64"
        arches = [a.strip() for a in (args.arches or args.arch or default).split(",") if a.strip()]
        res = verify_desktop_dir(args.path, args.kind, arches)
        if args.kind == "windows":
            for name in ("README.txt", "FFmpeg.LICENSE.txt", "FFmpeg.RELINK.txt", "miniaudio.LICENSE.txt"):
                if not _desktop_file(args.path, name).stat().st_size:
                    raise ValueError(f"Empty Windows desktop notice {name}")
    elif args.kind == "linux":
        res = verify_linux_dir(args.path, args.arch or "x86_64")
    elif args.kind == "windows":
        res = verify_windows_dir(args.path, args.arch or "x86_64")
    elif args.kind == "macos":
        arches = [a.strip() for a in (args.arches or args.arch or "arm64").split(",") if a.strip()]
        res = verify_macos_dir(args.path, arches)
    elif args.kind == "ios":
        arches = [a.strip() for a in (args.arches or args.arch or "arm64").split(",") if a.strip()]
        res = verify_ios_archive(args.path, arches, args.bundle_id)
    elif args.kind == "android-apk":
        res = verify_android_apk(args.path, args.arch or "arm64-v8a", args.bundle_id)
    elif args.kind == "android-aab":
        res = verify_android_aab(args.path, [a.strip() for a in args.abis.split(",") if a.strip()])
    elif args.kind == "web":
        res = verify_web_dir(args.path)
    else:
        raise SystemExit(f"Unsupported kind: {args.kind}")

    if args.variant:
        res["variant"] = args.variant
    res["status"] = "PASS"
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(res, indent=2) + "\n", encoding="utf-8")
    print("CAVETTO_PACKAGE_VERIFIED:" + json.dumps(res, sort_keys=True))


if __name__ == "__main__":
    main()
