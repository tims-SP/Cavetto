# FTR-UIK-003 — GPUI Native UI Primitive Contract

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-UIK-003`)
- **Domain:** [`Cavetto UI Kit & Components`](../domains/ui-kit.md)

> Status, dependency lists, component paths, and verification evidence are maintained only in catalog.json.

## 1. Purpose

Define the minimal shared [GPUI](../../specs/gpui-backend.md) Host capabilities required by shadcn-derived components, while preventing each component from implementing private overlay, focus, input, collection, scroll, or animation machinery.

This is a requirements/ownership contract. It does not imply that the primitives are implemented.

## 2. Scope

The contract covers:

- layout composition and positioned presentation;
- overlay scopes and native paint ordering;
- focus scopes, focus restoration and keyboard dispatch;
- pointer capture and outside interaction;
- text input, selection and IME;
- collection registration, selection, roving focus and typeahead;
- scroll control and active-item visibility;
- animation tracks and lifecycle;
- semantic state projection.

## 3. Ownership Rules

1. Shared [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) remains the only retained logical node tree.
2. Frameworks own component state and reactive lifecycle.
3. GPUI owns physical input and transient interaction/presentation mechanics.
4. Component packages compose primitives; they do not recreate them.
5. The exact pinned GPUI [v1.30.2](../../specs/gpui-backend.md) API must be audited before deciding reuse versus extension.
6. Layout order, paint order and hit-test order remain distinct.
7. A primitive that cannot be supported on a target must produce an explicit capability result.

## 4. Overlay and Layering Decision

The [UI Kit](../../ui-kit/README.md) does not expose arbitrary z-index as its component layering API. Components declare semantic presentation intent (normal content, anchored surface, menu, tooltip, modal, sheet). The Host uses GPUI-native composition/deferred/anchored mechanisms where they satisfy the requirement and owns ordering between semantic overlay scopes.

This requirement does not establish a generic browser Stacking Context engine. Generic CSS stacking compatibility is outside this Feature.

## 5. Animation Decision

Animation execution should reuse GPUI's native animation and frame scheduling facilities wherever possible. The contract must support typed target values, easing/spring configuration, cancellation, retargeting, reduced motion, and completion.

Animation updates presentation values; they must not generate a framework Scene [Mutation](../../../crates/cavetto-scene-mutation/src/lib.rs::Mutation::Create) every frame. Node lifecycle must permit visual exit completion after logical removal without retaining stale interactive callbacks.

Full CSS Animation/Web Animations API compatibility is not required.

## 6. Acceptance Criteria

- Every primitive has an ownership decision and a mapping to pinned GPUI APIs.
- Required extensions are minimal and do not duplicate existing GPUI behavior.
- Shared Scene remains the only logical node tree.
- No duplicate authoritative component state exists in Rust.
- Overlay, Focus, Collection and Animation contracts have behavior and lifecycle test vectors.
- Exact host API availability is verified from the pinned source before implementation is marked started.
