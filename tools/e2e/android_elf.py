"""Android 64-bit APK and bundle library checks, without unpacking the archive."""
from struct import unpack_from
from zipfile import ZipFile

ARCHITECTURES = {"arm64-v8a": (183, "aarch64"), "x86_64": (62, "x86_64")}
PAGE = 16 * 1024


def verify_android_library(archive: ZipFile, name: str, abi: str) -> str:
    """All PT_LOAD mappings must be valid on Android devices with 16 KiB pages."""
    if abi not in ARCHITECTURES or archive.namelist().count(name) != 1:
        raise ValueError(f"Expected exactly one supported {abi} library {name}")
    machine, architecture = ARCHITECTURES[abi]
    info = archive.getinfo(name)
    with archive.open(info) as stream:
        header = stream.read(64)
        if len(header) != 64 or header[:7] != b"\x7fELF\x02\x01\x01":
            raise ValueError(f"{name}: expected a little-endian 64-bit ELF")
        if unpack_from("<HH", header, 16) != (3, machine):
            raise ValueError(f"{name}: expected a {abi} shared library")
        offset = unpack_from("<Q", header, 32)[0]
        size, count = unpack_from("<HH", header, 54)
        if size != 56 or offset < 64 or offset + size * count > info.file_size:
            raise ValueError(f"{name}: invalid program headers")
        stream.seek(offset)
        loaded = False
        for _ in range(count):
            kind, _, start, address, _, length, memory, alignment = unpack_from("<II6Q", stream.read(size))
            if kind != 1:
                continue
            if (alignment < PAGE or alignment & (alignment - 1) or start % alignment != address % alignment
                    or length > memory or start + length > info.file_size):
                raise ValueError(f"{name}: invalid LOAD segment or 16 KiB alignment")
            loaded |= length > 0
        if not loaded:
            raise ValueError(f"{name}: missing LOAD segments")
    return architecture
