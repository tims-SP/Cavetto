# DOM-PLT — Platform & Benchmark

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-PLT`)

## 1. Domain Boundary & Responsibilities

Owns target OS × architecture support boundaries, official Zed [`v1.30.2`](../../specs/gpui-backend.md) vs bounded Android backend alignment, Release binary/package verification, layered `T0–T3` cross-platform benchmarking (`G1–G5` acceptance gates), and targeted hardware/Metal `T4` diagnostics.

## 2. Explicit Non-Goals

- Does **not** include physical iOS/Android devices in CI acceptance scope.
- Does **not** fill unmeasured `T4` (`gpu_present_latency_ms` / `end_to_end_latency_ms`) fields in CI matrix reports (`tools/collect_matrix.py`).
- Does **not** use `G1–G5` benchmark success as evidence of interactive `Host Renderer` or `Development Runtime` completion.

## 3. Capabilities

### Cross-Platform Packaging & Backends
- [`FTR-PLT-001`](../feature-catalog.md#ftr-plt-001): Six-platform Release builds and independent binary/archive inspection (`tools/verify_package.py`, `G1–G2`).
- [`FTR-PLT-002`](../feature-catalog.md#ftr-plt-002): Official Zed `v1.30.2` backend alignment across Linux, Windows, macOS (including `CVDisplayLink` fallback), Web/WASM, and iOS (`G5`).
- [`FTR-PLT-003`](../feature-catalog.md#ftr-plt-003): Cavetto Android [`cavetto-gpui-android-backend`](../../specs/gpui-backend.md) ([Zed GPUI](../../specs/gpui-backend.md) and `gpui_wgpu`) backend execution and APK/AAB packaging (`R03`, `G5`).

### Performance & Acceptance Gates
- [`FTR-PLT-004`](../features/FTR-PLT-004-layered-benchmark-matrix-gate.md): Same-SHA 18-cell live Hermes/GPUI benchmark matrix (`T0→T3`, matched controls, burst coalescing, `G3–G5`).
- [`FTR-PLT-005`](../feature-catalog.md#ftr-plt-005): Targeted Apple Metal `T4` / compositor handoff diagnostic probe (`t4-gpu-present-probe.yml`).

## 4. Authoritative Contracts & References

- [`EXECUTION_STATUS.md`](../../evidence/EXECUTION_STATUS.md)
- [`ACCEPTANCE.md`](../../specs/devtools-and-ci-runbook.md)
- [`ANDROID_GPUI_PORTING.md`](../../specs/gpui-backend.md)
- [`R07_MACOS_LATENCY_ROOT_CAUSE.md`](../../evidence/R07_MACOS_LATENCY_ROOT_CAUSE.md)
- [`T4_GPU_PRESENT_VALIDATION.md`](../../evidence/T4_GPU_PRESENT_VALIDATION.md)
- [`tools/matrix_spec.json`](../../../tools/matrix_spec.json)
