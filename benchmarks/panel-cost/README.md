# Cost of repeated Core panels

## Historical scope

The values below belong to the 2026-12-12 GPUI run. The original [source snapshot](https://github.com/tims-SP/Cavetto/tree/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790) and [measurement metadata](summary.json) identify the workload and its environment. Keep these measurements separate from the current [Rune renderer](../../docs/specs/rune-backend.md).

This Linux diagnostic measures the panel comparison from the [shell and skin proposal](https://github.com/tims-SP/Cavetto/pull/45). Each fresh process opens one 1000 × 620 GPUI window. One trusted Rust fixture is installed under one or eight distinct Core application identities. Each installation runs a single live generation and an independent serial worker. Placement i uses provider i mod 8. Every placement mounts its own Scene with local IDs 1–5, button listener, focus state and HostStateTable.

The workload is deliberately small. These panels do not exercise the six desktop products, their network and media pipelines, a JS engine or a multi-process sandbox. Xvfb receives XTest mouse input through xdotool on an isolated display. A GPUI canvas callback marks the paint pass. GPU completion, compositor presentation, physical input and T4 remain unmeasured.

## Recorded run

Each case ran in four separate processes. Together they contributed 432 measured window frames, 428 adjacent paint intervals and 48 input responses per case. Times are pooled p50 / p95 in milliseconds. The three commit counts represent visible label updates, hidden label updates and input responses, in that order.

| Workload | Commits | Update | Build tree | Through paint | Paint interval |
|---|---:|---:|---:|---:|---:|
| 1 visible | 432 + 0 + 48 | 0.100 / 0.167 | 0.237 / 0.361 | 1.832 / 3.067 | 16.008 / 18.375 |
| 20 visible | 8,640 + 0 + 48 | 0.252 / 0.375 | 0.861 / 1.212 | 10.002 / 12.409 | 16.004 / 32.069 |
| 12 visible, 8 hidden updating | 5,184 + 3,456 + 48 | 0.285 / 0.489 | 0.632 / 1.120 | 6.786 / 12.414 | 16.042 / 32.773 |
| 12 visible, 8 hidden paused | 5,184 + 0 + 48 | 0.221 / 0.421 | 0.683 / 1.154 | 6.964 / 13.221 | 16.068 / 35.239 |

| Workload | Mouse-up to worker entry | Mouse-up to commit | Mouse-up to paint marker |
|---|---:|---:|---:|
| 1 visible | 0.096 / 1.918 | 7.076 / 13.036 | 9.139 / 15.124 |
| 20 visible | 0.099 / 0.493 | 3.367 / 15.638 | 13.253 / 36.037 |
| 12 visible, 8 hidden updating | 0.109 / 1.708 | 5.990 / 16.773 | 13.352 / 30.185 |
| 12 visible, 8 hidden paused | 0.126 / 3.006 | 6.323 / 17.961 | 13.449 / 37.601 |

Process memory is the p50 in MiB, rounded to one decimal place. The first three resource counts are taken before removal.

| Workload | Instances | Host tables | Host entries | RSS | PSS | Private | RSS detached | RSS closed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 visible | 1 | 1 | 5 | 170.3 | 141.7 | 132.2 | 170.3 | 170.3 |
| 20 visible | 8 | 20 | 100 | 174.3 | 145.1 | 136.2 | 174.3 | 174.3 |
| 12 visible, 8 hidden updating | 8 | 20 | 100 | 173.7 | 145.0 | 135.7 | 173.7 | 173.7 |
| 12 visible, 8 hidden paused | 8 | 20 | 100 | 173.8 | 144.6 | 135.7 | 173.8 | 173.8 |

## Interpretation

Going from one visible panel to twenty increased the median time through the paint marker from 1.832 to 10.002 ms. All 192 clicks reached their intended placements. The 95th percentile of the mouse-up to paint interval rose from 15.124 to 36.037 ms. This includes waiting for the next eligible frame. The timing starts inside the application.

Pausing hidden label changes eliminated 3,456 commits, or 40% of scripted display updates. The median update stage fell by 0.064 ms. Neither the paint interval nor the input tail improved in this run. Skip purely visual updates when hidden if the provider can reconstruct current state on reveal. Keep independent media or task work running when required. These data offer no evidence for adding a snapshot cache.

With twenty visible panels the process used about 4 MiB more RSS than the single-panel case. All twenty Host tables and 100 node entries became unreachable on detach, while the eight provider workers remained. Closing the providers then released those eight workers and reduced the open file descriptor count from 30 to 22 in every multi-panel process. RSS stayed approximately level through both steps. The short observation period demonstrates logical cleanup and gives no long-run bound on memory retention.

## Procedure and scope

- The [fixture](https://github.com/tims-SP/Cavetto/blob/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790/crates/cavetto-gpui-host-renderer/examples/panel_cost.rs) first renders all mounted panels for 24 frames. Two cases then hide the last eight panels. A hidden panel remains mounted, keeps its Host state, rejects button routing and is omitted from the GPUI tree. The hidden workload still commits new labels to those Scenes. The suspended workload skips those updates. Independent provider workers stay live in both cases.
- After 16 settling frames, every active panel receives one scripted label update per render for 108 measured frames. The Host generates these changes deterministically and commits each batch through Core. A click leads to a separate commit. Setup, hiding and cleanup are outside the counts.
- The [runner](https://github.com/tims-SP/Cavetto/blob/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790/tools/bench/run_panel_cost.py) rotates case order across four rounds. For each new process it reads painted button centers and injects twelve clicks about 75 ms apart. With multiple panels the sequence visits all eight providers and repeated placements from the first four. The single panel receives all twelve clicks. The Host checks the rendered revision, owner, mount and local target, then asks that provider's worker for a label change. The Host polls for replies at render time. The runner verifies the exact target order.
- In [frames.csv](frames.csv), update time includes label generation, Scene commits and polling input replies. Tree time covers Host synchronization and element construction. Through paint includes those stages and subsequent layout up to the final paint marker. Paint intervals compare adjacent markers in the same process, excluding the first measured frame. In [clicks.csv](clicks.csv), durations start at GPUI mouse-up capture and end at worker entry, the response commit and the paint marker in that commit's frame. Latency before the Host receives the event is excluded.
- [resources.csv](resources.csv) records Linux smaps_rollup RSS, proportional set size and private clean plus private dirty memory for the whole application process, including the software renderer. It also records open file descriptors, threads, Core instances, owner threads, mounts, live Host tables observed via weak references, and retained entries. Measurements follow the initial warm-up, measured frames, 14 empty frames after detach, and 14 more after closing providers. The app asserts that late input and commits fail for every removed mount and that focus clears. It verifies worker shutdown independently from dropping views.
- [summary.json](summary.json) records the source and binary hashes, environment and counts. Sorted sample index round((N−1)×q) with ties rounded to even defines each reported quantile. The four per-case process samples per memory phase are descriptive. No allocator trimming was requested. Paint periods in this shared cloud environment are diagnostics only.

## Reproduce the historical diagnostic

Use [the original checkout](https://github.com/tims-SP/Cavetto/tree/2c7a219d27e72f261bbbc8a8215b8d1b99f1c790) with the environment specified below. These commands apply only to that revision. A Rune measurement needs a separately identified build, workload and driver.

Use the repository's pinned GPUI checkout and Linux desktop dependencies, including a working Vulkan driver, Xvfb and xdotool. Start from the repository root. For a software run, set VK_DRIVER_FILES to your Mesa lavapipe ICD. The runner creates and tears down its own Xvfb display with a 1280 × 900 screen and temporary private state. The driver argument records the environment and does not configure Vulkan.

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_INCREMENTAL=false \
  cargo build --locked -p cavetto-gpui-host-renderer --example panel_cost
python3 tools/bench/run_panel_cost.py --driver 'Mesa lavapipe Vulkan' \
  --out /tmp/cavetto-panel-cost
```

These samples use unoptimized development builds. A separate optimized build can be passed via `--binary`. Compare runs only within the same profile and renderer environment.

## Current measurement procedure

Run the [native panel workload](../../crates/cavetto-bench-core/examples/panel_cost.rs) from the repository root with the locked dependencies. Install Xvfb and xdotool and identify the actual renderer and driver. Use a fresh output directory with [the current runner](../../tools/bench/run_panel_cost.py). The driver label must describe the observed environment.

```sh
cargo build --locked -p cavetto-bench-core --example panel_cost --profile bench-release
python3 tools/bench/run_panel_cost.py --binary target/bench-release/examples/panel_cost \
  --driver "$CAVETTO_PANEL_DRIVER" --out "$(mktemp -d)"
```

Set `CAVETTO_PANEL_DRIVER` before starting the runner. Compare only like workloads with the same revision, profile, backend and rendering environment. The historical unoptimized samples above cannot serve as a Rune release baseline.
