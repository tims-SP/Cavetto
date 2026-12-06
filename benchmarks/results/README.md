# Cavetto — Unified 6-Platform x 4-Framework Standard Baseline

- **Schema**: `gpui-standard-baseline/v1`
- **Commit SHA**: `faf645f5ffae1868306442d5e3bac13251e01f9e`
- **CI Run ID**: `47661156251`
- **Generated (UTC)**: `2026-12-06T14:45:18.181305+00:00`
- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)

> Replaces the retired legacy `BenchView` + `click.js` + `gpui-pre 0.3.6` dual-framework benchmark matrix (`Run 46936065076`). All rows below execute on real `cavetto-gpui-host-renderer` (`Zed v1.30.2`, including `crates/cavetto-gpui-android-backend`) driven by `tests/ts/run-runtime-suite.ts` + thin OS input Smoke launchers.

## L3 TypeScript Contract & 4-Framework Reactive Microbench (Node VM)

| Framework | UIKit Exports | Demo Flow (ms) | Natural Mutations | Matched Step P50 (µs) | T4 |
|---|---:|---:|---:|---:|---|
| `solid` | 66/66 | 44.57 | 46754 | 43 | `null` |
| `svelte` | 66/66 | 44.41 | 45849 | 48 | `null` |
| `vue` | 66/66 | 44.17 | 45508 | 63 | `null` |
| `react` | 66/66 | 42.63 | 47412 | 190 | `null` |

## L4–L6 Six-Platform Live Host Results

| Platform | Arch | Backend | Framework | Mode | First Frame (ms) | Action RTT P50 (µs) | Host Bench `T0→T3` P50 / P95 (µs) | 20×/N× Replay Total (ms) | DB5 Backend |
|---|---|---|---|---|---:|---:|---:|---:|---|
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `react` | `full` | 998.95 | 116353 | 83028 / 126153 | 3× / 781.74 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `solid` | `full` | 1635.95 | 98193 | 102091 / 140010 | 20× / 4440.1 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `svelte` | `full` | 1460.85 | 126065 | 103798 / 132228 | 3× / 999.03 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `uikit` | `full` | 1132.82 | 75340 | 71947 / 82783 | - | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `vue` | `full` | 982.19 | 212074 | 107289 / 128941 | 3× / 726.29 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `react` | `full` | 291.09 | 67354 | 16042 / 20723 | 3× / 212.81 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `solid` | `full` | 1551.36 | 65860 | 20776 / 27609 | 20× / 1431.52 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `svelte` | `full` | 266.35 | 90694 | 18501 / 25352 | 3× / 238.78 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `uikit` | `full` | 287.41 | 55496 | 16373 / 20697 | - | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `vue` | `full` | 205.39 | 53063 | 17233 / 19942 | 3× / 232.61 | `mobile_sandbox_sqlite` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `react` | `bench` | 2444.13 | - | 47759 / 48676 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `react` | `full` | 398.65 | 47241 | 47736 / 48108 | 5× / 1347.33 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `bench` | 886.43 | - | 47852 / 48397 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `full` | 3207.72 | 46168 | 47735 / 48302 | 20× / 2243.42 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `svelte` | `bench` | 3824.89 | - | 47817 / 48368 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `svelte` | `full` | 420.15 | 50364 | 47765 / 48046 | 5× / 1058.59 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `uikit` | `full` | 393.83 | 41385 | 47713 / 48053 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `vue` | `bench` | 1460.1 | - | 47794 / 49027 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `vue` | `full` | 389.59 | 54794 | 47735 / 48296 | 5× / 883.32 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `react` | `bench` | 1434.91 | - | 33325 / 35368 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `react` | `full` | 133.69 | 34571 | 33260 / 46976 | 5× / 4668.87 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `bench` | 232.85 | - | 33298 / 37108 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `full` | 1334.63 | 31735 | 33985 / 48117 | 20× / 2882.29 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `svelte` | `bench` | 2861.2 | - | 33518 / 49953 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `svelte` | `full` | 188.18 | 34132 | 33544 / 49938 | 5× / 3688.31 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `uikit` | `full` | 144.4 | 36194 | 33300 / 36974 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `vue` | `bench` | 662.32 | - | 33541 / 48180 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `vue` | `full` | 114.2 | 40368 | 34162 / 49997 | 5× / 2518.02 | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `react` | `full` | - | 162696 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `solid` | `full` | - | 167485 | sdk_ui_act_fallback | 5× / 2704.26 | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `solid` | `full` | - | 162818 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `svelte` | `full` | - | 167150 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `uikit` | `full` | - | 166034 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `vue` | `full` | - | 163432 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `react` | `bench` | 1642.32 | - | 15789 / 31749 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `react` | `full` | 108.26 | 64370 | 15735 / 16191 | 5× / 4054.14 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `bench` | 270.28 | - | 15826 / 17268 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `full` | 181.77 | 46901 | 16125 / 31075 | 20× / 3837.86 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `svelte` | `bench` | 3581.85 | - | 15834 / 17327 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `svelte` | `full` | 112.08 | 64327 | 15793 / 17034 | 5× / 3063.08 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `uikit` | `full` | 117.37 | 46311 | 15797 / 16815 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `vue` | `bench` | 659.84 | - | 15824 / 17387 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `vue` | `full` | 113.38 | 45162 | 15842 / 31256 | 5× / 2112.13 | `native_sqlite_wal` |

## Regression Gate Summary

- **Hard Violations**: `0`
- **Soft VM Jitter Warnings**: `0`
