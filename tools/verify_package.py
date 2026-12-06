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


def check_hbc_headers(directory: Path) -> dict[str, int]:
    sizes = {}
    for p in sorted(directory.glob("*.hbc")):
        head = p.read_bytes()[:4]
        if head != b"\xc6\x1f\xbc\x03":
            raise ValueError(f"Invalid HBC magic in {p}: {head!r}")
        sizes[p.name] = p.stat().st_size
    return sizes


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
        elf_arch = inspect_elf(zf.read(primary_so)[:64])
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
            host_so = f"base/lib/{abi}/libcavetto_dev_host_android.so"
            bench_so = f"base/lib/{abi}/libcavetto_bench_android.so"
            so = host_so if host_so in names else bench_so
            libcxx = f"base/lib/{abi}/libc++_shared.so"
            for req in (so, libcxx):
                if req not in names:
                    raise ValueError(f"Android AAB missing {req}")
            found[abi] = inspect_elf(zf.read(so)[:64])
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
    print("CAVETTO_PACKAGE_VERIFIED:" + json.dumps(res, sort_keys=True))


if __name__ == "__main__":
    main()
