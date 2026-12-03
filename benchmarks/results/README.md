# GPUI Runtime Lab — Unified Same-SHA Acceptance Report (G1–G5)

- **Commit SHA**: `1b13e98988cbc82d3a6d31fa3131758e2b5a9b09`
- **CI Run ID**: `46936065076`
- **G2 Verified Packages**: `19`
- **G3 Live Hermes → Render Cells Passed**: `18`
- **G4 GPU Present / E2E Hardware**: `0` (`null`, excluded from non-hardware scope)

> Scope boundary: the G3 cells below are live runtime/benchmark integration evidence (HBC-triggered framework callback updates through Hermes/JSI/Scene to GPUI benchmark `Render` callbacks), not full interactive GPUI E2E. The HBC helper does not exercise a GPUI host input event or hit testing, and the native BenchView is not the complete framework Scene Host Renderer. See [the iterative testing and debugging guide](../../docs/ITERATIVE_TESTING_AND_DEBUGGING.md).

## G1 / G2 / G3 / G5 Architecture & Package Matrix

| Target ID | OS | Arch | Rust Target | Support Status | G1 Build | G2 Pkg | G3 Live Cells | Backend Tier |
|---|---|---|---|---|---|---|---:|---|
| linux-x86_64 | linux | x86_64 | `x86_64-unknown-linux-gnu` | supported_build_package_run | PASS | PASS | 2 | official-zed-v1.30.2 |
| linux-aarch64 | linux | aarch64 | `aarch64-unknown-linux-gnu` | supported_build_package_run | PASS | PASS | 2 | official-zed-v1.30.2 |
| windows-x86_64 | windows | x86_64 | `x86_64-pc-windows-msvc` | supported_build_package_run | PASS | PASS | 2 | official-zed-v1.30.2 |
| windows-arm64 | windows | aarch64 | `aarch64-pc-windows-msvc` | unsupported | UNSUPPORTED | UNSUPPORTED | 0 | official-zed-v1.30.2 |
| macos-arm64 | macos | aarch64 | `aarch64-apple-darwin` | supported_build_package_run | PASS | PASS | 2 | official-zed-v1.30.2 |
| macos-x86_64 | macos | x86_64 | `x86_64-apple-darwin` | supported_build_package_run | PASS | PASS | 2 | official-zed-v1.30.2 |
| ios-arm64-sim | ios | arm64-sim | `aarch64-apple-ios-sim` | supported_build_package_run | PASS | PASS | 2 | official-zed-v1.30.2 |
| ios-x86_64-sim | ios | x86_64-sim | `x86_64-apple-ios` | supported_build_package | PASS | PASS | 0 | official-zed-v1.30.2 |
| ios-arm64-device | ios | arm64-device | `aarch64-apple-ios` | supported_build_package | PASS | PASS | 0 | official-zed-v1.30.2 |
| android-arm64-v8a | android | arm64-v8a | `aarch64-linux-android` | supported_build_package_run | PASS | PASS | 2 | independent-community-backend |
| android-x86_64 | android | x86_64 | `x86_64-linux-android` | supported_build_package_run | PASS | PASS | 2 | independent-community-backend |
| android-armeabi-v7a | android | armeabi-v7a | `armv7-linux-androideabi` | unsupported | UNSUPPORTED | UNSUPPORTED | 0 | independent-community-backend |
| web-wasm32 | web | wasm32 | `wasm32-unknown-unknown` | supported_build_package_run | PASS | PASS | 2 | official-zed-v1.30.2 |

## G4 Paired Framework Comparison (T0 -> T2 Entry, µs)

| Platform | Target | Svelte/Solid Raw P50 | Svelte/Solid Matched-Renderer P50 | Svelte/Solid Rust-Control P50 | Svelte/Solid P99 | Outliers >50ms |
|---|---|---:|---:|---:|---:|---:|
| android | `aarch64-linux-android` | 11236 / 5939 | 17687 / 11699 | 1446 / 1083 | 46759 / 19870 | 1 / 0 |
| android | `x86_64-linux-android` | 4002 / 3013 | 10680 / 7098 | 560 / 502 | 18263 / 10069 | 0 / 0 |
| ios | `aarch64-apple-ios-sim` | 13784 / 14034 | 4728 / 5467 | 5942 / 6052 | 16330 / 16159 | 0 / 0 |
| linux | `aarch64-unknown-linux-gnu` | 26922 / 27155 | 34567 / 34875 | 35380 / 35501 | 27131 / 27319 | 0 / 0 |
| linux | `x86_64-unknown-linux-gnu` | 27235 / 27463 | 34963 / 35206 | 35558 / 35634 | 28283 / 28397 | 0 / 0 |
| macos | `aarch64-apple-darwin` | 8268 / 8226 | 8510 / 7379 | 9039 / 8619 | 17927 / 17387 | 0 / 0 |
| macos | `x86_64-apple-darwin` | 8489 / 11685 | 8250 / 5407 | 9154 / 14319 | 16864 / 16696 | 0 / 0 |
| web | `wasm32-unknown-unknown` | 13440 / 16990 | 29660 / 29655 | 11415 / 13780 | 25530 / 31980 | 0 / 1 |
| windows | `x86_64-pc-windows-msvc` | 1075 / 809 | 2432 / 1745 | 1271 / 1424 | 16315 / 16315 | 0 / 0 |
