# DOM-PLT — Platform and Benchmark

[Catalog](../catalog.json) · [Target matrix](../../../tools/matrix_spec.json) · [Build and CI runbook](../../specs/devtools-and-ci-runbook.md)

## Platform responsibilities

Each target declares its OS, architecture, execution environment, package format and support scope in the matrix. Build, archive inspection, installed launch, input, persistence and presentation are separate checks. Keep physical hardware, simulators, emulators, headless sessions and virtual displays distinct.

- [FTR-PLT-001](../feature-catalog.md#ftr-plt-001) covers Release packaging and [independent artifact inspection](../../../tools/verify_package.py). An artifact must launch outside its build directory and ship the runtime assets required by the target.
- [FTR-PLT-002](../feature-catalog.md#ftr-plt-002) requires [Rune](../../specs/rune-backend.md) rendering and actual input on Linux, Windows, macOS, Android, iOS and Web. Check platform-specific event loops and asset loading with the same application flows.
- [FTR-PLT-003](../feature-catalog.md#ftr-plt-003) covers the [Android entry point](../../../crates/cavetto-dev-host-android/src/lib.rs), installation, surface recreation, pause and resume, text input and rendering. Record ABI and device separately.
- [FTR-PLT-006](../feature-catalog.md#ftr-plt-006) verifies [the pinned dependency graph](../../../tools/verify_rune_dependencies.py::verify_graph). Validate the source and transitive graph before attributing results to a renderer.

## Measurement

[FTR-PLT-004](../features/FTR-PLT-004-layered-benchmark-matrix-gate.md) links the native and browser workloads to their reporting formats. Record the commit, packages, target and device for comparable measurements. Release benchmark success alone cannot establish end-user installation or interactive acceptance.

[FTR-PLT-005](../feature-catalog.md#ftr-plt-005) tracks Apple presentation measurements. The retired probe cannot measure the new renderer. A replacement requires an appropriate public timing source and a reproducible physical Mac run. Leave T4 explicitly null in ordinary benchmark reports. Keep any future hardware timings in a separate evidence record with the clock domain and presentation boundary identified.
