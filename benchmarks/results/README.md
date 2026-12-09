# Cavetto — Unified 6-Platform Solid 2.0 Standard Baseline

- **Schema**: `cavetto-standard-baseline/v1`
- **Commit SHA**: `485e79e41fdc04e5d20a0d7e2e709e90812494e2`
- **CI Run ID**: `48392642588`
- **Generated (UTC)**: `2026-12-09T20:19:50.857702+00:00`
- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)

> Replaces the retired legacy `BenchView` + `click.js` + `gpui-pre 0.3.6` dual-framework benchmark matrix (`Run 46936065076`). All rows below execute on real `cavetto-gpui-host-renderer` (`Zed v1.30.2`, including `crates/cavetto-gpui-android-backend`) driven by `tests/ts/run-runtime-suite.ts` + thin OS input Smoke launchers.

## L3 TypeScript Contract & Solid 2.0 Reactive Microbench (Node VM)

| Framework | UIKit Exports | Demo Flow (ms) | Natural Mutations | Matched Step P50 (µs) | T4 |
|---|---:|---:|---:|---:|---|
| `solid` | 81/81 | 43.95 | 44756 | 30 | `null` |

## L4–L6 Six-Platform Live Host Results

| Platform | Arch | Backend | Framework | Mode | First Frame (ms) | Action RTT P50 (µs) | Host Bench `T0→T3` P50 / P95 (µs) | 20×/N× Replay Total (ms) | DB5 Backend |
|---|---|---|---|---|---:|---:|---:|---:|---|
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `solid` | `full` | 1034.15 | 193515 | 93200 / 137285 | 20× / 6547.52 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `uikit` | `full` | 2284.33 | 197552 | 84621 / 162096 | - | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `solid` | `full` | 645.56 | 39726 | 15644 / 16613 | 20× / 1215.27 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `uikit` | `full` | 202.36 | 63287 | 16598 / 16662 | - | `mobile_sandbox_sqlite` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `bench` | 205.75 | - | 47902 / 48013 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `full` | 383.77 | 48789 | 47853 / 47996 | 20× / 5729.55 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `uikit` | `full` | 99.99 | 44721 | 47867 / 48097 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `bench` | 195.61 | - | 33263 / 35205 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `full` | 795 | 33465 | 33317 / 35115 | 20× / 4082.28 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `uikit` | `full` | 96.76 | 28091 | 33169 / 35353 | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `redux` | `full` | - | 110451 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `solid` | `full` | - | 102482 | sdk_ui_act_fallback | 5× / 2313.23 | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `uikit` | `full` | - | 132091 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `bench` | 328.72 | - | 16020 / 18293 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `full` | 197.2 | 57512 | 15708 / 16197 | 20× / 7887.68 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `uikit` | `full` | 178.24 | 372373 | 15682 / 30888 | - | `native_sqlite_wal` |

## Regression Gate Summary

- **Hard Violations**: `0`
- **Soft VM Jitter Warnings**: `0`
