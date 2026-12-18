# FTR-UIK-005 — Overlay and Composite Interaction Components

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-UIK-005`)
- **Domain:** [`Cavetto UI Kit & Components`](../domains/ui-kit.md) ([UI Kit](../../ui-kit/README.md))

> Status, dependencies, component paths, and verification evidence are maintained only in catalog.json.

## 1. Purpose

Provide GPUI-native behavior for shadcn-derived [`Dialog`](../../../packages/ui-kit/solid/overlays.tsx#Dialog), Alert Dialog, Popover, Tooltip, Dropdown Menu, Context Menu, Select surfaces, Sheet and Drawer without importing browser Portal, z-index, DOM focus, or Dismissable Layer implementations.

## 2. Required Behavior

- normal, anchored, deferred, modal and nested overlay presentation;
- anchor geometry and collision handling;
- opening order and dismissal scopes;
- outside pointer interaction;
- Escape and keyboard dismissal;
- focus entry, containment where required, and restoration;
- scroll locking or scroll ownership where required;
- enter/exit animation and retained visual completion;
- semantic role, name, description and modal state;
- controlled/uncontrolled framework state without duplicated Rust authority.

## 3. Layering Decision

Components request semantic overlay intent. They do not provide global z-index integers. The Host uses pinned [GPUI](../../specs/gpui-backend.md) facilities where possible and owns the ordering of overlay scopes.

The implementation must not mutate [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) child order to simulate overlay order. Logical ownership and visual presentation are separate. Layout order, paint order and hit-test order must remain coherent.

## 4. Lifecycle

An overlay has explicit states:

```text
Closed -> Opening -> Open -> Closing -> Exited -> Disposed
```

The framework owns the logical open state. The host owns transient presentation mechanics. A closing overlay may retain a render-only presentation snapshot until its exit animation completes, then dispose its host resources. Removed nodes must not receive stale framework events.

## 5. Dependencies and Reuse

Reuse GPUI's pinned overlay, anchored/deferred rendering, focus and animation APIs if they satisfy the contract. Any missing capability is recorded with exact source evidence and added as a minimal host extension. Do not create a private implementation for each overlay component.

## 6. Acceptance Criteria

- Dialog opens and closes from actual GPUI pointer and keyboard input.
- Escape and outside interaction follow component mode.
- Focus enters appropriately and returns to the trigger after close.
- Nested menu/popover/dialog surfaces have deterministic ordering and dismissal.
- Anchor placement handles available viewport collision cases.
- Exit animation completes before presentation resources are disposed.
- Layout, paint and hit testing agree about which overlay is on top.
- Verify the supported framework identified by DOM-FRM.
