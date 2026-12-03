# Coding Agent Guide — GPUI Runtime Lab

This repository pairs a verified six-platform Hermes + GPUI benchmark baseline with a planned Agent-Native GUI & Development Runtime. Follow this guide to retrieve context on demand and avoid conflating benchmark artifacts with unimplemented runtime features.

## 1. On-demand context retrieval order

Do **not** read every markdown file in `docs/` up front. Follow this trace chain:

1. **Query the single source of truth**: read [`docs/product/catalog.json`](docs/product/catalog.json) (or browse [`docs/product/feature-catalog.md`](docs/product/feature-catalog.md)) to locate the target `Feature` (`FTR-*`), its 3D status (`decision`, `development`, `verification`), `depends_on` / `enables` blast radius, `implemented_by` components, `contracts`, and `verified_by` tests.
2. **Read the Domain & Feature Spec**: open the domain file in [`docs/product/domains/`](docs/product/domains) and, if `spec_path` is set, the feature behavioral spec in [`docs/product/features/`](docs/product/features).
3. **Read authoritative contracts & schemas**: follow the feature's `contracts` to [`schemas/`](schemas) and the corresponding technical spec listed in [`docs/README.md`](docs/README.md).
4. **Inspect code & tests**: follow `implemented_by` (`source_paths`) and `verified_by` before editing.

## 2. Non-negotiable architectural invariants

- **Never confuse `BenchView` with the P1 Host Renderer**: [`platforms/native/bench_view.rs`](platforms/native/bench_view.rs) is a benchmark/summary view, not the general [`GPUI Framework Host Renderer`](docs/product/features/FTR-SCN-002-gpui-framework-host-renderer.md).
- **Never treat JS `dispatchEvent` as GPUI E2E**: [`shared/scene.js`](shared/scene.js) `dispatchEvent` and `click.js` invoke JS callbacks directly; they do not prove GPUI host input or hit testing.
- **Never fabricate `T4` display metrics**: `gpu_present_latency_ms`, `end_to_end_latency_ms`, and `t4_gpu_present_latency_ms` must remain strictly `null` in [`tools/collect_matrix.py`](tools/collect_matrix.py) acceptance outputs ([`docs/ACCEPTANCE.md`](docs/ACCEPTANCE.md)).
- **No third-party DevTools or browser automation**: Do not add Playwright, CDP, WebDriver, Selenium, Appium, or framework DevTools bridges ([`docs/AGENT_GUI_RUNTIME_ARCHITECTURE.md`](docs/AGENT_GUI_RUNTIME_ARCHITECTURE.md)).
- **Single source of truth for feature metadata**: Never edit [`docs/product/feature-catalog.md`](docs/product/feature-catalog.md) by hand, and never duplicate status/dependency/code-path tables inside `docs/product/features/FTR-*.md`.

- **Host-first platform APIs**: application-facing TS/JS APIs must expose real host capabilities and preserve native platform differences; do not add a generic cross-platform service facade, Capability API or Provider Registry pre-emptively ([`docs/PLATFORM_NATIVE_API_DESIGN.md`](docs/PLATFORM_NATIVE_API_DESIGN.md)). This does not prohibit the bounded shared Scene/Mutation, framework renderer or internal bridge/control protocols; those must stay within their existing responsibilities.
- **Preserve the exception boundaries**: the GPUI Network Gateway is the accepted controlled HTTP/HTTPS egress path ([`docs/NETWORK_GATEWAY_DESIGN.md`](docs/NETWORK_GATEWAY_DESIGN.md)); existing Debug Providers, Framework Inspection Adapters and Test Control providers remain valid within their bounded responsibilities. Do not generalize either into a universal OS Capability/Provider system.

## 3. Definition of done for feature & documentation updates

Whenever you add, implement, modify, or verify a feature:

1. Update [`docs/product/catalog.json`](docs/product/catalog.json) (status dimensions, component paths, test paths, CI/run evidence) and any behavioral spec in [`docs/product/features/`](docs/product/features).
2. Regenerate the read-only catalog view:
   ```bash
   python3 tools/docs_catalog.py --generate
   ```
3. Validate schema, DAG acyclicity, status invariants, filesystem paths, and markdown links:
   ```bash
   python3 tools/docs_catalog.py --check
   ```
4. Run relevant verification suites (`python3 -m unittest discover -s tools/tests -v`, `npm run test:protocol`, `cargo test --manifest-path crates/ui-mutation/Cargo.toml`).
