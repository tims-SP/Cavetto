# FTR-SCN-002 — Cavetto Rune Host Renderer

[Catalog record](../catalog.json) · [Scene & Rendering](../domains/scene-rendering.md) · [Rune integration](../../specs/rune-backend.md)

## Purpose

A developer uses the same [Scene and Host contract](../../specs/scene-and-host.md) on a native window and in Web Preview. Applications use supported elements, controls and events without depending on the renderer’s types. Each target must verify the same workflow against its own renderer, platform input and presentation path.

## Publication and frame ownership

1. The [mutation engine](FTR-SCN-001-scene-mutation-engine.md) publishes a complete [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) and generation in [UiHostState](../../../crates/cavetto-scene-mutation/src/ui_backend.rs::UiHostState). A rejected batch leaves the last committed tree usable. Multiple commits can occur before the next frame.
2. [RuneView](../../../crates/cavetto-rune-host-renderer/src/lib.rs::RuneView) reads a snapshot and synchronizes retained state. Scope node identity to its generation. Keep focus, cursor, selection and scroll position on stable nodes. Remove state and release capture for retired nodes. Reusing a node number after an application reload must never revive an old listener or input session.
3. [view](../../../crates/cavetto-rune-host-renderer/src/lib.rs::view) constructs elements in scene order using [the shared renderer](../../../crates/cavetto-rune-host-renderer/src/renderer.rs). No application callback can run under the publication lock or during layout or paint. Use validated properties and the supported host vocabulary. A benchmark and an end-user application follow the same path.
4. [frame_drawn](../../../crates/cavetto-rune-host-renderer/src/lib.rs::frame_drawn) correlates the drawn snapshot with the frame sequence, generation, focused node, logical bounds and scale. Ignore stale generations and exiting nodes for interaction. An observation of an older drawn revision must retain its own geometry, even if a newer revision was committed. Claim physical presentation latency only with a separate presentation measurement.

## Interaction and failures

- [Input](../../../crates/cavetto-rune-host-renderer/src/input.rs) must respect clip, scroll, focus, disabled controls and [transformed geometry](FTR-SCN-006-rune-compositor-transform-blur.md). Route target and bubble phases through the shared [dispatch chain](../../../crates/cavetto-scene-mutation/src/ui_backend.rs::build_dispatch_chain) and [event sink](../../../crates/cavetto-scene-mutation/src/ui_backend.rs::UiEventSink) to the current application owner. Never deliver a pending event to a new application.
- Match controls by internal identity. For public observation prefer `id` over `testId`. Report unavailable geometry and ambiguous public matches so the caller can wait or correct the query.
- Reject invalid properties and unsupported operations with diagnostics that identify the operation, element and offending value category without leaking user text or private paths. Preserve valid sibling elements. Report failed dispatch even when an earlier frame remains visible.

## Acceptance

Use the same app bundle in a native window and [Web Preview](../../../crates/cavetto-rune-web-host/src/page.rs::cavetto_web_start). Record the build, target, scale, loaded assets and revision of each observation.

- Exercise nested containers, text, buttons, checkbox and switch, input including composition and selection, scrolling and keyed list insertion, movement and removal. Open an overlay, verify focus and clipping, dismiss it and check focus restoration.
- Resize the window. Verify target selection with pointer, keyboard and supported touch input. Check that actual rendering, observed bounds and the relevant [semantic state](../feature-catalog.md#ftr-scn-004) agree after each change.
- Test failed commits, invalid properties, missing images, delayed events and reload during input. Check that no action crosses generations. A draw must be confirmed after the action that changes state.
- Use [Linux media](../../../tools/e2e/run-linux-media.py) and [Web media](../../../tools/e2e/run-web-media.py) for user workflows. Record product interaction evidence separately from virtual time, VM rendering tests, synthetic input and performance benchmarks.
