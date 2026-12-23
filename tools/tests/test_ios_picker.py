"""Reader picker preflight. No device, app launch or document access."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

from tools.e2e.ios_spidermonkey import MIN_IOS


PICKER = Path(__file__).resolve().parents[2] / "platforms/mobile/ios"


class IosPickerTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = Path(tmp.name)

    def run_portable(self, name):
        compiler = shutil.which("c++")
        if not compiler:
            self.skipTest("Needs a host C++17 compiler")
        binary = self.out / name
        subprocess.run([compiler, "-std=c++17", "-pthread", "-UNDEBUG", "-Wall", "-Wextra",
                        "-Werror", PICKER / f"{name}.cpp", "-o", binary], check=True, timeout=60)
        subprocess.run([binary], check=True, timeout=15)

    def test_state(self):
        self.run_portable("picker_test")

    def test_provider(self):
        self.run_portable("picker_provider_test")

    def compile_c_caller(self, compiler):
        obj = self.out / "caller.o"
        subprocess.run([*compiler, "-std=c11", "-Wall", "-Wextra", "-Werror", "-c",
                        PICKER / "picker_link_test.c", "-o", obj], check=True, timeout=60)
        return obj

    @unittest.skipUnless(shutil.which("cc"), "Needs a host C compiler")
    def test_c_callback_signatures(self):
        self.compile_c_caller(["cc"])

    @unittest.skipUnless(sys.platform == "darwin" and shutil.which("xcrun"), "Needs Xcode")
    def test_uikit_link(self):
        # Match the product deployment floor and both simulator architectures.
        # No simulator boot, installation or code signing.
        for sdk, arch in (("iphoneos", "arm64"), ("iphonesimulator", "arm64"),
                          ("iphonesimulator", "x86_64")):
            with self.subTest(sdk=sdk, arch=arch):
                xcrun = ["xcrun", "--sdk", sdk]
                root = subprocess.check_output([*xcrun, "--show-sdk-path"], text=True, timeout=30).strip()
                target = f"{arch}-apple-ios{MIN_IOS}"
                if sdk == "iphonesimulator":
                    target += "-simulator"
                flags = ["-target", target, "-isysroot", root]
                caller = self.compile_c_caller([*xcrun, "clang", *flags])
                subprocess.run([*xcrun, "clang++", *flags, "-std=c++17", "-fobjc-arc", "-fblocks",
                                PICKER / "picker.mm", caller, "-framework", "Foundation",
                                "-framework", "UIKit", "-framework", "UniformTypeIdentifiers",
                                "-Wl,-no_adhoc_codesign", "-o", self.out / "picker-link"],
                               check=True, timeout=120)
