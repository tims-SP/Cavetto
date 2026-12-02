import json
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
cm = load_mod("collect_matrix", "collect_matrix.py")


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
            apk = t / "svelte.apk"
            with zipfile.ZipFile(apk, "w") as zf:
                zf.writestr("lib/x86_64/libgpui_mobile_example.so", elf_x64)
                zf.writestr("lib/x86_64/libgpui_mobile.so", elf_x64)
                zf.writestr("lib/x86_64/libc++_shared.so", elf_x64)
            res = vp.verify_android_apk(apk, "x86_64", "dev.gpui.mobile.example.svelte")
            self.assertEqual(res["elf_arch"], "x86_64")

            aab = t / "svelte.aab"
            with zipfile.ZipFile(aab, "w") as zf:
                for abi, elf in (("arm64-v8a", elf_arm), ("x86_64", elf_x64)):
                    zf.writestr(f"base/lib/{abi}/libgpui_mobile_example.so", elf)
                    zf.writestr(f"base/lib/{abi}/libgpui_mobile.so", elf)
                    zf.writestr(f"base/lib/{abi}/libc++_shared.so", elf)
            res_aab = vp.verify_android_aab(aab, ["arm64-v8a", "x86_64"])
            self.assertEqual(res_aab["abis"], {"arm64-v8a": "aarch64", "x86_64": "x86_64"})

    @staticmethod
    def _make_valid_cell(
        framework: str,
        sha: str = "deadbeef",
        platform: str = "linux",
        triple: str = "x86_64-unknown-linux-gnu",
        pkg_var: str = "linux-x86_64-release",
        **overrides,
    ) -> dict:
        doc = {
            "schema": "gpui-render-replay/v1",
            "platform": platform,
            "framework": framework,
            "build_profile": "release",
            "live_hermes_vm": True,
            "live_jsi_to_gpui": True,
            "source": "live-Hermes-WASM-in-browser" if platform == "web" else "live-Hermes-HBC-in-process",
            "scheduled_updates": 120,
            "applied_updates": 120,
            "interactive_hermes_mutation_batches": 120,
            "render_callbacks_with_pending_update": 120,
            "p50_us": 1000,
            "p95_us": 1500,
            "p99_us": 2000,
            "gpu_present_latency_ms": None,
            "end_to_end_latency_ms": None,
            "provenance": {
                "commit_sha": sha,
                "rust_target_triple": triple,
                "rust_profile": "release",
                "package_variant": pkg_var,
                "android_build_variant": "release" if platform == "android" else None,
            },
        }
        for k, v in overrides.items():
            if k == "provenance":
                doc["provenance"].update(v)
            else:
                doc[k] = v
        return doc

    def test_collect_matrix_enforces_same_sha(self):
        spec = json.loads((ROOT / "matrix_spec.json").read_text(encoding="utf-8"))
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            sv = t / "linux-svelte-metrics.json"
            so = t / "linux-solid-metrics.json"
            sv.write_text(json.dumps(self._make_valid_cell("svelte")))
            so.write_text(json.dumps(self._make_valid_cell("solid")))
            with self.assertRaises(ValueError):
                cm.build_report(spec, [sv, so], [], "cafebabe", "123")
            report = cm.build_report(spec, [sv, so], [], "deadbeef", "123")
            self.assertEqual(report["gates"]["g3_live_cells_passed"], 2)
            self.assertIn("G1 / G2 / G3 / G5", cm.render_markdown(report))

    def test_collect_matrix_rejects_malformed_or_incomplete_cells(self):
        spec = json.loads((ROOT / "matrix_spec.json").read_text(encoding="utf-8"))
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            sv = t / "linux-svelte-metrics.json"
            so = t / "linux-solid-metrics.json"
            sv.write_text(json.dumps(self._make_valid_cell("svelte")))
            # Missing Solid pair
            with self.assertRaisesRegex(ValueError, "Incomplete framework pair"):
                cm.build_report(spec, [sv], [], "deadbeef", "123")

            # Duplicate Svelte cell
            sv_dup = t / "linux-svelte-dup-metrics.json"
            sv_dup.write_text(json.dumps(self._make_valid_cell("svelte")))
            so.write_text(json.dumps(self._make_valid_cell("solid")))
            with self.assertRaisesRegex(ValueError, "Duplicate cell"):
                cm.build_report(spec, [sv, sv_dup, so], [], "deadbeef", "123")

            # Live Hermes / JSI falsified
            bad_live = t / "bad-live-solid-metrics.json"
            bad_live.write_text(json.dumps(self._make_valid_cell("solid", live_jsi_to_gpui=False)))
            with self.assertRaisesRegex(ValueError, "live Hermes VM"):
                cm.build_report(spec, [sv, bad_live], [], "deadbeef", "123")

            # Insufficient render callbacks
            bad_cb = t / "bad-cb-solid-metrics.json"
            bad_cb.write_text(json.dumps(self._make_valid_cell("solid", render_callbacks_with_pending_update=119)))
            with self.assertRaisesRegex(ValueError, "render_callbacks_with_pending_update"):
                cm.build_report(spec, [sv, bad_cb], [], "deadbeef", "123")

            # Debug build profile
            bad_prof = t / "bad-prof-solid-metrics.json"
            bad_prof.write_text(json.dumps(self._make_valid_cell("solid", build_profile="debug")))
            with self.assertRaisesRegex(ValueError, "Non-release profile"):
                cm.build_report(spec, [sv, bad_prof], [], "deadbeef", "123")

            # Unsupported architecture triple / platform mismatch
            bad_arch = t / "bad-arch-solid-metrics.json"
            bad_arch.write_text(json.dumps(self._make_valid_cell("solid", provenance={"rust_target_triple": "aarch64-pc-windows-msvc"})))
            with self.assertRaisesRegex(ValueError, "Unsupported or unknown rust_target_triple"):
                cm.build_report(spec, [sv, bad_arch], [], "deadbeef", "123")

            # Android debug APK variant
            bad_and = t / "bad-and-solid-metrics.json"
            bad_and.write_text(json.dumps(self._make_valid_cell(
                "solid",
                platform="android",
                triple="aarch64-linux-android",
                pkg_var="android-arm64-v8a-debug-apk",
                provenance={"android_build_variant": "debug"},
            )))
            with self.assertRaisesRegex(ValueError, "android_build_variant='release'"):
                cm.build_report(spec, [bad_and], [], "deadbeef", "123")

            # Non-null T4 GPU present latency
            bad_t4 = t / "bad-t4-solid-metrics.json"
            bad_t4.write_text(json.dumps(self._make_valid_cell("solid", gpu_present_latency_ms=4.2)))
            with self.assertRaisesRegex(ValueError, "must stay null"):
                cm.build_report(spec, [sv, bad_t4], [], "deadbeef", "123")

    def test_patch_zed_macos_idempotent(self) -> None:
        import importlib.util

        spec = importlib.util.spec_from_file_location(
            "patch_zed_macos",
            Path(__file__).resolve().parents[1] / "patch_zed_macos.py",
        )
        mod = importlib.util.module_from_spec(spec)
        assert spec.loader is not None
        spec.loader.exec_module(mod)

        with tempfile.TemporaryDirectory() as tmp:
            win_rs = Path(tmp) / "window.rs"
            win_rs.write_text("let metal_frames = MetalFrameSource::is_available().then(Rc::<MetalFrames>::default);\n")
            self.assertTrue(mod.patch_gpui_macos_window(win_rs))
            self.assertFalse(mod.patch_gpui_macos_window(win_rs))
            self.assertIn("GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK", win_rs.read_text())

    def test_extract_gpui_replay_logcat_wrapped_json(self) -> None:
        import importlib.util

        spec = importlib.util.spec_from_file_location(
            "extract_gpui_replay",
            Path(__file__).resolve().parents[1] / "extract-gpui-replay.py",
        )
        mod = importlib.util.module_from_spec(spec)
        assert spec.loader is not None
        spec.loader.exec_module(mod)

        payload = json.dumps({
            "schema": "gpui-render-replay/v1",
            "platform": "android",
            "framework": "svelte",
            "live_hermes_vm": True,
            "live_jsi_to_gpui": True,
            "source": "live-Hermes-HBC-in-process",
            "driver": "gpui-mobile-timer-repeated-framework-click-hbc",
            "metric": "jsi_mutation_to_render_callback_us_NOT_GPU_present",
            "initial_hermes_mutation_batches": 7,
            "interactive_hermes_mutation_batches": 120,
            "hermes_mutation_batches": 127,
            "scheduled_updates": 120,
            "applied_updates": 120,
            "render_callbacks_with_pending_update": 120,
            "render_callback_count": 240,
            "p50_us": 13690,
            "p95_us": 28815,
            "p99_us": 30497,
            "gpu_present_latency_ms": None,
            "end_to_end_latency_ms": None,
        })
        p1, p2, p3 = payload[:80], payload[80:160], payload[160:]
        raw = "\n".join([
            f"12-02 13:31:56.034  2095  2125 I gpui-mobile-example: gpui_mobile_example::live_hermes: GPUI_REPLAY_BENCH_RESULT:{p1}",
            "12-02 13:31:56.034   554   605 D OomAdjuster: Interleaved noise line",
            f"12-02 13:31:56.035  2095  2125 I gpui-mobile-example: {p2}",
            f"12-02 13:31:56.036  2095  2125 I gpui-mobile-example: {p3}",
            "12-02 13:31:56.037  2095  2125 I gpui-mobile-example: gpui_mobile_example::live_hermes: GPUI_REPLAY_BENCH_PASS:svelte",
        ])
        parsed = mod.extract(raw, "svelte")
        self.assertEqual(parsed["p50_us"], 13690)
        self.assertIsNone(parsed["gpu_present_latency_ms"])

    def test_patch_zed_apple_present_idempotent(self) -> None:
        import importlib.util

        spec = importlib.util.spec_from_file_location(
            "patch_zed_apple_present",
            Path(__file__).resolve().parents[1] / "patch_zed_apple_present.py",
        )
        mod = importlib.util.module_from_spec(spec)
        assert spec.loader is not None
        spec.loader.exec_module(mod)

        with tempfile.TemporaryDirectory() as tmp:
            src_dir = Path(tmp)
            (src_dir / "gpui_apple.rs").write_text("pub mod metal_renderer;\n")
            mr = src_dir / "metal_renderer.rs"
            mr.write_text(
                "    pub fn draw(&mut self, scene: &Scene) {\n"
                "        let layer = match &self.layer {\n"
                "        if self.presents_with_transaction {\n"
            )
            self.assertTrue(mod.patch_metal_renderer(mr))
            self.assertFalse(mod.patch_metal_renderer(mr))
            self.assertIn("GPUI_APPLE_PROBE_PRESENT", (src_dir / "present_probe.rs").read_text())
            self.assertIn("targetPresentationTimestamp", (src_dir / "present_probe.rs").read_text())
            self.assertIn("GPUStartTime", (src_dir / "present_probe.rs").read_text())
            self.assertIn("mod present_probe;", (src_dir / "gpui_apple.rs").read_text())
            self.assertIn("crate::present_probe::attach(", mr.read_text())

    def test_extract_apple_present_probe(self) -> None:
        import importlib.util

        spec = importlib.util.spec_from_file_location(
            "extract_apple_present",
            Path(__file__).resolve().parents[1] / "extract_apple_present.py",
        )
        mod = importlib.util.module_from_spec(spec)
        assert spec.loader is not None
        spec.loader.exec_module(mod)

        replay = self._make_valid_cell("solid", platform="macos", triple="aarch64-apple-darwin")
        replay["driver"] = "gpui-timer-repeated-framework-click-hbc"
        replay["metric"] = "jsi_mutation_to_render_callback_us_NOT_GPU_present"
        replay["hermes_mutation_batches"] = 127
        replay["latency_layers"] = {
            "t0_to_t1_scene_apply_us": {"count": 120, "p50_us": 1500, "p95_us": 2100, "p99_us": 2500},
            "t0_to_t2_jsi_to_render_entry_us": {"count": 120, "p50_us": 8200, "p95_us": 16700, "p99_us": 17300},
            "t2_to_t3_render_body_us": {"count": 120, "p50_us": 210, "p95_us": 280, "p99_us": 320},
            "t0_to_t3_jsi_to_render_complete_us": {"count": 120, "p50_us": 8475, "p95_us": 16824, "p99_us": 17615},
            "t4_gpu_present_latency_ms": None,
            "end_to_end_latency_ms": None,
        }
        probe = {
            "submitted_frames": 150,
            "gpu_completed_callbacks": 150,
            "presented_callbacks": 150,
            "completed_pairs": 150,
            "presents_with_transaction_count": 0,
            "presented_time_nonzero_count": 0,
            "presented_time_zero_count": 150,
            "last_presented_time_s": None,
            "last_drawable_id": 149,
            "draw_to_encode_us": {"count": 150, "p50_us": 90, "p95_us": 160, "p99_us": 200, "max_us": 300},
            "draw_to_gpu_complete_us": {"count": 150, "p50_us": 450, "p95_us": 800, "p99_us": 950, "max_us": 1400},
            "draw_to_present_handler_us": {"count": 150, "p50_us": 8200, "p95_us": 16100, "p99_us": 16800, "max_us": 17500},
            "gpu_complete_to_present_handler_us": {"count": 150, "p50_us": 7750, "p95_us": 15400, "p99_us": 16000, "max_us": 16900},
            "inter_present_interval_us": {"count": 0, "p50_us": None, "p95_us": None, "p99_us": None, "max_us": None},
        }
        log = "\n".join([
            "GPUI_REPLAY_BENCH_RESULT:" + json.dumps(replay),
            "GPUI_REPLAY_BENCH_PASS:solid",
            "GPUI_APPLE_PRESENT_PROBE:" + json.dumps(probe),
        ])
        out = mod.build_present_probe_report(
            raw_log=log,
            framework="solid",
            platform="macos",
            target_triple="aarch64-apple-darwin",
            commit_sha="deadbeef",
        )
        self.assertTrue(out["distinguishes_render_from_present"])
        self.assertFalse(out["hardware_presented_time_available"])
        self.assertTrue(out["t4_present_handler_supported"])

        # Simulator / driver lacking addPresentedHandler: selector must not fake T4
        probe_no_ph = dict(probe)
        probe_no_ph["supports_add_presented_handler"] = False
        probe_no_ph["presented_callbacks"] = 0
        probe_no_ph["completed_pairs"] = 0
        probe_no_ph["draw_to_present_handler_us"] = {"count": 0, "p50_us": None, "p95_us": None, "p99_us": None, "max_us": None}
        probe_no_ph["gpu_complete_to_present_handler_us"] = {"count": 0, "p50_us": None, "p95_us": None, "p99_us": None, "max_us": None}
        log_no_ph = "\n".join([
            "GPUI_REPLAY_BENCH_RESULT:" + json.dumps(replay),
            "GPUI_REPLAY_BENCH_PASS:solid",
            "GPUI_APPLE_PRESENT_PROBE:" + json.dumps(probe_no_ph),
        ])
        out_no_ph = mod.build_present_probe_report(
            raw_log=log_no_ph,
            framework="solid",
            platform="ios",
            target_triple="aarch64-apple-ios-sim",
            commit_sha="deadbeef",
        )
        self.assertFalse(out_no_ph["t4_present_handler_supported"])
        self.assertFalse(out_no_ph["scheduled_target_presentation_available"])
        self.assertFalse(out_no_ph["distinguishes_render_from_present"])
        self.assertEqual(
            out_no_ph["hardware_presented_time_status"],
            "unsupported_missing_MTLDrawable_addPresentedHandler_selector",
        )

        # Simulator with UIWindow exposing addPresentScheduledHandler + targetPresentationTimestamp still distinguishes non-scanout T4
        probe_sim_sched = dict(probe_no_ph)
        probe_sim_sched["target_presentation_nonzero_count"] = 449
        log_sim_sched = "\n".join([
            "GPUI_REPLAY_BENCH_RESULT:" + json.dumps(replay),
            "GPUI_REPLAY_BENCH_PASS:solid",
            "GPUI_APPLE_PRESENT_PROBE:" + json.dumps(probe_sim_sched),
        ])
        out_sim_sched = mod.build_present_probe_report(
            raw_log=log_sim_sched,
            framework="solid",
            platform="ios",
            target_triple="aarch64-apple-ios-sim",
            commit_sha="deadbeef",
        )
        self.assertFalse(out_sim_sched["t4_present_handler_supported"])
        self.assertTrue(out_sim_sched["scheduled_target_presentation_available"])
        self.assertFalse(out_sim_sched["distinguishes_render_from_present"])
        self.assertEqual(
            out_sim_sched["hardware_presented_time_status"],
            "simulator_scheduled_target_presentation_only_count_449",
        )


if __name__ == "__main__":
    unittest.main()
