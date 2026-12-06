# FTR-UIK-008 — Cross-Framework UI Kit Conformance

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-UIK-008`)
- **Domain:** [`Cavetto UI Kit & Components`](../domains/ui-kit.md)

> Status, dependencies, component paths, and verification evidence are maintained only in catalog.json.

## 1. Purpose

Ensure the same UI Kit component contract behaves consistently across Solid, Svelte, React and Vue while preserving each framework's native composition, reactivity and lifecycle conventions.

## 2. Framework Order

1. Solid — primary production framework and first implementation.
2. Svelte — compatibility/comparison framework and second conformance target.
3. React — after the React Host Adapter exists.
4. Vue — after the Vue Host Adapter exists.

No React/Vue UI Kit package is required before its underlying framework adapter is implemented.

## 3. Conformance Model

For each component, define framework-neutral test vectors for:

- initial/default state;
- controlled and uncontrolled state;
- state change callbacks;
- keyboard and pointer interaction;
- focus and dismissal;
- lifecycle and cleanup;
- accessibility/semantic projection;
- visual variants and theme;
- error and unsupported-host behavior.

Each framework implements the contract using its own idioms. Do not create a shared synthetic reactive runtime and do not add framework-specific branches inside Rust Scene or Host Renderer.

## 4. React Commit Boundary

React host integration must respect render/commit separation. Candidate host nodes created during render must not be published as committed Scene mutations until the React commit phase. The UI Kit must not bypass this adapter contract.

## 5. Acceptance Criteria

- Solid passes the first component suite through real GPUI rendering and host input.
- Svelte passes the same behavior vectors after the shared contract stabilizes.
- React and Vue are added only after their Host Adapters exist.
- Cross-framework differences are explicit and limited to syntax/idiom, not user-visible behavior.
- All claims of host interaction are backed by real GPUI input tests, not JS-only callback dispatch.
