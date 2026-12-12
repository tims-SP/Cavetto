# Cavetto — Unified 6-Platform Solid 2.0 Standard Baseline

- **Schema**: `cavetto-standard-baseline/v1`
- **Commit SHA**: `c87e8fcc3f725263c667875711cb46a89c9597fc`
- **CI Run ID**: `48699782897`
- **Generated (UTC)**: `2026-12-11T03:09:16.091790+00:00`
- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)

> Replaces the retired legacy `BenchView` + `click.js` + `gpui-pre 0.3.6` dual-framework benchmark matrix (`Run 46936065076`). All rows below execute on real `cavetto-gpui-host-renderer` (`Zed v1.30.2`, including `crates/cavetto-gpui-android-backend`) driven by `tests/ts/run-runtime-suite.ts` + thin OS input Smoke launchers.

## L3 TypeScript Contract & Solid 2.0 Reactive Microbench (Node VM)

| Framework | UIKit Exports | Demo Flow (ms) | Natural Mutations | Matched Step P50 (µs) | T4 |
|---|---:|---:|---:|---:|---|
| `solid` | 81/81 | 44.79 | 44756 | 34 | `null` |

## L4–L6 Six-Platform Live Host Results

| Platform | Arch | Backend | Framework | Mode | First Frame (ms) | Action RTT P50 (µs) | Host Bench `T0→T3` P50 / P95 (µs) | 20×/N× Replay Total (ms) | DB5 Backend |
|---|---|---|---|---|---:|---:|---:|---:|---|
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `solid` | `full` | 2332.82 | 331873 | 103690 / 137042 | 20× / 11890.96 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `uikit` | `full` | 3272.41 | 189399 | 224594 / 224594 | - | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `solid` | `full` | 1500.33 | 294321 | 15270 / 17753 | 20× / 3116.49 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `uikit` | `full` | 242.27 | 41695 | 31965 / 31965 | - | `mobile_sandbox_sqlite` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `bench` | 317.37 | - | 47926 / 47957 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `full` | 201.83 | 29728 | 13132 / 13428 | 20× / 9568.81 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `uikit` | `full` | 209.4 | 25414 | 5530 / 5530 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `bench` | 312.05 | - | 33301 / 49985 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `full` | 225.32 | 23880 | 16414 / 18168 | 20× / 11119.44 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `uikit` | `full` | 177.56 | 20099 | 18125 / 19396 | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `redux` | `full` | - | 82557 | sdk_host_input_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `solid` | `full` | - | 79304 | sdk_host_input_fallback | 5× / 12154.64 | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `uikit` | `full` | - | 114876 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `bench` | 309.83 | - | 15838 / 17383 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `full` | 116.79 | 60465 | 15289 / 15763 | 20× / 18029.46 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `uikit` | `full` | 144.76 | 66521 | 13842 / 13842 | - | `native_sqlite_wal` |

## Regression Gate Summary

- **Hard Violations**: `0`
- **Soft VM Jitter Warnings**: `7`
  - WARN: android:x86_64:solid:full: sdk_action_rtt_us.p50_us +71.5% (193515us -> 331873us)
  - WARN: android:x86_64:uikit:full: host_benchmark.p50_us regressed 84621us -> 224594us (> 2.0x)
  - WARN: android:x86_64:uikit:full: host_benchmark.p95_us +38.6% (162096us -> 224594us)
  - WARN: ios:arm64-sim:solid:full: sdk_action_rtt_us.p50_us regressed 39726us -> 294321us (> 2.5x/+200ms)
  - WARN: ios:arm64-sim:uikit:full: host_benchmark.p50_us +92.6% (16598us -> 31965us)
  - WARN: ios:arm64-sim:uikit:full: host_benchmark.p95_us +91.8% (16662us -> 31965us)
  - WARN: macos:arm64:solid:bench: host_benchmark.p95_us +42.0% (35205us -> 49985us)
