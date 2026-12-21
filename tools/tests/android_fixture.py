"""Small ELF layout for package validation tests only."""
import struct


def android_library(machine=62, alignment=16384, extra=b""):
    header = bytearray(64)
    header[:7] = b"\x7fELF\x02\x01\x01"
    struct.pack_into("<HH", header, 16, 3, machine)
    struct.pack_into("<Q", header, 32, 64)
    struct.pack_into("<HH", header, 54, 56, 1)
    size = 64 + 56 + len(extra)
    return bytes(header) + struct.pack("<II6Q", 1, 5, 0, 0, 0, size, size, alignment) + extra
