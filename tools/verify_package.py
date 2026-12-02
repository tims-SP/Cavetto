#!/usr/bin/env python3
"""Independent binary/package verifier (R02) across Linux, Windows, macOS, iOS, Android, Web."""
import argparse
import json
import os
import plistlib
import struct
import subprocess
import tarfile
import zipfile
from pathlib import Path

REQUIRED_HBC_FILES = (
    "bootstrap.hbc",
    "click.hbc",
    "dynamic_step.hbc",
    "matched_step.hbc",
    "svelte.hbc",
    "solid.hbc",
)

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


def check_hbc_headers(directory: Path, require_matched: bool = True) -> dict[str, int]:
    sizes = {}
    needed = REQUIRED_HBC_FILES if require_matched else tuple(f for f in REQUIRED_HBC_FILES if f != "matched_step.hbc")
    for fname in needed:
        p = directory / fname
        if not p.is_file():
            raise ValueError(f"Missing HBC asset: {p}")
        head = p.read_bytes()[:4]
        if head != b"\xc6\x1f\xbc\x03":
            raise ValueError(f"Invalid HBC magic in {p}: {head!r}")
        sizes[fname] = p.stat().st_size
    return sizes


def verify_linux_dir(pkg_dir: Path, expected_arch: str) -> dict:
    exe = pkg_dir / "hello_world"
    if not exe.is_file():
        raise ValueError(f"Missing Linux executable: {exe}")
    if not os.access(exe, os.X_OK):
        raise ValueError(f"Linux executable lacks +x permission: {exe}")
    actual_arch = inspect_elf(exe.read_bytes()[:64])
    if actual_arch != expected_arch:
        raise ValueError(f"Linux ELF arch mismatch: expected {expected_arch}, got {actual_arch}")
    run_sh = pkg_dir / "run.sh"
    if not run_sh.is_file():
        raise ValueError(f"Missing Linux launcher: {run_sh}")
    hbc = check_hbc_headers(pkg_dir / "hbc")
    return {"platform": "linux", "arch": actual_arch, "binary_bytes": exe.stat().st_size, "hbc": hbc}


def verify_windows_dir(pkg_dir: Path, expected_arch: str) -> dict:
    exe = pkg_dir / "hello_world.exe"
    if not exe.is_file():
        raise ValueError(f"Missing Windows executable: {exe}")
    actual_arch = inspect_pe(exe.read_bytes()[:512])
    if actual_arch != expected_arch:
        raise ValueError(f"Windows PE arch mismatch: expected {expected_arch}, got {actual_arch}")
    for script in ("run.ps1", "run.bat"):
        if not (pkg_dir / script).is_file():
            raise ValueError(f"Missing Windows launcher: {pkg_dir / script}")
    hbc = check_hbc_headers(pkg_dir / "hbc")
    return {"platform": "windows", "arch": actual_arch, "binary_bytes": exe.stat().st_size, "hbc": hbc}


def verify_macos_dir(pkg_dir: Path, expected_arches: list[str]) -> dict:
    exe = pkg_dir / "hello_world"
    if not exe.is_file():
        exe = pkg_dir / "GPUIHermes.app" / "Contents" / "MacOS" / "hello_world"
    if not exe.is_file():
        raise ValueError(f"Missing macOS Mach-O executable under {pkg_dir}")
    actual_arches = inspect_macho(exe.read_bytes()[:256])
    if sorted(actual_arches) != sorted(expected_arches):
        raise ValueError(f"macOS Mach-O arch mismatch: expected {expected_arches}, got {actual_arches}")
    if (pkg_dir / "GPUIHermes.app").is_dir():
        plist_path = pkg_dir / "GPUIHermes.app" / "Contents" / "Info.plist"
        if not plist_path.is_file():
            raise ValueError(f"Missing Info.plist in {pkg_dir / 'GPUIHermes.app'}")
        with plist_path.open("rb") as fh:
            plistlib.load(fh)
    hbc = check_hbc_headers(pkg_dir / "hbc")
    return {"platform": "macos", "arches": actual_arches, "binary_bytes": exe.stat().st_size, "hbc": hbc}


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
        exe_candidates = [n for n in names if n.endswith("/gpui_ios_example")]
        if not exe_candidates:
            raise ValueError(f"Missing gpui_ios_example binary in {archive}")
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
        required_sos = [
            f"lib/{expected_abi}/libgpui_mobile_example.so",
            f"lib/{expected_abi}/libgpui_mobile.so",
            f"lib/{expected_abi}/libc++_shared.so",
        ]
        missing = [so for so in required_sos if so not in names]
        if missing:
            raise ValueError(f"Android APK missing native libs: {missing}")
        elf_arch = inspect_elf(zf.read(required_sos[0])[:64])
        expected_elf = "aarch64" if expected_abi == "arm64-v8a" else "x86_64"
        if elf_arch != expected_elf:
            raise ValueError(f"Android .so ELF mismatch: expected {expected_elf}, got {elf_arch}")
    return {"platform": "android-apk", "abi": expected_abi, "elf_arch": elf_arch, "app_id": expected_app_id, "bytes": apk.stat().st_size}


def verify_android_aab(aab: Path, expected_abis: list[str]) -> dict:
    if not aab.is_file():
        raise ValueError(f"Missing Android AAB: {aab}")
    with zipfile.ZipFile(aab) as zf:
        names = set(zf.namelist())
        found = {}
        for abi in expected_abis:
            so = f"base/lib/{abi}/libgpui_mobile_example.so"
            libgpui = f"base/lib/{abi}/libgpui_mobile.so"
            libcxx = f"base/lib/{abi}/libc++_shared.so"
            for req in (so, libgpui, libcxx):
                if req not in names:
                    raise ValueError(f"Android AAB missing {req}")
            found[abi] = inspect_elf(zf.read(so)[:64])
    return {"platform": "android-aab", "abis": found, "bytes": aab.stat().st_size}


def verify_web_dir(pkg_dir: Path) -> dict:
    if not (pkg_dir / "index.html").is_file() or not (pkg_dir / "gpui-web-live-driver.js").is_file():
        raise ValueError(f"Missing Web HTML/driver in {pkg_dir}")
    if not (pkg_dir / "hermes.js").is_file() or not (pkg_dir / "hermes.wasm").is_file():
        raise ValueError(f"Missing Hermes WASM runtime in {pkg_dir}")
    wasms = list(pkg_dir.glob("*.wasm"))
    if len(wasms) < 2:
        raise ValueError(f"Expected both GPUI and Hermes .wasm assets in {pkg_dir}")
    for w in wasms:
        if w.read_bytes()[:4] != b"\x00asm":
            raise ValueError(f"Invalid WASM magic in {w}")
    hbc = check_hbc_headers(pkg_dir)
    return {"platform": "web", "arch": "wasm32", "wasm_files": [w.name for w in sorted(wasms)], "hbc": hbc}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--kind", required=True, choices=("linux", "windows", "macos", "ios", "android-apk", "android-aab", "web"))
    ap.add_argument("--path", required=True, type=Path)
    ap.add_argument("--arch", default="")
    ap.add_argument("--arches", default="")
    ap.add_argument("--bundle-id", default="")
    ap.add_argument("--abis", default="arm64-v8a,x86_64")
    ap.add_argument("--variant", default="")
    ap.add_argument("--out", type=Path)
    args = ap.parse_args()

    if args.kind == "linux":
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
    print("GPUI_PACKAGE_VERIFIED:" + json.dumps(res, sort_keys=True))


if __name__ == "__main__":
    main()
