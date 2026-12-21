# FTR-UIK-008 — Solid 2.0 UI Kit Conformance

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-UIK-008`)
- **Domain:** [`Cavetto UI Kit & Components`](../domains/ui-kit.md)

> Status, dependencies, component paths, and verification evidence are maintained only in catalog.json.

## 1. Purpose

Ensure the 81-component [UI Kit](../../ui-kit/README.md) contract behaves consistently on [Solid 2](../../specs/scene-and-host.md).0 (`@solidjs/universal` + `@solidjs/babel-plugin`) while preserving native fine-grained reactivity and lifecycle conventions across all 6 host platforms.

## 2. Conformance Model

Define host-level and TypeScript contract test vectors for:

- initial/default state;
- controlled and uncontrolled state;
- state change callbacks;
- keyboard and pointer interaction;
- focus and dismissal;
- lifecycle and cleanup;
- accessibility/semantic projection;
- visual variants and theme;
- error and unsupported-host behavior.

Do not create a synthetic multi-framework runtime abstraction and do not add framework-specific branches inside Rust [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) or Host Renderer.

## 3. Acceptance Criteria

- All 81 components export from `packages/ui-kit/solid/index.js` and pass TS contract validation.
- Verify Settings, Retry, Capability and [Redux](../../specs/evidence-replay-and-testing.md) using real [Rune](../../specs/rune-backend.md) input, a visible state change and a corresponding draw. Keep JS-only dispatch results separate.
