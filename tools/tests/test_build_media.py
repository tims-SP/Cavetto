import hashlib
import io
import os
import shutil
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from tools import build_media as m


class _Response:
    def __init__(self, data: bytes, url: str):
        self._buf = io.BytesIO(data)
        self._url = url

    def read(self, size: int = -1) -> bytes:
        if size is None or size < 0:
            return self._buf.read()
        return self._buf.read(size)

    def geturl(self) -> str:
        return self._url

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc, tb):
        self.close()
        return False

    def close(self):
        self._buf.close()


class TestBuildMediaFetch(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        self.cache = self.root / "cache"
        self.cache.mkdir()
        self.name = "miniaudio.h"
        self.data = b"hello-media-payload" * 128
        self.digest = hashlib.sha256(self.data).hexdigest()
        self.url = "https://example.invalid/payload.bin"
        self.pins = {"miniaudio.h": (self.url, self.digest)}

    def tearDown(self):
        self._tmp.cleanup()

    def _expected_path(self) -> Path:
        return self.cache / self.digest / self.name

    def _seed_cache(self, data: bytes | None = None) -> Path:
        target = self._expected_path()
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(self.data if data is None else data)
        return target

    def test_offline_hit_returns_cached_path_without_network(self):
        target = self._seed_cache()
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", side_effect=AssertionError("network must not be used")
        ) as urlopen:
            got = m.fetch(self.cache, "miniaudio.h", offline=True)
        self.assertEqual(got, target)
        self.assertEqual(got.read_bytes(), self.data)
        urlopen.assert_not_called()

    def test_offline_miss_raises_value_error(self):
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", side_effect=AssertionError("network must not be used")
        ):
            with self.assertRaises(ValueError):
                m.fetch(self.cache, "miniaudio.h", offline=True)
        self.assertFalse(self._expected_path().exists())

    def test_cached_corruption_raises_value_error_offline(self):
        self._seed_cache(b"corrupted")
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", side_effect=AssertionError("network must not be used")
        ):
            with self.assertRaises(ValueError):
                m.fetch(self.cache, "miniaudio.h", offline=True)

    def test_cached_symlink_is_rejected(self):
        real = self.root / "real.bin"
        real.write_bytes(self.data)
        target = self._expected_path()
        target.parent.mkdir(parents=True, exist_ok=True)
        os.symlink(real, target)
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", side_effect=AssertionError("network must not be used")
        ):
            with self.assertRaises(ValueError):
                m.fetch(self.cache, "miniaudio.h", offline=True)

    def test_symlink_in_sha_directory_is_rejected(self):
        sha_dir = self.cache / self.digest
        real_dir = self.root / "real_dir"
        real_dir.mkdir()
        (real_dir / self.name).write_bytes(self.data)
        os.symlink(real_dir, sha_dir)
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", side_effect=AssertionError("network must not be used")
        ):
            with self.assertRaises(ValueError):
                m.fetch(self.cache, "miniaudio.h", offline=True)

    def test_online_download_and_atomic_write(self):
        response = _Response(self.data, self.url)
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", return_value=response
        ) as urlopen:
            got = m.fetch(self.cache, "miniaudio.h", offline=False)
        self.assertEqual(got, self._expected_path())
        self.assertEqual(got.read_bytes(), self.data)
        self.assertFalse(got.is_symlink())
        urlopen.assert_called_once()
        req = urlopen.call_args.args[0]
        self.assertEqual(req.full_url, self.url)
        self.assertEqual(urlopen.call_args.kwargs.get("timeout"), 120)

    def test_corruption_is_not_silently_replaced(self):
        target = self._seed_cache(b"stale")
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(m, "urlopen") as network:
            with self.assertRaises(ValueError):
                m.fetch(self.cache, self.name, offline=False)
        network.assert_not_called()
        self.assertEqual(target.read_bytes(), b"stale")

    def test_digest_mismatch_raises_and_leaves_no_target(self):
        response = _Response(b"wrong bytes", self.url)
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", return_value=response
        ):
            with self.assertRaises(ValueError):
                m.fetch(self.cache, "miniaudio.h", offline=False)
        self.assertFalse(self._expected_path().exists())
        target_dir = self.cache / self.digest
        leftovers = list(target_dir.iterdir()) if target_dir.exists() else []
        self.assertEqual(leftovers, [], f"temporary files left behind: {leftovers}")

    def test_download_interrupted_raises_and_cleans_temp(self):
        class _Boom(Exception):
            pass

        class _BrokenResponse(_Response):
            def read(self, size=-1):
                if size is None or size < 0:
                    return super().read(size)
                if self._buf.tell() == 0:
                    return self._buf.read(size)
                raise _Boom("connection reset")

        response = _BrokenResponse(self.data, self.url)
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", return_value=response
        ):
            with self.assertRaises(Exception) as cm:
                m.fetch(self.cache, "miniaudio.h", offline=False)
        self.assertIsInstance(cm.exception, (_Boom, ValueError))
        self.assertFalse(self._expected_path().exists())
        target_dir = self.cache / self.digest
        leftovers = list(target_dir.iterdir()) if target_dir.exists() else []
        self.assertEqual(leftovers, [], f"temporary files left behind: {leftovers}")

    def test_https_downgrade_via_final_url_rejected(self):
        response = _Response(self.data, "http://example.invalid/payload.bin")
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", return_value=response
        ):
            with self.assertRaises(ValueError):
                m.fetch(self.cache, "miniaudio.h", offline=False)
        self.assertFalse(self._expected_path().exists())

    def test_insecure_pin_url_rejected(self):
        pins = {"miniaudio.h": ("http://example.invalid/payload.bin", self.digest)}
        with mock.patch.dict(m.PINS, pins, clear=True), mock.patch.object(
            m, "urlopen", side_effect=AssertionError("network must not be used")
        ):
            with self.assertRaises(ValueError):
                m.fetch(self.cache, "miniaudio.h", offline=False)
        self.assertFalse(self._expected_path().exists())

    def test_oversized_download_rejected_and_cleaned(self):
        oversized = b"x" * (32 * 1024 * 1024 + 1)
        oversized_digest = hashlib.sha256(oversized).hexdigest()
        pins = {"miniaudio.h": (self.url, oversized_digest)}
        response = _Response(oversized, self.url)
        with mock.patch.dict(m.PINS, pins, clear=True), mock.patch.object(
            m, "urlopen", return_value=response
        ):
            with self.assertRaises(ValueError):
                m.fetch(self.cache, "miniaudio.h", offline=False)
        target_dir = self.cache / oversized_digest
        self.assertFalse((target_dir / self.name).exists())
        leftovers = list(target_dir.iterdir()) if target_dir.exists() else []
        self.assertEqual(leftovers, [], f"temporary files left behind: {leftovers}")

    def test_exact_32_mib_download_allowed(self):
        exact = b"a" * (32 * 1024 * 1024)
        exact_digest = hashlib.sha256(exact).hexdigest()
        pins = {"miniaudio.h": (self.url, exact_digest)}
        response = _Response(exact, self.url)
        with mock.patch.dict(m.PINS, pins, clear=True), mock.patch.object(
            m, "urlopen", return_value=response
        ):
            got = m.fetch(self.cache, "miniaudio.h", offline=False)
        self.assertEqual(got, self.cache / exact_digest / self.name)
        self.assertEqual(got.stat().st_size, 32 * 1024 * 1024)

    def test_unknown_pin_raises_value_error(self):
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", side_effect=AssertionError("network must not be used")
        ):
            with self.assertRaises(ValueError):
                m.fetch(self.cache, "not-pinned.h", offline=False)

    def test_read_chunked_path_on_download(self):
        class _StrictResponse(_Response):
            def read(self, size=-1):
                if size is None or size < 0 or size > 1024 * 1024:
                    raise AssertionError(f"unexpected read size: {size}")
                return super().read(size)

        response = _StrictResponse(self.data, self.url)
        with mock.patch.dict(m.PINS, self.pins, clear=True), mock.patch.object(
            m, "urlopen", return_value=response
        ):
            got = m.fetch(self.cache, "miniaudio.h", offline=False)
        self.assertEqual(got.read_bytes(), self.data)


class TestMediaTargets(unittest.TestCase):
    """These check the build recipe only. Target binaries need separate runs."""

    @unittest.skipUnless(all(shutil.which(tool) for tool in ("make", "sh", "awk")), "needs make, sh and awk")
    def test_msvc_dependency_filter_preserves_separators(self):
        with tempfile.TemporaryDirectory(prefix="media deps ") as directory:
            build = Path(directory)
            (build / "includes").write_bytes(
                b"Note: including file:   .\\libavutil\\version.h\r\n"
                b"Note: including file: C:\\Program Files\\SDK\\shared.h\r\n"
                b"unrelated compiler message\r\n")
            (build / "scan").write_bytes(b'test "$1" = "-showIncludes" && cat "$2" >&2\n')
            (build / "Makefile").write_bytes(
                b"SHELL = sh\nDEPCC = sh scan\nCCDEP_FLAGS = -showIncludes\nCCDEP = false\n"
                b"ASDEP_FLAGS = -MD\nASDEP = unchanged\n"
                b"av1.o allformats.o: includes\n\t$(call CCDEP,CC)\n\ttest $(ASDEP) = unchanged\n")
            m.run(["make", *m.msvc_makefiles(build), "-j2", "av1.o", "allformats.o"], cwd=build)
            for obj in ("av1", "allformats"):
                self.assertEqual((build / f"{obj}.d").read_text(), f"{obj}.o: ./libavutil/version.h\n")

    def test_desktop_toolchains_do_not_mix_archives_or_thread_apis(self):
        linux = "x86_64-unknown-linux-gnu"
        native = m.select_target(linux, linux)
        self.assertIn("--enable-pthreads", native.flags)
        self.assertEqual(native.key()["source_path"], ".")
        self.assertEqual(native.archive("avcodec"), "libavcodec.a")
        for abi, compiler, archive in (("msvc", "cl", "avcodec.lib"), ("gnu", "gcc", "libavcodec.a")):
            win = m.select_target(f"x86_64-pc-windows-{abi}", linux)
            if abi == "msvc":
                self.assertEqual(win.key()["source_path"], ".")
            else:
                self.assertNotIn("source_path", win.key())
            self.assertEqual(win.compiler, compiler)
            self.assertEqual(win.archive("avcodec"), archive)
            self.assertIn("--enable-w32threads", win.flags)
            self.assertNotIn("--enable-pthreads", win.flags)
        with self.assertRaises(ValueError):
            m.select_target("aarch64-unknown-linux-gnu", linux)

    @mock.patch.dict(os.environ, {}, clear=True)
    def test_android_and_wasi_require_their_sdk(self):
        for target in ("aarch64-linux-android", m.WASM):
            with self.assertRaises(ValueError):
                m.select_target(target)
        base = Path.cwd() / "test-sdk"
        os.environ.update(ANDROID_NDK_ROOT=str(base), WASI_SDK_PATH=str(base))
        with mock.patch.object(m.platform, "system", return_value="Linux"):
            for triple, prefix in (("aarch64-linux-android", "aarch64-linux-android"),
                                   ("armv7-linux-androideabi", "armv7a-linux-androideabi")):
                t = m.select_target(triple)
                self.assertEqual(Path(t.compiler).name, prefix + "31-clang")
                self.assertIn("--target-os=android", t.flags)
                self.assertIn("--enable-pthreads", t.flags)
            os.environ["CAVETTO_ANDROID_API"] = "invalid"
            with self.assertRaises(ValueError):
                m.select_target("aarch64-linux-android")
        wasm = m.select_target(m.WASM)
        self.assertEqual(Path(wasm.compiler), base.resolve() / "bin/wasm32-wasip1-clang")
        self.assertIn("--disable-asm", wasm.flags)
        self.assertNotIn("--enable-pthreads", wasm.flags)
        self.assertEqual(wasm.key()["source_path"], ".")
        previous = m.Target(wasm.triple, wasm.compiler, wasm.flags)
        self.assertNotEqual(m.destination(base, wasm), m.destination(base, previous))

    @mock.patch.dict(os.environ, {}, clear=True)
    def test_apple_simulator_device_and_desktop_are_distinct(self):
        def xcrun(args, *, text):
            self.assertTrue(text)
            self.assertEqual(args[:2], ["xcrun", "--sdk"])
            self.assertIn(args[3:], [["--show-sdk-path"], ["--find", "clang"]])
            return f"/{args[2]}/" + ("sdk" if args[3] == "--show-sdk-path" else "clang")

        with mock.patch.object(m.subprocess, "check_output", side_effect=xcrun):
            for triple, sdk, abi in (("aarch64-apple-ios", "iphoneos", "arm64-apple-ios13.0"),
                                     ("aarch64-apple-ios-sim", "iphonesimulator", "arm64-apple-ios13.0-simulator"),
                                     ("x86_64-apple-ios", "iphonesimulator", "x86_64-apple-ios13.0-simulator"),
                                     ("aarch64-apple-darwin", "macosx", "arm64-apple-macos11.0")):
                target = m.select_target(triple)
                self.assertEqual(target.in_tree, sdk == "macosx")
                self.assertEqual(target.compiler, f"/{sdk}/clang")
                self.assertIn("--sysroot=/" + sdk + "/sdk", target.flags)
                for kind in ("cflags", "ldflags"):
                    self.assertIn(f"--extra-{kind}=-target {abi}", target.flags)

    def test_msvc_configure_in_a_cache_with_spaces_uses_relative_paths(self):
        class Configured(Exception):
            pass

        with tempfile.TemporaryDirectory(prefix="Cavetto 本机 ") as directory:
            cache = Path(directory).resolve()
            archive = cache / "source.tar.xz"
            with tarfile.open(archive, "w:xz") as tar:
                entry = tarfile.TarInfo(f"{m.FFMPEG}/configure")
                tar.addfile(entry, io.BytesIO())
            target = m.select_target("x86_64-pc-windows-msvc")
            with mock.patch.object(m, "run", side_effect=Configured) as run:
                with self.assertRaises(Configured):
                    m.library(cache, target, archive, 2)
            self.assertEqual(run.call_args.kwargs["cwd"].name, m.FFMPEG)
            command = run.call_args.args[0]
            self.assertEqual(command[:3], ["sh", "./configure", "--prefix=install"])
            self.assertIn("--toolchain=msvc", command)

    def test_validate_features_reads_actual_generated_headers(self):
        linux = "x86_64-unknown-linux-gnu"
        target = m.select_target(linux, linux)
        required = {"CONFIG_STATIC", "CONFIG_SAFE_BITSTREAM_READER", "CONFIG_MOV_DEMUXER",
                    "CONFIG_MATROSKA_DEMUXER", "CONFIG_SWSCALE", "CONFIG_SWRESAMPLE", "HAVE_THREADS"}
        for flag in m.COMMON:
            if flag.startswith("--enable-decoder="):
                required.update("CONFIG_" + n.upper() + "_DECODER" for n in flag.split("=")[1].split(","))
        disabled = {"CONFIG_GPL", "CONFIG_NONFREE", "CONFIG_VERSION3", "CONFIG_SHARED", "CONFIG_NETWORK"}
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            config, features = root / "config.h", root / "config_components.h"
            config.write_text("".join(f"#define {k} 0\n" for k in disabled))
            valid = "".join(f"#define {k} 1\n" for k in required)
            features.write_text(valid)
            m.validate_components(root, target)
            for k in required:
                with self.subTest(missing=k), self.assertRaisesRegex(ValueError, k):
                    features.write_text(valid.replace(f"#define {k} 1\n", ""))
                    m.validate_components(root, target)
            for k in disabled | {"CONFIG_FILE_PROTOCOL", "CONFIG_HTTP_PROTOCOL", "CONFIG_HLS_DEMUXER",
                                  "CONFIG_AAC_ENCODER", "CONFIG_MP4_MUXER"}:
                with self.subTest(enabled=k), self.assertRaisesRegex(ValueError, k):
                    features.write_text(valid + f"#define {k} 1\n")
                    m.validate_components(root, target)
            features.write_text(valid)
            m.validate_components(root, target)


class TestNotices(unittest.TestCase):
    def test_notices_are_reproducible_and_derived_from_the_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            archive, audio = root / "source.tar.xz", root / "audio.h"
            license_text = b"FFmpeg license line\n"
            with tarfile.open(archive, "w:xz") as tf:
                info = tarfile.TarInfo(f"{m.FFMPEG}/COPYING.LGPLv2.1")
                info.size = len(license_text)
                tf.addfile(info, io.BytesIO(license_text))
            mit = "ALTERNATIVE 2 - MIT No Attribution\nCopyright 2024 Example\n"
            audio.write_text("header\n/* " + mit + "*/\ntrailer")
            out = root / "doc"
            out.mkdir()
            (out / "FFmpeg.LICENSE.txt").write_bytes(b"stale")
            (out / "other").write_bytes(b"preserve")
            m.notices(out, archive, audio)
            self.assertEqual((out / "FFmpeg.LICENSE.txt").read_bytes(), license_text)
            self.assertEqual((out / "miniaudio.LICENSE.txt").read_text(), mit)
            relink = (out / "FFmpeg.RELINK.txt").read_text()
            for name in (m.ARCHIVE, m.AUDIO):
                for value in m.PINS[name]:
                    self.assertIn(value, relink)
            self.assertIn("cargo build --locked --release", relink)
            self.assertEqual((out / "other").read_bytes(), b"preserve")
            snapshot = {p.name: p.read_bytes() for p in out.iterdir()}
            m.notices(out, archive, audio)
            archive.write_bytes(b"not an archive")
            with self.assertRaises(tarfile.ReadError):
                m.notices(out, archive, audio)
            self.assertEqual(snapshot, {p.name: p.read_bytes() for p in out.iterdir()})


if __name__ == "__main__":
    unittest.main()
