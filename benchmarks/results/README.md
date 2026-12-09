# Cavetto — Unified 6-Platform x 4-Framework Standard Baseline

- **Schema**: `cavetto-standard-baseline/v1`
- **Commit SHA**: `7d85f0b`
- **CI Run ID**: `48356792982`
- **Generated (UTC)**: `2026-12-09T17:27:20.924528+00:00`
- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)

> Replaces the retired legacy `BenchView` + `click.js` + `gpui-pre 0.3.6` dual-framework benchmark matrix (`Run 46936065076`). All rows below execute on real `cavetto-gpui-host-renderer` (`Zed v1.30.2`, including `crates/cavetto-gpui-android-backend`) driven by `tests/ts/run-runtime-suite.ts` + thin OS input Smoke launchers.

## L3 TypeScript Contract & 4-Framework Reactive Microbench (Node VM)

| Framework | UIKit Exports | Demo Flow (ms) | Natural Mutations | Matched Step P50 (µs) | T4 |
|---|---:|---:|---:|---:|---|
| `solid` | 81/81 | 43.06 | 46754 | 24 | `null` |
| `svelte` | 81/81 | 43.52 | 45849 | 20 | `null` |
| `vue` | 81/81 | 42.74 | 45508 | 39 | `null` |
| `react` | 81/81 | 43.9 | 47412 | 109 | `null` |

## L4–L6 Six-Platform Live Host Results

| Platform | Arch | Backend | Framework | Mode | First Frame (ms) | Action RTT P50 (µs) | Host Bench `T0→T3` P50 / P95 (µs) | 20×/N× Replay Total (ms) | DB5 Backend |
|---|---|---|---|---|---:|---:|---:|---:|---|
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `react` | `full` | 1405.24 | 233679 | 121137 / 143231 | 3× / 931.09 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `solid` | `full` | 1716.25 | 187429 | 123938 / 150398 | 20× / 6715.07 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `svelte` | `full` | 1429.04 | 298225 | 133818 / 200231 | 3× / 1006.33 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `uikit` | `full` | 1009.7 | 297229 | 101397 / 109053 | - | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `vue` | `full` | 1845.66 | 219122 | 127529 / 149393 | 3× / 910.61 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `react` | `full` | 235.27 | 86996 | 16138 / 24142 | 3× / 168.86 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `solid` | `full` | 1878.87 | 56576 | 15838 / 18413 | 20× / 1466.09 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `svelte` | `full` | 231.16 | 57329 | 16439 / 17930 | 3× / 171.1 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `uikit` | `full` | 224.56 | 28401 | 16397 / 16520 | - | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `vue` | `full` | 241.98 | 65629 | 16465 / 18974 | 3× / 176.47 | `mobile_sandbox_sqlite` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `react` | `bench` | 644.92 | - | 47889 / 48017 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `react` | `full` | 85.18 | 46117 | 47809 / 47923 | 5× / 3443.22 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `bench` | 170.41 | - | 47856 / 48006 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `full` | 5366.57 | 47942 | 47808 / 47936 | 20× / 3777 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `svelte` | `bench` | 1560.93 | - | 47852 / 48023 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `svelte` | `full` | 83.96 | 43450 | 47890 / 47978 | 5× / 3267.15 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `uikit` | `full` | 86.61 | 45638 | 47776 / 47928 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `vue` | `bench` | 325.73 | - | 47857 / 47996 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `vue` | `full` | 85.06 | 44605 | 47685 / 47969 | 5× / 2112.66 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `react` | `bench` | 1440.55 | - | 33145 / 35305 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `react` | `full` | 172.9 | 41284 | 34435 / 50705 | 5× / 5414.27 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `bench` | 425.48 | - | 33415 / 49794 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `full` | 1277.79 | 37251 | 33943 / 49127 | 20× / 4200.99 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `svelte` | `bench` | 3497.39 | - | 33520 / 47312 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `svelte` | `full` | 209.47 | 36476 | 33436 / 37856 | 5× / 4803.44 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `uikit` | `full` | 183.68 | 33246 | 33278 / 48580 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `vue` | `bench` | 674.41 | - | 33470 / 37255 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `vue` | `full` | 291.53 | 30459 | 34407 / 67580 | 5× / 2982.29 | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `react` | `full` | - | 103840 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `redux` | `full` | - | 108569 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `solid` | `full` | - | 102161 | sdk_ui_act_fallback | 5× / 2072.09 | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `svelte` | `full` | - | 102274 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `uikit` | `full` | - | 130006 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `vue` | `full` | - | 103072 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `react` | `bench` | 1366.68 | - | 15783 / 31231 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `react` | `full` | 89.4 | 723996 | 16012 / 30646 | 5× / 5136.91 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `bench` | 225.32 | - | 15778 / 31553 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `full` | 302.55 | 71591 | 15770 / 15884 | 20× / 3959.32 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `svelte` | `bench` | 2705.82 | - | 15780 / 17729 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `svelte` | `full` | 84.59 | 110412 | 15781 / 29495 | 5× / 3682.03 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `uikit` | `full` | 96.44 | 63725 | 15692 / 31200 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `vue` | `bench` | 525.49 | - | 15933 / 18241 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `vue` | `full` | 90 | 150589 | 15710 / 16570 | 5× / 2885.39 | `native_sqlite_wal` |

## Regression Gate Summary

- **Hard Violations**: `0`
- **Soft VM Jitter Warnings**: `0`
