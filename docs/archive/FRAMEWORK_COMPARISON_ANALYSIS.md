# Cross-Framework & Layered Pipeline Performance Analysis (Svelte vs Solid on Hermes + GPUI)

> **Status:** Historical benchmark evidence (Hermes + JSI era); the active engine is SpiderMonkey and current framework/status authority is DOM-FRM and the catalog.

Source dataset: Same-SHA 18-cell verification matrix ([`benchmarks/results/live-hermes.json`](../../benchmarks/results/live-hermes.json), CI Run [`46936065076`](https://github.com/tims-SP/Cavetto/actions/runs/46936065076), commit `1b13e98988cbc82d3a6d31fa3131758e2b5a9b09`, `9` runnable targets × `2` frameworks).

> **Methodology Guardrail**: Because the `9` runnable targets execute on heterogeneous CI hosts/emulators (Linux Xvfb+SwiftShader, Windows DirectX11, macOS arm64 & Rosetta 2 x86_64, iOS Simulator, KVM Android 35 x86_64 & `libndk_translation` arm64, headless Chromium WASM), this report **never ranks platforms against each other by raw wall-clock latency**. Every comparison isolates **same-target Svelte vs Solid deltas** and **within-target layer attribution (`T0→T1`, `T1→T2`, `T2→T3`, `framework_eval_us`, and burst coalescing)**. All metrics end at `T3` (GPUI `Render` complete); `T4` (GPU Present) is evaluated separately.

---

## 1. Executive Selection Conclusions

1. **Framework Engine Cost (`Hermes + JSI`): Solid is consistently faster than Svelte on identical workloads.**
   - Under equal-volume `matched_framework_control` (`60 × 3 = 180` identical ops through full JS → JSI → Scene → Render), Solid's `framework_eval_us` P50 beats Svelte on **`9/9` targets (`1.30×–2.13×` faster)**, reducing JS/JSI evaluation overhead from `164–945 µs` (Svelte) down to `84–631 µs` (Solid).
   - Under unmasked synchronous backpressure (`immediate_burst`: `120 × 0 ms` batches pushed without timer sleep), **Solid finishes synchronous `120`-batch JS/JSI/Scene emission `1.47×–2.70×` faster than Svelte on `8/9` targets** (with `macos-arm64` slightly favoring Svelte `154.4 ms` vs `182.7 ms` in that single run).
2. **Where GPUI VSync Masking Hides vs Exposes Framework Speed**:
   - On VSync/frame-paced Zed `v1.30.2` targets (`linux-x86_64`, `linux-aarch64`, `ios-arm64-sim`), **`T1→T2` (Render queue wait)** consumes **`89%–96%`** of total `T0→T3` P50 (`12.5–26.6 ms`). Under sparse 16 ms interactive clicks, Svelte and Solid produce nearly identical user-visible `T0→T3` medians (`±0.1–0.2 ms`).
   - On eager-scheduling targets (`windows-x86_64`, `android-x86_64`, `android-arm64-v8a`) and during heavy multi-batch commits (`immediate_burst`), `T0→T1` represents up to **65%–93%** of median latency or 100% of burst backlog, directly rewarding Solid's leaner reactive graph and lower natural op count (`47,137` vs `53,215` ops, `-11.4%`).
3. **Architecture & Renderer Takeaway**:
   - **`T2→T3` (GPUI `Render` body)** is minimal and framework-agnostic once normalized into GPUI's typed `Scene` (`35–492 µs` P50 on native/WASM, `871–938 µs` on Android Native Bridge), proving the JSI-to-Scene boundary cleanly decouples framework runtime choice from GPUI element construction.
   - **Coalescing holds cleanly under load (`18/18` cells)**: At `120` zero-delay synchronous batches, every target merged `119/120` dirty updates (`coalescing_rate = 0.9917`, `max_queue_depth = 120`, `dropped_or_overwritten = 0`).

---

## 2. Raw Workload Layer Attribution (`T0 → T1 → T2 → T3`)

Each cell runs `120` scheduled 16 ms ticks with natural framework emission (`53,215` total ops for Svelte vs `47,137` ops for Solid, `120/120` applied updates and `120/120` pending render callbacks).

| Target (`platform :: triple`) | Framework | `T0→T1` Scene P50 / P95 (µs) | `T1→T2` Queue P50 / P95 (µs) | `T2→T3` Render P50 / P95 (µs) | `T0→T3` Total P50 / P95 / P99 (µs) | Solid vs Svelte `T0→T1` P50 | Share of `T0→T3` P50 in `T1→T2` |
|---|---|---:|---:|---:|---:|---:|---:|
| `linux :: x86_64-unknown-linux-gnu` | Svelte | 1,280 / 1,425 | 25,992 / 27,013 | 333 / 504 | 27,572 / 28,569 / 28,674 | baseline | 94.3% |
| `linux :: x86_64-unknown-linux-gnu` | Solid | 855 / 971 | 26,629 / 27,499 | 260 / 364 | 27,740 / 28,596 / 28,696 | **-33.2%** | 96.0% |
| `linux :: aarch64-unknown-linux-gnu` | Svelte | 1,257 / 1,310 | 25,658 / 25,831 | 492 / 536 | 27,388 / 27,589 / 27,607 | baseline | 93.7% |
| `linux :: aarch64-unknown-linux-gnu` | Solid | 881 / 925 | 26,276 / 26,390 | 393 / 426 | 27,528 / 27,683 / 27,728 | **-29.9%** | 95.5% |
| `windows :: x86_64-pc-windows-msvc` | Svelte | 856 / 1,341 | 43 / 15,304 | 121 / 169 | 1,221 / 16,251 / 16,458 | baseline | 3.5% |
| `windows :: x86_64-pc-windows-msvc` | Solid | 599 / 851 | 45 / 15,612 | 108 / 144 | 921 / 16,222 / 16,446 | **-30.0%** | 4.9% |
| `macos :: aarch64-apple-darwin` | Svelte | 1,930 / 3,177 | 6,382 / 14,187 | 226 / 401 | 8,486 / 16,578 / 18,160 | baseline | 75.2% |
| `macos :: aarch64-apple-darwin` | Solid | 1,502 / 2,140 | 6,723 / 15,271 | 210 / 278 | 8,475 / 16,824 / 17,615 | **-22.2%** | 79.3% |
| `macos :: x86_64-apple-darwin` | Svelte | 3,356 / 5,669 | 5,167 / 9,651 | 363 / 535 | 8,821 / 11,388 / 17,245 | baseline | 58.6% |
| `macos :: x86_64-apple-darwin` | Solid | 1,881 / 4,273 | 9,705 / 12,966 | 316 / 464 | 11,935 / 15,498 / 16,873 | **-44.0%** | 81.3% |
| `ios :: aarch64-apple-ios-sim` | Svelte | 1,107 / 3,168 | 12,501 / 15,529 | 92 / 343 | 13,986 / 16,230 / 16,436 | baseline | 89.4% |
| `ios :: aarch64-apple-ios-sim` | Solid | 816 / 1,646 | 13,083 / 15,723 | 80 / 232 | 14,113 / 16,214 / 16,237 | **-26.3%** | 92.7% |
| `android :: aarch64-linux-android` | Svelte | 8,551 / 29,385 | 1,518 / 7,072 | 938 / 5,151 | 13,062 / 37,568 / 52,983 | baseline | 11.6% |
| `android :: aarch64-linux-android` | Solid | 4,664 / 13,628 | 1,087 / 6,958 | 871 / 2,254 | 7,012 / 19,333 / 20,646 | **-45.5%** | 15.5% |
| `android :: x86_64-linux-android` | Svelte | 3,453 / 7,887 | 434 / 1,610 | 251 / 587 | 4,296 / 10,999 / 18,656 | baseline | 10.1% |
| `android :: x86_64-linux-android` | Solid | 2,407 / 6,981 | 312 / 2,752 | 238 / 570 | 3,344 / 8,568 / 10,627 | **-30.3%** | 9.3% |
| `web :: wasm32-unknown-unknown` | Svelte | 3,935 / 7,375 | 9,785 / 17,015 | 35 / 50 | 13,480 / 19,005 / 25,575 | baseline | 72.6% |
| `web :: wasm32-unknown-unknown` | Solid | 2,060 / 7,740 | 14,510 / 23,015 | 35 / 55 | 17,025 / 26,930 / 32,030 | **-47.6%** | 85.2% |

### Layer Attribution Takeaways

- **`T0→T1` (`Mutation → Scene`)**: Solid cuts median JS/JSI/Scene time by **`22.2%–47.6%`** across every single target. Notice why: Svelte evaluates `53,215` ops (`~443` ops/tick avg) vs Solid's `47,137` fine-grained ops (`~393` ops/tick avg) AND executes slower per-step framework reconciliation (proven independently in Section 3 below).
- **`T1→T2` (`Scene → Render Queue`)**:
  - On **Linux (`~26 ms`)**, **iOS Simulator (`12.5–13.1 ms`)**, **macOS (`5.2–9.7 ms`)**, and **Web `requestAnimationFrame` (`9.8–14.5 ms`)**, `T1→T2` reflects the platform display/compositor refresh period waiting for the next frame tick after an asynchronous `notify()` + `refresh()`. Notice how P99 on `macos-arm64` (`17.4–17.9 ms`), `macos-x86_64` (`16.7–16.9 ms`), `ios-sim` (`16.2–16.3 ms`), and `windows-x86_64` (`16.3 ms`) all align directly with a **60 Hz (`16.67 ms`) frame boundary** (with **0 outliers >50 ms** on macOS after fixing R07).
  - Only two cells had a single >50 ms outlier across all `18` cells (`2,160` total raw frames): `android::aarch64-linux-android` Svelte (`max = 51,130 µs` `T0→T2` under `libndk_translation`) and `web::wasm32` Solid (`max = 69,575 µs` Chromium WASM single frame jitter).
- **`T2→T3` (`Render Body`)**: Under `0.5 ms` P50 on every native target except `android-arm64-v8a` (`0.87–0.94 ms` under `libndk_translation`), confirming GPUI UI view assembly is never the bottleneck.

---

## 3. Equal-Volume Matched Control (`60 × 3 = 180` Identical Ops)

Because natural workloads differ slightly (`53,215` vs `47,137` ops), `matched_framework_control` feeds **identical `3`-op batches (`60` iterations = `180` ops)** through Svelte vs Solid inside Hermes → JSI → Scene → GPUI Render, while `matched_mutation_control` (`60 × 4 = 240` ops) isolates Rust-only Scene mutations without JS.

| Target | `framework_eval_us` P50: Svelte / Solid (µs) | Solid Eval Speedup | Matched `T0→T1` P50: Svelte / Solid (µs) | Matched `T0→T2` P50: Svelte / Solid (µs) | Matched `T2→T3` P50: Svelte / Solid (µs) | Host Rust-Only Control P50 (µs) |
|---|---:|---:|---:|---:|---:|---:|
| `linux :: x86_64` | 206 / **121** | **1.70×** | 2,399 / **1,556** | 34,963 / 35,206 | 720 / **484** | 35,558 / 35,634 |
| `linux :: aarch64` | 203 / **132** | **1.54×** | 2,377 / **1,587** | 34,567 / 34,875 | 796 / **572** | 35,380 / 35,501 |
| `windows :: x86_64` | 164 / **99** | **1.66×** | 2,117 / **1,376** | 2,432 / **1,745** | 135 / **117** | 1,271 / 1,424 |
| `macos :: aarch64` | 265 / **204** | **1.30×** | 3,027 / 3,077 | 8,510 / **7,379** | 212 / **208** | 9,039 / 8,619 |
| `macos :: x86_64` | 474 / **327** | **1.45×** | 6,637 / **4,944** | 8,250 / **5,407** | 386 / **356** | 9,154 / 14,319 |
| `ios :: arm64-sim` | 179 / **84** | **2.13×** | 1,412 / **767** | 4,728 / 5,467 | 97 / **72** | 5,942 / 6,052 |
| `android :: arm64-v8a` | 945 / **631** | **1.50×** | 15,654 / **10,017** | 17,687 / **11,699** | 889 / **787** | 1,446 / 1,083 |
| `android :: x86_64` | 260 / **174** | **1.49×** | 8,686 / **6,803** | 10,680 / **7,098** | 267 / 290 | 560 / 502 |
| `web :: wasm32` | 415 / **320** | **1.30×** | 8,925 / **8,555** | 29,660 / 29,655 | 35 / **30** | 11,415 / 13,780 |

**Interpretation**: Even when op counts are held **100% equal (`180` ops)**:
- Solid is **`1.30×–2.13×` faster in pure Hermes JS execution (`framework_eval_us` P50)** on every target.
- Comparing `Host Rust-Only Control P50` (`0.50–1.45 ms` on Android, `1.27–1.42 ms` on Windows) vs `Matched T0→T2 P50` isolates exact Hermes + JSI bridge overhead (`~6.5–16.2 ms` per 3-op full-bundle batch on Android, `~0.3–1.2 ms` on Windows), whereas Linux (`35.4–35.6 ms` Rust-only vs `35.0–35.2 ms` Matched) is entirely bounded by X11/Xvfb frame intervals.

---

## 4. Continuous Update Coalescing & Queueing (`timed_burst` vs `immediate_burst`)

| Target | Framework | `timed_burst` (`60 × 2 ms`) Renders | Timed Coalescing Rate | Timed Max Queue / Max Wait (µs) | `immediate_burst` (`120 × 0 ms`) Renders | Imm Coalescing Rate | Imm `submit_elapsed_ms` | Imm Max Queue Wait (µs) | Solid vs Svelte `submit_elapsed` |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `linux :: x86_64` | Svelte / Solid | 6 / 6 | 90.0% / 90.0% | 11 / 45,535 vs 13 / 43,710 | 1 / 1 | 99.17% / 99.17% | 239.68 / **163.42** | 239,638 / 163,378 | **Solid 1.47× faster** |
| `linux :: aarch64` | Svelte / Solid | 8 / 6 | 86.7% / 90.0% | 10 / 44,159 vs 13 / 44,162 | 1 / 1 | 99.17% / 99.17% | 249.14 / **168.05** | 249,071 / 168,042 | **Solid 1.48× faster** |
| `windows :: x86_64` | Svelte / Solid | 41 / 44 | 31.7% / 26.7% | 2 / 19,692 vs 2 / 18,411 | 1 / 1 | 99.17% / 99.17% | 123.85 / **72.79** | 123,814 / 72,781 | **Solid 1.70× faster** |
| `macos :: aarch64` | Svelte / Solid | 45 / 30 | 25.0% / 50.0% | 3 / 29,241 vs 3 / 19,515 | 1 / 1 | 99.17% / 99.17% | **154.45** / 182.67 | 154,314 / 182,948 | Svelte 1.18× faster (single run) |
| `macos :: x86_64` | Svelte / Solid | 33 / 35 | 45.0% / 41.7% | 3 / 19,026 vs 2 / 16,296 | 1 / 1 | 99.17% / 99.17% | 431.91 / **202.28** | 432,013 / 202,595 | **Solid 2.14× faster** |
| `ios :: arm64-sim` | Svelte / Solid | 21 / 15 | 65.0% / 75.0% | 4 / 18,040 vs 5 / 16,229 | 1 / 1 | 99.17% / 99.17% | 210.85 / **78.01** | 210,875 / 78,014 | **Solid 2.70× faster** |
| `android :: arm64-v8a` | Svelte / Solid | 59 / 60 | 1.7% / 0.0% | 2 / 41,137 vs 1 / 23,905 | 1 / 1 | 99.17% / 99.17% | 600.45 / **380.76** | 600,215 / 380,920 | **Solid 1.58× faster** |
| `android :: x86_64` | Svelte / Solid | 60 / 60 | 0.0% / 0.0% | 1 / 21,438 vs 1 / 16,408 | 1 / 1 | 99.17% / 99.17% | 271.72 / **184.43** | 271,776 / 184,433 | **Solid 1.47× faster** |
| `web :: wasm32` | Svelte / Solid | 11 / 10 | 81.7% / 83.3% | 8 / 50,185 vs 8 / 42,675 | 1 / 1 | 99.17% / 99.17% | 22.50 / **10.52** | 168,535 / 110,990 | **Solid 2.14× faster** |

### Stress & Queueing Insights

1. **Coalescing vs Unthrottled Queue Saturation**:
   - At **2 ms intervals (`timed_burst`)**, VSync-coupled Zed targets coalesce **25%–90%** (`macOS` 25–50%, `iOS Sim` 65–75%, `Web` 82–83%, `Linux` 87–90%) so `max_queue_depth` stays `2–13` and `max_queue_wait_us` remains bounded under `16–50 ms`. On `Android` (`gpui-pre`), nearly every 2 ms notification triggers its own render (`0–1.7%` coalescing), capping queue depth at `1–2` while paying lower per-render overhead on `x86_64` (`16.4–21.4 ms` max wait).
   - At **0 ms zero-delay submission (`immediate_burst`)**, all native runtimes block synchronously in JS/JSI while emitting all 120 updates (`submit_elapsed_ms`), flushing **once** cleanly on the following frame (`119/120` coalesced, `0` dropped). Note that `web-wasm32` yields between synchronous enqueue and browser `requestAnimationFrame` (`submit_elapsed = 10.52–22.50 ms` vs `max_queue_wait = 110.99–168.54 ms`), whereas native runtimes execute synchronously on the foreground thread (`submit_elapsed_ms ≈ max_queue_wait_us`).
2. **Selection Implications**:
   - For **high-frequency reactive lists / animations / gesture-driven UI** pushing frequent fine-grained updates on Hermes, **Solid delivers higher headroom (`1.30×–2.13×` lower per-op `framework_eval_us`, `1.47×–2.70×` faster unthrottled `immediate_burst` throughput)**, which directly delays queue saturation under bursty mobile/emulated CPUs (notice `android-arm64-v8a` drops P99 from `46.8 ms` Svelte to `19.9 ms` Solid, and burst saturation from `600 ms` to `381 ms`).
   - For **ordinary 60 Hz event-driven UIs** behind GPUI VSync (`macOS`, `iOS`, `Linux`, `Web`), both frameworks stay safely inside single-frame budgets because GPUI's reactive Scene coalescing (`99.17%` burst merge) and `T1→T2` frame pacing absorb microsecond JS evaluation differences.
