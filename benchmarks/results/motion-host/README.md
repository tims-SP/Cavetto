# B4 and T5.6 on the GPUI Host

## Historical scope

The results and reproduction commands below apply to the [original checkout](https://github.com/tims-SP/Cavetto/tree/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790). Use the [current procedure](#current-measurement-procedure) for a fresh [Rune](../../../docs/specs/rune-backend.md) run. Keep all previously recorded samples and hashes separate.

The [runner](https://github.com/tims-SP/Cavetto/blob/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790/tools/bench/run_motion_host.py) captures one complete
sequence from each browser workload under Chromium requestAnimationFrame.
It serves the original modules through local Playwright routing. Each native
run applies the same sequence of batches to a fresh Rust Scene in a real
[GPUI window](https://github.com/tims-SP/Cavetto/blob/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790/crates/cavetto-gpui-host-renderer/examples/motion_host.rs).
The Host samples its own live clock. JS and GPUI run in separate processes
and at different times. This isolates the native leg and excludes any timing
claim for IPC, the engine bridge, or end-to-end application response.

## Recorded local run

Elapsed times are in milliseconds. Each pair shows the median and 95th
percentile pooled over seven measured processes per case. The period columns
count paint intervals above each nominal budget, including outliers.

| Workload | Frames | Through paint | Paint interval | Above 60 Hz period | Above 120 Hz period | Trace evictions |
|---|---:|---:|---:|---:|---:|---:|
| B4 | 630 | 0.48 / 2.70 | 15.99 / 17.34 | 38/623 | 613/623 | 0 |
| T5.6-100 | 210 | 2.28 / 10.54 | 47.96 / 51.39 | 196/203 | 196/203 | 53,935 |
| T5.6-500 | 210 | 10.42 / 33.19 | 48.00 / 58.31 | 196/203 | 196/203 | 384,335 |
| T5.6-1000 | 210 | 21.20 / 36.88 | 47.96 / 54.81 | 202/203 | 203/203 | 797,335 |

Across 1,260 native updates, all 42 injected clicks reached the expected B4
target and no Host Motion command gaps were detected. T5.6 exceeded the
diagnostic trace capacity. The raw paint records remain available independently.

## Historical reproduction on Linux

Prepare the repository's pinned GPUI checkout as for other desktop runs.
Use a working Vulkan driver and install Chromium, Python Playwright, Xvfb,
xauth and xdotool. For a software run, select the machine's Mesa lavapipe ICD
using VK_DRIVER_FILES. Put the installed Chromium on PATH or pass its location
through the runner's --chromium option. Run from the repository root.

```sh
cargo build --locked --profile bench-release -p cavetto-gpui-host-renderer --example motion_host
xvfb-run -a -s '-screen 0 1280x900x24' python3 tools/bench/run_motion_host.py \
  --display 'Xvfb 1280×900, GPUI 800×720, Mesa lavapipe Vulkan' --clicks 6
python3 -m unittest discover -s tools/tests -p test_motion_host_baseline.py
```

Use a separate --out directory for exploratory runs. The runner alternates
case order, discards ten full warm-up rounds, and records seven rounds. A new
window process runs each case. Its initial Scene setup and JSON file loading
are excluded. The first update of each run is included in stage timings,
and has no preceding paint interval.

## Measurement boundaries

- B4 runs 90 updates over 64 cards with staggered opacity, spring reversals,
  shared bounds in both directions, cancellation, and component removal.
  Xdotool sends six X11 clicks to the first card using actual Host geometry.
  The native dispatcher validates the target and counts delivery. These
  clicks never re-enter the earlier JS capture. The browser report therefore
  has no corresponding input latency sample.
- T5.6 issues 30 updates each at 100, 500 and 1,000 tracks per update. Each
  row has a one-pixel requested height and a background. The Host checks
  the complete Motion sequence and resolved channel count at every paint
  marker. Channel count says nothing about clipping, occlusion, or whether
  individual pixels reached a display.
- `mutation_us` covers decoding the in-memory mutation values and committing
  the batch. `tree_us` covers Host synchronization, Motion sampling and GPUI
  element construction. `through_paint_us` starts before mutation and ends
  at an adjacent GPUI canvas paint callback. Deferred drawing and downstream
  GPU work may follow. `paint_interval_us` measures successive such markers.
  Counts above 1/60 s and 1/120 s describe these intervals. They cannot prove
  physical skipped frames or the display refresh rate. T4 remains null.
- `command_gaps` records missing commands before the Host consumes the Scene.
  `trace_evictions` independently counts older diagnostics removed from the
  4,096-event Motion trace ring. Trace eviction limits historical debugging
  even when every command reaches the Host.
- [Raw samples](samples.csv) preserve frame order and outliers.
  [Summary](summary.json) contains run metadata, the base commit and source
  hashes of the working tree, per-case browser reports, and pooled native
  distributions. Quantiles index the sorted array at round((N−1)×q/100)
  with ties rounded to even. This is a local reference for these workloads
  and this renderer environment. The separate [standard CI report](../README.md)
  retains its original six-platform evidence.

## Recovery and continuity checks

The [Scene tests](https://github.com/tims-SP/Cavetto/blob/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790/crates/cavetto-scene-mutation/tests/motion_gap.rs)
and [Host tests](https://github.com/tims-SP/Cavetto/blob/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790/crates/cavetto-gpui-host-renderer/tests/motion_resync.rs)
exercise the 1,000 → 4,097 lagging-reader case. The first available command
is 2,050. The Host refuses the whole dependent suffix, cancels ongoing
presentation once, exposes MOTION_SEQUENCE_GAP, restores accessibility policy
from the committed Scene and resumes at command 4,098. Until new commands
arrive, logical Scene attributes control presentation. Lost animation
trajectories cannot be reconstructed. A second up-to-date mount continues
independently.

The [Motion tests](https://github.com/tims-SP/Cavetto/blob/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790/crates/cavetto-motion/tests/continuity.rs) sample
size-only progress, reversal velocity, resize handoff, identity reuse,
reduced motion, idle scheduling and missing layouts. A shared transition
gets one layout opportunity to obtain its participants. If either is still
absent the Host drops the preview and renders the committed UI. These tests
use deterministic state and are separate from live paint timings.

```sh
cargo test --locked -p cavetto-motion -p cavetto-scene-mutation -p cavetto-gpui-host-renderer \
  --lib --test continuity --test motion_gap --test motion_resync
```

## Current measurement procedure

Build the [current example](../../../crates/cavetto-rune-host-renderer/examples/motion_host.rs) and start the [runner](../../../tools/bench/run_motion_host.py) on a fresh Xvfb display. Set `CAVETTO_DISPLAY` to the actual screen configuration and renderer observed for the run. Install Chromium, Playwright for Python, Xvfb, xauth and xdotool.

```sh
cargo build --locked --profile bench-release -p cavetto-rune-host-renderer --example motion_host
xvfb-run -a -s '-screen 0 1280x900x24' python3 tools/bench/run_motion_host.py \
  --binary target/bench-release/examples/motion_host --out "$(mktemp -d)" \
  --display "$CAVETTO_DISPLAY" --clicks 6
```

These commands define a new run. This report contains no measured Rune baseline.
