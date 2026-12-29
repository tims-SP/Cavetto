# Visual Regression Testing and Frame Capture

- **Status:** Accepted design direction; implementation and verification are tracked by the product Catalog.
- **Scope:** Actual Host pixels, frame/observation provenance, Golden comparisons, structural and animation assertions.
- **Authority:** Subordinate to [DevTools Control Plane](../../specs/dev-runtime-control-plane.md), [Host Contract](../../specs/scene-and-host.md) and [Debug-First Testing Standard](../../specs/evidence-replay-and-testing.md).
- **Execution:** [DT3 / DT4 / DT6](../../specs/dev-runtime-control-plane.md).

## Purpose and boundaries

A Golden is a reviewed expected image compared with actual output under an identified rendering profile. A screenshot alone, file existence, PNG signature, reconstructed [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) or successful application callback is not a visual regression pass. Visual, semantic, geometry, state, persistence, motion and performance assertions are independent. Reuse the actual [Rune](../../specs/rune-backend.md) Host, Development Runtime, [MotionClock](../../../crates/cavetto-motion/src/clock.rs::MotionClock::advance_us), Test SDK and [Evidence Store](../../specs/evidence-replay-and-testing.md); no independent test runner, fake renderer or duplicate database.

## Capture contract

| Capture class | Actual source | Intended use |
|---|---|---|
| render | Renderer render-target readback | Preferred stable Golden |
| window | Verified selected application window capture | Explicit window-level verification |
| screen | Explicit OS/display capture | Physical/system-level inspection or acceptance |

Runtime Golden capture must reject an incoherent logical/rendered revision, a different immutable producer snapshot, or a changed application generation during readback. Repaints of the same immutable scene may proceed; an explicit imported PNG remains labelled `provided_png` and is not evidence of the current Host frame.

Do not silently substitute classes. A request/profile may explicitly select or allow a verified alternative class; the result must state the actual class and the comparison must use a compatible baseline. If the requested class is unavailable and no alternative is allowed, return unsupported; unknown-frame window/screen capture never satisfies exact-frame Golden. Capture result includes capture class/backend, target/app/generation/code/window, observation ID, rendered Scene revision/frame when proven, sample time/clock domain, logical and physical dimensions, scale/coordinate transform, pixel format/color space, digest and artifact reference. Unsupported or unknown is explicit. On native targets probe the exact pinned Rune public capture APIs. On Web capture actual canvas output and correlate the frame and Worker revision. Verify mobile physical captures independently. A window/screen capture with unknown frame cannot establish exact-frame Golden. GPU readback completion does not establish physical display latency. The initial feasibility gate is one stable backend, a known-color/asymmetric test image with verified dimensions/orientation/alpha, identity and repeated capture, not six unproven implementations.

Element/region capture crops pixels from the same frame using its actual geometry and logical→pixel transform; validate bounds/clipping and report unavailable geometry, no silent recapture at a newer revision. Independently mounting a component is a distinct test mode. Debug annotation/highlight layers are derived artifacts, not modifications to actual baseline pixels or application Scene.

## Golden profile and baseline

Source-controlled PNG plus manifest records stable test/baseline ID, capture class and profile identity, pixel dimensions, logical size and scale, renderer/backend/platform, font assets and versions, theme/skin, locale/direction, color space, asset digest, fixture/seed, clock/motion sample, relevant build/config identity, comparison policy and expected image digest. Record candidate build identity separately; a source change must not by itself make every baseline incomparable. Environment overrides are scoped and recorded; actual device capabilities remain independent. A deterministic reference environment is first priority; only add platform-specific baselines for demonstrated visual differences. Do not require bit-identical rasterization across OS/GPU/font backends.

Keep expected PNG/manifest and test source in the owning repository suite (for example tests/visual/settings/golden/); store Actual PNG, Diff PNG and run report as existing content-addressed Evidence Artifacts. Do not commit every actual capture or duplicate persistent evidence. Compare decoded images, not compressed bytes. Validate matching profile/dimensions or explicitly report incompatible; define exact pixel comparison on a validated stable profile, optional justified tolerance and explicit masks/regions with independent checks for excluded dynamic content. Use mismatch count/ratio, maximum or appropriate channel delta, affected bounding regions, and visual diff; no invented universal threshold before measuring noise. A mismatch must produce failed assertion, a missing capability/evidence must produce unsupported or inconclusive. Explicit reviewed update is a separate operation, never automatic after failure; retain old and new comparison provenance.

## Proposed public interface (freeze actual schema in DT0)

- capture [--window ID] [--element ID | --region x,y,w,h] [--out file] [--class render|window|screen]; capture at declared observation/frame or wait barrier.
- golden compare NAME; golden diff NAME; golden update NAME (explicit reviewed baseline change).
- SDK expectGolden(name, profile/options), semantic/geometry assertions and [MotionSpec](../../specs/motion.md); CLI/MCP/SDK share Rust Runtime operations. Large images are artifact references, fetched on demand.
- tree/inspect can link node bounds, effective style and Component/source mapping to the diff; do not infer source from pixels alone.

## Tests and acceptance

1. Probe actual render capture on one selected stable environment; prove identity and pixel transform against known geometry/pixels. Explicit unsupported for other backends.
2. Repeat same render under fixed profile; measure natural noise and document chosen comparison policy. Detect deliberate color change, positional shift, text truncation and missing element; retain expected/actual/diff and region evidence.
3. Reject incompatible profile, stale frame, unavailable capture and invalid crop. Show overlay/highlight separately, no annotation in Golden.
4. Verify independent geometry assertions (bounds containment, alignment, overflow, expected overlap, clipping and accessibility state) using real observations; overlap or clipping may be intentional.
5. Use deterministic MotionClock with explicit sampled instant/progress, actual matching PresentationSnapshot/frame, MotionSpec and keyframe Golden. A virtual-time advance alone does not prove frame completion; real clock for performance.
6. Integrate source-controlled tests and CI reports with required evidence commit. Preserve first failure and current observation before any retry. Do not automatically approve baselines or rerun full OS E2E for every local change.
7. Extend supported backends after feasibility and product benefit are established; report per-target coverage and no fake physical presentation.

The initial DT3 gate is DT3.1–DT3.3 plus the minimum DT3.5–DT3.7 baseline/manifest, decoded pixel comparison and fixed profile, with minimal DT3.8 assertion/report on the representative Button/Dialog slice. Full-feature dependency completion, component crop, broad CI and all platform backends are not prerequisites for this narrow executable gate. Later changes broaden only verified capabilities and use the same model.
