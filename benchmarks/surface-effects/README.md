# IR18 / IR19 · Concurrent GPUI roots, compositing and hit testing

## Historical scope

The results and reproduction commands below apply to the [original checkout](https://github.com/tims-SP/Cavetto/tree/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790). Use the [current procedure](#current-measurement-procedure) for a fresh [Rune](../../docs/specs/rune-backend.md) run. Keep all previously recorded samples and hashes separate.

## Historical reproduction

Use a prepared Linux desktop development checkout with X11, Vulkan, Xvfb, xauth, xdotool and ImageMagick `import`. The driver focuses its own GPUI window and sends native mouse events. Run it on a private X display. This capture used Mesa lavapipe, a four-CPU quota shared with other work and the debug profile with debug symbols disabled. Set `VK_DRIVER_FILES` to the installed lavapipe Vulkan ICD file to reproduce the software backend.

```sh
python3 tools/prepare_gpui_source.py --profile base
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_INCREMENTAL=false
cargo test --locked -p cavetto-gpui-host-renderer --test clip_hit
cargo build --locked -p cavetto-gpui-host-renderer --example surface_effects
xvfb-run -a -s '-screen 0 1280x900x24' python3 tools/bench/run_surface_effects.py \
  --display 'Xvfb 1280x900x24, Mesa lavapipe Vulkan' --out /tmp/ir18
xvfb-run -a -s '-screen 0 1280x900x24' python3 tools/bench/run_surface_effects.py \
  --display 'Xvfb 1280x900x24, Mesa lavapipe Vulkan' --out /tmp/ir18-background --background
python3 -m unittest tools.tests.test_surface_effects
```

## Visual and input evidence

The 960×200 window contains four adjacent 240×200 roots. They reuse every Scene node ID, public ID and track ID. Each has a separate Host table, motion domain and event sink. An active meter changes width at a different rate per root. Every root draws a translated red/blue card under a rectangular ancestor clip. `plain` keeps these transforms, `effects` adds radius-6 content blur and multiply blending, and `overlay` adds a radius-6 backdrop filter above the card. The probe changes the translation from 76 to 56 and clip width from 156 to 132 on alternate roots without remounting.

[before.json](before.json) retains the original failure. The first card received a click at (185, 65) where the X11 pixel was gray (128, 128, 128), beyond the clip ending at x=172. GPUI had mapped the pointer into child space while leaving the inherited clip in parent space. The Cavetto compositor patch now keeps ancestor masks in their own coordinate systems and shares them with the Host geometry probe. The Rust regression also tests moving a previously fully masked child into view.

[probes.json](probes.json) contains 192 RGB samples and the actual event sequence after the fix. At (132, 65) the sharp blue seam became (55, 0, 73) with content blur and multiply. At (142, 48) the overlay changed (0, 0, 128) to (11, 0, 117). The driver matched all 66 visible clicks to the expected root and card. None of the 54 clicks in old or clipped areas dispatched. The x=157 probe changed from a hit to a miss only on resized roots. Each run checks pixels and events separately from timing.

## Timing observations

Each of six cases ran three times in a fresh process, reversing case order in the middle round. [frames.csv](frames.csv) includes ten warmup paints per trial at negative sample indices and 900 measured paints in total. The driver validates independent animated widths, WGPU layer and blur counters, and [report.json](report.json) records process high-water RSS sampled from Linux VmHWM. The compositor pool contains reusable targets. Its size excludes other renderer and process memory.

| Focused case | Paint interval p50 / p95 (ms) | Encode p50 / p95 (ms) | Intervals over 25 ms | Pooled KiB | Max process MiB |
|---|---:|---:|---:|---:|---:|
| 1-plain | 15.99 / 17.45 | 1.16 / 5.75 | 5/150 | 64 | 154.8 |
| 1-effects | 16.00 / 16.45 | 2.74 / 8.29 | 6/150 | 1152 | 157.6 |
| 1-overlay | 16.00 / 20.08 | 3.82 / 9.06 | 7/150 | 1296 | 158.6 |
| 4-plain | 15.99 / 16.30 | 2.08 / 2.92 | 0/150 | 256 | 155.2 |
| 4-effects | 16.00 / 35.87 | 6.80 / 21.22 | 33/150 | 1440 | 159.3 |
| 4-overlay | 16.00 / 33.02 | 10.13 / 18.26 | 18/150 | 1728 | 161.8 |

The four-root overlay case used 1,728 KiB of compositor targets and median encode time rose to 10.13 ms from 2.08 ms for four plain roots. Both effects cases had long intervals over 25 ms. The shared machine had other active workloads, so tail ordering between those cases needs a controlled recheck. The initial [unfocused control](unfocused/report.json) also captured [900 intervals](unfocused/frames.csv), all over 25 ms with medians near 48 ms even for one plain root. This led to the explicit focus step in the runner. Its earlier driver hash predates the focus option. Both captures used the same binary.

`through_paint_us` spans the start of the view render through a final GPUI canvas paint marker. `paint_interval_us` spans consecutive markers. The marker reads the latest WGPU counters from the preceding submission. `frame_encode_ms` is CPU wall time for WGPU encoding through queue submission, which may include waiting. These samples do not measure GPU execution duration, T4 presentation, physical input latency or refresh-rate compliance. This diagnostic covers simultaneous visible roots in one window. Hidden-app scheduling, device loss, and physical-device behavior remain unmeasured.

## Current measurement procedure

Build the [current example](../../crates/cavetto-rune-host-renderer/examples/surface_effects.rs) and start the [runner](../../tools/bench/run_surface_effects.py) on a fresh Xvfb display. Set `CAVETTO_DISPLAY` to the actual screen configuration and renderer observed for the run. Install Xvfb, xauth, xdotool and ImageMagick. Use a separate output directory with `--background` for unfocused windows.

```sh
cargo build --locked --profile bench-release -p cavetto-rune-host-renderer --example surface_effects
xvfb-run -a -s '-screen 0 1280x900x24' python3 tools/bench/run_surface_effects.py \
  --binary target/bench-release/examples/surface_effects --out "$(mktemp -d)" \
  --display "$CAVETTO_DISPLAY"
```

These commands define a new run. This report contains no measured Rune baseline.
