# Host responsiveness implementation and local evidence

> **Status:** Implementation evidence snapshot (historical Hermes-era measurements with current SpiderMonkey Host behavior audit); current status belongs to the catalog and DOM-SCN.

This is the implementation companion to the [IR01–IR20 research questions](../research/RESPONSIVENESS_ARCHITECTURE_RESEARCH.md#7-future-validation-plan-not-executed). It covers the Rust Scene, the shared GPUI renderer and the native development Host. The historical probes below used the Hermes-era Host, Linux x86-64, Rust 1.100.1, five virtual CPUs on AMD EPYC 9V45, the pinned Zed v1.30.2 checkout and Mesa software Vulkan. Only the Scene comparison used an optimized build. All other historical timings are diagnostic samples in the unoptimized Cargo test profile; they are not SM5 performance claims. Current default Host tests execute SpiderMonkey bundles. Physical input, display presentation, hardware refresh rates and cross-platform physical parity remain unmeasured.

## Current SpiderMonkey Host audit (2026-12)

- `crates/cavetto-dev-host/Cargo.toml` now has `default = ["spidermonkey"]` and no Hermes feature; [responsiveness tests](../../crates/cavetto-dev-host/tests/responsiveness.rs) compile `cavetto_spidermonkey::Bundle` and start the dev Host through the current SpiderMonkey worker path.
- Desktop acceptance invokes the non-ignored responsiveness suite (`--lib --test responsiveness --test renderer_responsiveness --bin cavetto-web-bridge`) and explicitly runs the 100 ms / 500 ms input-overlap probe on Linux. Cross-platform runtime workflows also run the desktop responsiveness tests on their matrix targets.
- The behavior checks in the scenario table remain the executable mapping for IR01–IR20 under the current Host; numeric timings and Scene CPU tables in this document are preserved as the earlier Hermes-era snapshot, not a fresh SM5 measurement.
- Still open: release-build comparison, scenario-by-scenario SM5 timing capture and review, debugger-paused / expired-prefetch / fair-scheduling R6-C5 evidence, and real input, IME, touch arbitration, thermal/power and physical display latency measurements.

## What changed

### Publication and frame identity

[Scene](../../crates/cavetto-scene-mutation/src/lib.rs) holds an immutable revision behind one `Arc`. A batch stages a new revision with shared unchanged nodes. Success replaces the revision, and errors leave every reader on the last complete state. `same_snapshot` checks identity across independent producers that can both report revision 1. The writer still copies the node map for each batch. Long-lived readers retain older revisions.

The [native worker](../../crates/cavetto-dev-host/src/lib.rs) synchronizes inspectors outside the shared Scene lock. It swaps Scene and dispatch metadata together and reclaims retired data after unlocking. A capacity-one channel coalesces redraw notifications. A blocked inspector can delay its own worker.

The [JS queue](../../crates/cavetto-dev-host/src/js_queue.rs) coalesces only adjacent, unacknowledged observations carrying absolute drag movement or list demand. The entire event route, generation and Scene revision must match. Text, clicks, gesture boundaries, commands with replies and other changes preserve FIFO order. At 256 pending entries the queue rejects new control requests before execution with `JS_QUEUE_OVERLOADED`. The UI never waits for space or a JS turn. The queue checks the timer deadline between commands even during a backlog. These controls limit duplicate work and control requests. There is no hard byte limit on distinct, lossless inputs. A single long-running JS turn still delays further JS processing.

A reload stages a new VM and rejects failed or duplicate replacements. The old VM remains usable on failed startup. A generation-scoped guard prevents debug control calls from dereferencing a retired VM. A successful replacement clears old geometry and input state. Host-injected input checks the requested generation and painted Scene. A named target with a newer pending logical revision fails explicitly. JS dispatch to a retired generation also fails.

The Host exports `last_publish_wait_ns`, `last_publish_hold_ns`, `last_paint_gap_us`, `superseded_timings`, `stale_dispatches`, `failed_dispatches` and `failed_timer_polls`. The `js_queue` object records depth, peak, oldest pending age, latest and maximum wait, coalescing, rejection and closure. Paint gaps measure CPU paint callbacks. The matched benchmark requires a new paint with a matching generation and dispatch and fails for missing or ambiguous samples. T0 starts when the JS command runs, so it excludes prior queueing. T1 follows dispatch and Scene application. T2 begins the GPUI render body. The body duration ends at tree construction, while the total interval runs through the paint callback. `t4_gpu_present_latency_ms` stays null.

### Local input and Motion

[HostStateTable](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/host_state.rs) skips node reconciliation on unchanged snapshots while continuing to evaluate environment and Motion changes. Each layout clears previous geometry, including recycled rows. Controls record their outer GPUI prepaint bounds, accumulated transform and inherited clip. Focusing a button therefore leaves its target coordinates stable even when the focus ring adds a border. Motion requests frames while time can advance work, plus a bounded opportunity to collect missing shared bounds. A lagging Motion consumer reports a log gap and cancels discontinuous work.

Text edits refresh GPUI immediately. A cooperating provider echoes the Host event's `input_epoch` in the Scene attribute `inputEpoch` with its authoritative value. Earlier and future replies cannot overwrite local edits. Unversioned inputs preserve local edits on unrelated refreshes but accept a changed explicit value. Providers needing out-of-order protection should echo the epoch.

[Direct drag](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/drag.rs) is opt-in. Use an enabled `drag` listener, numeric `inputEpoch` starting at 0, absolute positioning and pixel `left` and `top`. GPUI selects the initial hit. The Host then captures a single primary mouse pointer in that window. Event values carry `phase` (start, move, end or cancel), proposed `position` and sampled `velocity`. A provider accepts or rejects a drop by returning the terminal epoch and its chosen coordinates. Pending feedback stays local through intermediate acknowledgements. Removal, listener replacement or a hidden target retires capture. Native IME composition, touch arbitration and automatic gesture-to-spring selection remain outside this path.

### Virtual lists and inline images

The [GPUI renderer](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/renderer.rs) supports a sparse `virtual_list`. Set `itemCount` to the logical size, `itemOffset` to the first resident index, `itemHeight` to a fixed logical height, and `overscan` to the number of extra rows, capped at 64. Children supply a contiguous resident slice. Missing rows reserve height and have no input handler. GPUI prepaint determines the actual visible interval. Changed demand emits `rangechange` with half-open `start`, `end`, `visibleStart` and `visibleEnd` in the event value. The Host places about three quarters of the extra rows ahead and switches direction on reversal. Deferred requests check the latest demand and layout identity. Providers own data fetching, cancellation and retention. Supplying 100,000 children still creates 100,000 Scene nodes.

The [viewport cache](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/viewport.rs) reuses GPUI Image handles for unchanged inline sources. Each Host retains at most 64 entries and 4 MiB of encoded bytes. On a demand change it can warm one adjacent resident image row, limited to a single-frame inline PNG up to 512 × 512 pixels and a data URI of at most 64 KiB. No speculative network request is issued. Changing direction replaces the old interest. GPUI can finish work already submitted and reuse a valid asset elsewhere. These limits apply to encoded cache entries. GPUI manages pixel decoding, atlas residency and GPU storage separately.

Render statistics expose cache bytes, hits, conversions, conversion time, evictions, prefetch count, measured and requested ranges, resident coverage and prefetch replacements. `rows_bound` counts resident rows in the visible range. The image probe below checks pixels separately.

## Reproduce

Use the [Linux prerequisites](../README.md#run-the-linux-applications) and the current SpiderMonkey Host archive setup. The two timed probes are ignored by default and run explicitly to avoid making scheduler timing and a software Vulkan driver mandatory for a normal unit run. The existing Linux text Goldens initially differed with this machine's default font fallback. A process-local DejaVu font configuration reproduced the checked-in images with the original tolerances.

```sh
python3 tools/prepare_gpui_source.py --fetch --profile android
cargo test --locked -p cavetto-motion -p cavetto-scene-mutation
cargo test --locked -p cavetto-dev-host --lib --test responsiveness -- --include-ignored --test-threads=1 --nocapture
fonts=$(mktemp)
printf '%s\n' '<fontconfig><dir>/usr/share/fonts/truetype/dejavu</dir></fontconfig>' > "$fonts"
FONTCONFIG_FILE="$fonts" cargo test --locked -p cavetto-gpui-host-renderer --lib --tests -- --include-ignored --test-threads=1 --nocapture
rm "$fonts"
```

### Scene CPU comparison

The [publication example](../../crates/cavetto-scene-mutation/examples/publication.rs) edits one text leaf, swaps a copy under an uncontended mutex and takes 32 independent callback snapshots. It verifies both old and new values. The timed sections exclude final destruction, layout, rendering and IPC. The table gives the median of three alternating runs' p50 and p95 in nanoseconds. Each run discards ten warmups and measures 100 iterations. Very short samples approach clock overhead.

| Nodes | Build | Edit p50 / p95 | Publish p50 / p95 | 32 snapshots p50 / p95 |
|---:|---|---:|---:|---:|
| 1,001 | 68883c6 | 14,192 / 14,802 | 6,770 / 6,950 | 205,907 / 327,289 |
| 1,001 | Shared revision | 6,439 / 6,560 | 40 / 40 | 451 / 451 |
| 10,001 | 68883c6 | 161,972 / 230,014 | 67,682 / 103,505 | 2,239,108 / 3,752,436 |
| 10,001 | Shared revision | 67,000 / 92,498 | 40 / 41 | 451 / 470 |

Use the same example source for both versions. Run from the repository root with baseline commit 68883c6 available.

```sh
baseline=$(mktemp -d)
git archive 68883c6 crates/cavetto-motion crates/cavetto-platform-core crates/cavetto-scene-mutation | tar -x -C "$baseline"
mkdir -p "$baseline/crates/cavetto-scene-mutation/examples"
cp crates/cavetto-scene-mutation/examples/publication.rs "$baseline/crates/cavetto-scene-mutation/examples/"
printf '%s\n' '[workspace]' 'members = ["crates/*"]' 'resolver = "2"' > "$baseline/Cargo.toml"
for i in 1 2 3
do
  cargo run --release --manifest-path "$baseline/Cargo.toml" -p cavetto-scene-mutation --example publication
  cargo run --release --locked -p cavetto-scene-mutation --example publication
done
```

### Measured media workload

The Linux `rendered_thumbnails_survive_decode_pressure_and_reversal` probe uses 96 distinct 128 × 128 PNGs, a 180 × 270 GPUI headless window at scale 1, ten 26-pixel rows per viewport, 24 scrolls including jumps and reversals, and four background threads running 96 GPUI pixel decodes each. The four threads apply additional CPU pressure independently of the visible GPUI asset pipeline. Three refresh/readback intervals intersected all four decoder loops in this run. The shared machine had other development activity during this sample.

| Stage | Samples | p50 µs | p95 µs | p99 µs |
|---|---:|---:|---:|---:|
| Background GPUI `to_image_data` | 384 | 1,166 | 2,048 | 7,120 |
| Scroll request through parked GPUI dispatcher | 24 | 2,343 | 43,781 | 122,840 |
| WGPU frame encode through queue submission | 24 | 430 | 6,675 | 28,617 |
| Offscreen screenshot including readback | 24 | 945 | 23,326 | 102,497 |

The WGPU counter advanced once per capture. The last two stages overlap. The probe does not isolate texture upload, GPU execution or physical presentation. It checks ten row-center samples after queued work settles per capture. All 240 matched the expected colors exactly. Of 25 prefetches, 21 entered view with decoded pixels already verified before scrolling, three were replaced and one remained ahead. There were 126 encoded image conversions, 62 evictions and 44,608 encoded bytes retained at the end. Process RSS started at 136,812 KiB and reached 163,260 KiB at sampled boundaries. This includes the software renderer and test infrastructure. These samples cannot establish a maximum memory footprint or continuous blank-area duration.

## Scenario coverage

| ID | Executable check | Evidence boundary |
|---|---|---|
| IR01, IR02 | [Native worker and GPUI test window](../../crates/cavetto-dev-host/tests/responsiveness.rs) | Current test runs real SpiderMonkey loops of 100 and 500 ms; Linux CI asserts both overlap samples. Historical Hermes-era run took 3,341 and 4,535 µs for click/key injection and advanced the first visible row 0 → 2 → 4 inside the measured JS intervals. |
| IR03, IR17 | [Virtual list and media tests](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/viewport.rs) | A 100,000-item list with only three Scene nodes jumped to 90,000, reversed to 89,980 and returned. Eleven visible rows requested ranges 89,997..90,020, 89,971..89,994 and 89,997..90,020. The sparse test intentionally includes unbound rows. |
| IR04, IR16 | [Media probes](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/viewport.rs) | Decoded pixels, reversal, cache pressure and submitted offscreen frames are measured above. |
| IR05, IR10 | [Worker isolation and reload tests](../../crates/cavetto-dev-host/tests/responsiveness.rs) | Two workers publish 65 batches each. Holding one inspector still permits reads and peer progress. A blocked worker receives start, the latest of 4,096 moves and release, then surfaces a JS exception. A due timer fires ahead of 16 queued controls. Failed startup retains the old operational VM. Successful reload rejects old dispatch. Terminating a permanently hung VM is a separate engine concern. |
| IR06, IR13 | [Drag](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/drag.rs) and [input reconciliation](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/host_state.rs) | Eight moves survive a delayed reply, one release reaches the provider, rejection restores the chosen position and late replies cannot move it again. |
| IR07, IR09, IR20 | [Motion continuity](../../crates/cavetto-motion/tests/continuity.rs) and [Host resynchronization](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/tests/motion_resync.rs) | Reverse and resize preserve position and velocity. Absent participants get a bounded layout opportunity. Reduced motion resolves spatial work once. The paired-root test reverses a preview, withdraws the target and restores focus to the surviving provider. Enter then activates only that provider under reduced motion. Screen reader behavior still requires separate validation. |
| IR08, IR14, IR18 | [Two mounted provider roots](../../crates/cavetto-dev-host/tests/renderer_responsiveness.rs) | Independent Feed and Board mounts share local IDs. GPUI routes clicks on moving, partially clipped buttons. The trusted test Host copies only declared geometry, rejects the other Scene and explicitly evicts the proxy on unmount. Mount authorization and revocation remain the trusted caller's responsibility. |
| IR11, IR12, IR15 | [Spring and cadence tests](../../crates/cavetto-dev-host/tests/renderer_responsiveness.rs) | Positive and negative launch velocities change displacement. Four retargets preserve position and velocity. Mixed 8 and 16 ms logical steps reach the same 96 ms sample. |
| IR19 | [Compositor tests](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/tests/compositor_gpu.rs) | WGPU raster checks cover transforms, blur, backdrop, blend and opacity. [Nested hit tests](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/tests/clip_hit.rs) check moving clips in GPUI. |


The [surface effects report](../../benchmarks/surface-effects/README.md) records independent X11 hit and pixel probes. The [B4 and T5.6 report](../../benchmarks/results/motion-host/README.md) preserves the optimized measurements and source hashes from that run. After changing control geometry, a separate one-round debug replay verified 90 B4 updates, all six X11 clicks, and 30 updates at each T5.6 size with zero Motion command gaps. The [desktop regression](../../tools/test_core_desktop.py) also passed both launches with scoped input, file contents, conflict and recovery checks. These reruns check behavior only.
