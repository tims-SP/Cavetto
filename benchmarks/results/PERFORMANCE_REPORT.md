# Cavetto — Dedicated 6-Platform Solid 2.0 Performance Report

- **Schema**: `cavetto-perf-baseline/v1`
- **Commit SHA**: `d6e384a337e0bd1780ec5e12d08d8372c0a719fb`
- **CI Run ID**: `50281269833`
- **Generated (UTC)**: `2026-12-18T12:00:03.829910+00:00`
- **Packaging**: standalone Release `solid` package per platform (stripped of dev RPC/Inspector/debugger; minified `NODE_ENV=production` JS/WASM)
- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)

## 1. Footprint, Cold Start, Memory & UIKit Symmetry

| Platform | Arch | Backend | Framework | Package Size | JS Bundle Size | Cold Start (ms) | Peak RSS (MiB) | UIKit Theme Ops / JS P50 | Burst 120× JS Total (ms) |
|---|---|---|---|---:|---:|---:|---:|---:|---:|
| android | `x86_64` | `official-zed-v1.30.2-gpui_android` | `solid` | 130.01 MiB | 62.7 KiB | 1322.85 | 407.4 | 12 ops / 548 µs | 30.37 |
| ios | `arm64-sim` | `official-zed-gpui_ios-v1.30.2` | `solid` | 37.09 MiB | 62.7 KiB | 1127.99 | 389.5 | 12 ops / 1201 µs | 20.40 |
| linux | `x86_64` | `zed-v1.30.2-gpui_linux` | `solid` | 66.28 MiB | 62.7 KiB | 3845.87 | 488.3 | 12 ops / 418 µs | 13.80 |
| macos | `aarch64` | `zed-v1.30.2-gpui_macos` | `solid` | 41.96 MiB | 62.7 KiB | 2520.41 | 386.1 | 12 ops / 309 µs | 7.36 |
| web | `wasm32` | `zed-v1.30.2-gpui_web` | `solid` | 16.44 MiB | 62.7 KiB | 1009.35 | 108.8 | 12 ops / 275 µs | 3.45 |
| windows | `x86_64` | `zed-v1.30.2-gpui_windows` | `solid` | 47.79 MiB | 62.7 KiB | 214.38 | 328.1 | 12 ops / 468 µs | 16.19 |

## 2. Standard 7 List Benchmark Operations (JS+Scene `T0→T1` P50 / `CV%`, `µs`)

| Platform | Framework | `create_1k` | `replace_1k` | `update_10th` | `select_row` | `swap_rows` | `append_1k` | `clear_rows` |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| android | `solid` | 50480 (25.7%) | 40876 (26.5%) | 1200 (56.8%) | 569 (33.0%) | 886 (40.3%) | 41398 (40.2%) | 5838 (30.2%) |
| ios | `solid` | 112781 (15.9%) | 146488 (21.9%) | 3501 (38.1%) | 435 (65.0%) | 3478 (91.0%) | 113022 (13.3%) | 28270 (34.0%) |
| linux | `solid` | 21992 (23.5%) | 25442 (40.1%) | 1127 (16.1%) | 628 (23.1%) | 916 (16.0%) | 23081 (7.4%) | 6104 (8.3%) |
| macos | `solid` | 19286 (23.7%) | 26633 (29.8%) | 741 (12.8%) | 394 (72.8%) | 641 (37.0%) | 21604 (29.1%) | 4019 (18.6%) |
| web | `solid` | 29070 (34.6%) | 33205 (10%) | 770 (16.7%) | 410 (33.7%) | 635 (75.2%) | 25585 (7.3%) | 5030 (5.4%) |
| windows | `solid` | 28076 (20.3%) | 34175 (64.1%) | 1309 (16.1%) | 608 (20.9%) | 893 (14.7%) | 27599 (7.9%) | 6001 (7.4%) |

## 3. End-to-End GPUI Frame Commit `T0→T3` P50 (`µs`)

| Platform | Framework | `create_1k` | `replace_1k` | `update_10th` | `select_row` | `swap_rows` | `append_1k` | `clear_rows` |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| android | `solid` | 143903 | 147189 | 127186 | 122449 | 127317 | 229925 | 63207 |
| ios | `solid` | 197878 | 230259 | 72898 | 62185 | 74496 | 252705 | 44466 |
| linux | `solid` | 126498 | 128401 | 95988 | 96027 | 95579 | 189251 | 20695 |
| macos | `solid` | 93100 | 107638 | 46084 | 47883 | 49112 | 134149 | 14776 |
| web | `solid` | 152145 | 161245 | 107860 | 108805 | 111800 | 236145 | 19585 |
| windows | `solid` | 146347 | 159469 | 83261 | 76338 | 77739 | 213765 | 19167 |

## 4. Regression Gate Summary

- **Hard Violations**: `0`
- **Soft VM Jitter Warnings**: `0`
