# GPUI Runtime Lab — Unified 6-Platform x 4-Framework Standard Baseline

- **Schema**: `gpui-standard-baseline/v1`
- **Commit SHA**: `aff8dcbbbc4df4537ce43e6797a5e14376af5962`
- **CI Run ID**: `47639392930`
- **Generated (UTC)**: `2026-12-06T10:48:22.847995+00:00`
- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)

> Replaces the retired legacy `BenchView` + `click.js` + `gpui-pre 0.3.6` dual-framework benchmark matrix (`Run 46936065076`). All rows below execute on real `gpui-framework-host` (`Zed v1.30.2`, including `crates/gpui_android`) driven by `tests/ts/run-runtime-suite.ts` + thin OS input Smoke launchers.

## L3 TypeScript Contract & 4-Framework Reactive Microbench (Node VM)

| Framework | UIKit Exports | Demo Flow (ms) | Natural Mutations | Matched Step P50 (µs) | T4 |
|---|---:|---:|---:|---:|---|
| `solid` | 66/66 | 43.54 | 46754 | 47 | `null` |
| `svelte` | 66/66 | 41.75 | 52465 | 33 | `null` |
| `vue` | 66/66 | 41.03 | 45700 | 68 | `null` |
| `react` | 66/66 | 41.37 | 47412 | 229 | `null` |

## L4–L6 Six-Platform Live Host Results

| Platform | Arch | Backend | Framework | Mode | First Frame (ms) | Action RTT P50 (µs) | Host Bench `T0→T3` P50 / P95 (µs) | 20×/N× Replay Total (ms) | DB5 Backend |
|---|---|---|---|---|---:|---:|---:|---:|---|
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `react` | `full` | 1295.71 | 164991 | 91593 / 125846 | 3× / 722 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `solid` | `full` | 1440.67 | 210728 | 124303 / 203698 | 20× / 6742.61 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `svelte` | `full` | 1946.53 | 201770 | 136586 / 185777 | 3× / 988.47 | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `uikit` | `full` | 1071.84 | 103691 | 86636 / 97481 | - | `mobile_sandbox_sqlite` |
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `vue` | `full` | 1186.7 | 162353 | 133710 / 185149 | 3× / 858.49 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `react` | `full` | 191.32 | 68594 | 23070 / 28526 | 3× / 219.15 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `solid` | `full` | 1540.22 | 61717 | 23824 / 41348 | 20× / 1308.71 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `svelte` | `full` | 227.84 | 52704 | 15910 / 25400 | 3× / 204.82 | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `uikit` | `full` | 272.9 | 80953 | 30878 / 47745 | - | `mobile_sandbox_sqlite` |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `vue` | `full` | 222.47 | 70543 | 28035 / 33323 | 3× / 289.67 | `mobile_sandbox_sqlite` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `react` | `bench` | 2410.11 | - | 47832 / 48261 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `react` | `full` | 401.58 | 46660 | 47077 / 47416 | 5× / 1330.16 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `bench` | 950.19 | - | 47871 / 52038 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | `full` | 4312.59 | 64787 | 47263 / 47702 | 20× / 2244.2 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `svelte` | `bench` | 3863.54 | - | 47838 / 48280 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `svelte` | `full` | 452.58 | 52598 | 47061 / 47435 | 5× / 1156.02 | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `uikit` | `full` | 406.31 | 76187 | 45719 / 46114 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `vue` | `bench` | 1509.2 | - | 47822 / 48659 | - | `native_sqlite_wal` |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `vue` | `full` | 406.72 | 46157 | 47152 / 47442 | 5× / 866.31 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `react` | `bench` | 1102.34 | - | 33283 / 36368 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `react` | `full` | 126.85 | 45697 | 32887 / 35294 | 5× / 3368.85 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `bench` | 342.29 | - | 33260 / 46881 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `solid` | `full` | 919.53 | 29122 | 33135 / 35379 | 20× / 2850.45 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `svelte` | `bench` | 2735.2 | - | 33348 / 35952 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `svelte` | `full` | 139.2 | 29120 | 32742 / 35264 | 5× / 2853.82 | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `uikit` | `full` | 158.38 | 30111 | 32125 / 35118 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `vue` | `bench` | 562.68 | - | 33197 / 48341 | - | `native_sqlite_wal` |
| macos | `arm64` | `zed-v1.30.2-gpui_macos` | `vue` | `full` | 151.59 | 25293 | 32676 / 35445 | 5× / 1818.66 | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `react` | `full` | - | 163109 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `solid` | `full` | - | 162501 | sdk_ui_act_fallback | 5× / 2657.75 | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `solid` | `full` | - | 163177 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `svelte` | `full` | - | 163193 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `uikit` | `full` | - | 181514 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `vue` | `full` | - | 164146 | sdk_ui_act_fallback | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `react` | `bench` | 929.84 | - | 15821 / 29292 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `react` | `full` | 95.77 | 69703 | 15451 / 31093 | 5× / 3853.98 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `bench` | 235 | - | 16134 / 31470 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `solid` | `full` | 142.23 | 70476 | 15717 / 16310 | 20× / 3415.83 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `svelte` | `bench` | 2413.9 | - | 16052 / 30774 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `svelte` | `full` | 78.29 | 69095 | 15682 / 30742 | 5× / 3585.72 | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `uikit` | `full` | 97.38 | 79353 | 15150 / 30989 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `vue` | `bench` | 465.24 | - | 15774 / 29324 | - | `native_sqlite_wal` |
| windows | `amd64` | `zed-v1.30.2-gpui_windows` | `vue` | `full` | 97.76 | 66787 | 15759 / 29885 | 5× / 1953.5 | `native_sqlite_wal` |

## Regression Gate Summary

- **Hard Violations**: `0`
- **Soft VM Jitter Warnings**: `0`
