# Cavetto — Dedicated 6-Platform Solid 2.0 Performance Report

- **Schema**: `cavetto-perf-baseline/v1`
- **Commit SHA**: `485e79e41fdc04e5d20a0d7e2e709e90812494e2`
- **CI Run ID**: `48389640831`
- **Generated (UTC)**: `2026-12-09T20:01:18.259118+00:00`
- **Packaging**: standalone Release `solid` package per platform (stripped of dev RPC/Inspector/debugger; minified `NODE_ENV=production` HBC/WASM)
- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)

## 1. Footprint, Cold Start, Memory & UIKit Symmetry

| Platform | Arch | Backend | Framework | Package Size | HBC/JS Size | Cold Start (ms) | Peak RSS (MiB) | UIKit Theme Ops / JS P50 | Burst 120× JS Total (ms) |
|---|---|---|---|---:|---:|---:|---:|---:|---:|
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `solid` | 72.14 MiB | 228.6 KiB | 1584.24 | 660.7 | 12 ops / 493 µs | 33.24 |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `solid` | 13.90 MiB | 228.6 KiB | 1338.98 | 619.7 | 12 ops / 302 µs | 32.48 |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | 39.61 MiB | 228.6 KiB | 2577.51 | 681.2 | 12 ops / 451 µs | 11.11 |
| macos | `aarch64` | `zed-v1.30.2-gpui_macos` | `solid` | 14.73 MiB | 228.6 KiB | 1325.78 | 618.5 | 12 ops / 326 µs | 6.14 |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `solid` | 16.07 MiB | 59.6 KiB | 826.85 | 167.5 | 12 ops / 255 µs | 5.27 |
| windows | `x86_64` | `zed-v1.30.2-gpui_windows` | `solid` | 18.58 MiB | 228.6 KiB | 136.25 | 537.8 | 12 ops / 353 µs | 10.54 |

## 2. Standard 7 List Benchmark Operations (JS+Scene `T0→T1` P50 / `CV%`, `µs`)

| Platform | Framework | `create_1k` | `replace_1k` | `update_10th` | `select_row` | `swap_rows` | `append_1k` | `clear_rows` |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| android | `solid` | 111055 (20.8%) | 127027 (36.6%) | 1514 (25.1%) | 533 (32.2%) | 1239 (31.6%) | 119401 (70.8%) | 12305 (28.0%) |
| ios | `solid` | 95105 (25.0%) | 212655 (51.1%) | 1275 (61.1%) | 354 (53.4%) | 1276 (74.6%) | 116675 (82.0%) | 14016 (42.9%) |
| linux | `solid` | 94436 (21.3%) | 111010 (65.9%) | 1619 (9.9%) | 616 (28.1%) | 1376 (27.1%) | 96878 (103.4%) | 10503 (10.5%) |
| macos | `solid` | 101528 (17.8%) | 100366 (65.9%) | 1148 (25.1%) | 341 (40.5%) | 1146 (85.7%) | 96891 (68.8%) | 8563 (28.8%) |
| web | `solid` | 32955 (13.6%) | 34765 (10%) | 890 (24.2%) | 475 (41.3%) | 615 (46.8%) | 35840 (11.6%) | 6170 (5.4%) |
| windows | `solid` | 83415 (15.8%) | 152086 (63.0%) | 1672 (53.6%) | 540 (31.8%) | 1508 (22.3%) | 94125 (95.6%) | 11330 (24.2%) |

## 3. End-to-End GPUI Frame Commit `T0→T3` P50 (`µs`)

| Platform | Framework | `create_1k` | `replace_1k` | `update_10th` | `select_row` | `swap_rows` | `append_1k` | `clear_rows` |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| android | `solid` | 228680 | 241067 | 152421 | 145901 | 148433 | 338269 | 67565 |
| ios | `solid` | 189786 | 293502 | 64401 | 53637 | 61553 | 291411 | 36513 |
| linux | `solid` | 199799 | 217633 | 96747 | 96955 | 95746 | 291005 | 32975 |
| macos | `solid` | 182742 | 181330 | 48179 | 52952 | 51790 | 203353 | 24773 |
| web | `solid` | 164495 | 173815 | 112900 | 117325 | 116055 | 264040 | 17060 |
| windows | `solid` | 193338 | 272043 | 85886 | 83187 | 83257 | 283561 | 26256 |

## 4. Regression Gate Summary

- **Hard Violations**: `0`
- **Soft VM Jitter Warnings**: `0`
