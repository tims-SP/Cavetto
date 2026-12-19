import struct
import tempfile
import unittest
import zipfile
from pathlib import Path
import importlib.util

ROOT = Path(__file__).resolve().parents[1]

def load_mod(name: str, filename: str):
    spec = importlib.util.spec_from_file_location(name, ROOT / filename)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod

vp = load_mod("verify_package", "verify_package.py")


class TestVerifyAndCollectMatrix(unittest.TestCase):
    def test_elf_and_pe_and_macho_header_inspection(self):
        elf_x64 = b"\x7fELF\x02\x01\x01" + b"\x00" * 11 + struct.pack("<H", 0x3E)
        elf_arm = b"\x7fELF\x02\x01\x01" + b"\x00" * 11 + struct.pack("<H", 0xB7)
        self.assertEqual(vp.inspect_elf(elf_x64), "x86_64")
        self.assertEqual(vp.inspect_elf(elf_arm), "aarch64")

        pe_x64 = b"MZ" + b"\x00" * 58 + struct.pack("<I", 64) + b"PE\x00\x00" + struct.pack("<H", 0x8664)
        self.assertEqual(vp.inspect_pe(pe_x64), "x86_64")

        macho_arm64 = struct.pack("<II", 0xFEEDFACF, 0x0100000C) + b"\x00" * 16
        self.assertEqual(vp.inspect_macho(macho_arm64), ["arm64"])
        fat_macho = (
            struct.pack(">II", 0xCAFEBABE, 2)
            + struct.pack(">IIIII", 0x01000007, 0, 0, 0, 0)
            + struct.pack(">IIIII", 0x0100000C, 0, 0, 0, 0)
        )
        self.assertEqual(vp.inspect_macho(fat_macho), ["x86_64", "arm64"])

    def test_verify_android_apk_and_aab(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            elf_arm = b"\x7fELF\x02\x01\x01" + b"\x00" * 11 + struct.pack("<H", 0xB7) + b"\x00" * 44
            elf_x64 = b"\x7fELF\x02\x01\x01" + b"\x00" * 11 + struct.pack("<H", 0x3E) + b"\x00" * 44
            apk = t / "solid.apk"
            with zipfile.ZipFile(apk, "w") as zf:
                zf.writestr("lib/x86_64/libcavetto_bench_android.so", elf_x64)
                zf.writestr("lib/x86_64/libc++_shared.so", elf_x64)
            res = vp.verify_android_apk(apk, "x86_64", "app.cavetto.bench.solid")
            self.assertEqual(res["elf_arch"], "x86_64")

            aab = t / "solid.aab"
            with zipfile.ZipFile(aab, "w") as zf:
                for abi, elf in (("arm64-v8a", elf_arm), ("x86_64", elf_x64)):
                    zf.writestr(f"base/lib/{abi}/libcavetto_bench_android.so", elf)
                    zf.writestr(f"base/lib/{abi}/libc++_shared.so", elf)
            res_aab = vp.verify_android_aab(aab, ["arm64-v8a", "x86_64"])
            self.assertEqual(res_aab["abis"], {"arm64-v8a": "aarch64", "x86_64": "x86_64"})

if __name__ == "__main__":
    unittest.main()
