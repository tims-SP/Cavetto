# GPUI Upstream Integration & Renderer Extension Plan

- **Status:** Accepted upstream maintenance policy; historical G0–G6 delivery gates retained. Current capability status belongs to FTR-SCN-006.
- **Decision date:** 2026-12-09
- **Owning domain:** `DOM-SCN` — Scene & Rendering
- **Primary upstream:** [Zed GPUI `v1.30.2`](https://github.com/zed-industries/zed/tree/610ea4b8de1c6e887f03563f067278002f41256e)
- **Related roadmap:** [Rendering Capability & Visual Effects Roadmap](RENDERING_CAPABILITY_ROADMAP.md)
- **Architecture authority:** [Architecture Decision Record](ARCHITECTURE_DECISION.md), [Host Capability & Motion Audit](HOST_CAPABILITY_AND_MOTION_AUDIT.md), and [AGENTS.md](../AGENTS.md)

This document defines how Cavetto will continue consuming Zed GPUI and selectively extend its renderer for subtree transforms, content blur, and backdrop blur. It is a planning document, not evidence that any new renderer capability has been implemented.

---

## 1. Objective

Maintain one reproducible GPUI implementation baseline while allowing Cavetto to adopt narrowly scoped rendering capabilities from upstream research projects. This is the source policy for the current sole UI backend, not a permanent restriction on Cavetto Runtime. The [UI backend architecture](UI_BACKEND_ARCHITECTURE.md) only reserves future backend choice; this GPUI pin, patch flow and acceptance remain unchanged.

The target outcome is:

1. Zed GPUI remains the only GPUI implementation compiled by the Cavetto workspace.
2. Cavetto-owned changes to the pinned source are explicit, ordered, reviewable, repeatable, and verified.
3. GPUI-CE and Sonora are treated as source-level references. Their useful designs or code may be transplanted selectively after dependency, licensing, backend, and test audits.
4. The resulting GPUI renderer exposes consistent Cavetto semantics across its supported Linux, Windows, macOS, Web, iOS, and Android paths. These are platform/graphics paths within GPUI, not separate Cavetto UI backend implementations.
5. Layer compositing, 2D subtree transforms, content blur, and backdrop blur are implemented on shared rendering foundations rather than as isolated component-specific hacks.
6. Existing Host Renderer, Scene, Motion, input, and six-platform acceptance baselines remain intact unless a separately reviewed change proves an existing contract insufficient.

**Success is not “the code was copied.”** Success means the desired effect renders correctly through the real Cavetto GPUI Host on every platform claimed as supported, with correct bounds, hit testing, clipping, resource lifetime, and structured unsupported reporting.

## 2. Current repository architecture

The following reflects the repository inspected on 2026-12-09.

| Area | Current implementation | Planning implication |
|---|---|---|
| Upstream source | `.zed-source` is excluded from the Rust workspace and ignored by Git; CI checks out Zed into this directory. | Keep it as a disposable source checkout. Do not commit the Zed tree or turn it into a long-lived fork. |
| Cargo integration | `cavetto-gpui-host-renderer`, `cavetto-gpui-web-host`, and `cavetto-gpui-android-backend` use local path dependencies into `.zed-source`. | Preserve path-based integration because Cavetto must compile a controlled, patched source tree. |
| Scene contract | `cavetto-scene-mutation` owns typed Mutation/Scene contracts, properties, and diagnostics. | Keep semantic effect descriptions here; do not leak GPU handles or backend implementation types into Scene. |
| Host renderer | `cavetto-gpui-host-renderer` maps committed Scene nodes into GPUI elements and maintains persistent Host state and Motion integration. | Extend this boundary only to translate new typed capabilities. Do not replace the Host Renderer. |
| Motion | `cavetto-motion` owns the Motion Domain/runtime; the Host applies effective values to GPUI presentation. | Reuse the existing Motion Domain for animated transforms and effects. Do not create a second animation engine in GPUI. |
| Web host | `cavetto-gpui-web-host` uses Zed `gpui_web` and builds for `wasm32-unknown-unknown`, with WebGL2/WebGPU backend selection. | Preserve the existing browser/WASM GPUI host. Hermes WASM remains a separate runtime. |
| Android host | `cavetto-gpui-android-backend` targets Zed `v1.30.2` and uses Zed `gpui_wgpu` with Vulkan-first/GLES-fallback integration. | Keep the six-platform Zed source line; physical-device validation remains a separate acceptance concern. |
| CI source preparation | The cross-platform workflow checks out the same Zed tag independently on Linux/Web, macOS/iOS, Windows, and Android jobs; Android and macOS source patch scripts are invoked in their relevant jobs. | Each runner still needs its own checkout, but the version pin and preparation rules must come from one canonical manifest. |

### 2.1 Frozen upstream baseline

The Zed tag resolves to this immutable commit:

- Repository: `https://github.com/zed-industries/zed`
- Tag: `v1.30.2`
- Commit: `610ea4b8de1c6e887f03563f067278002f41256e`

All three identifiers should be recorded together. The full commit SHA, not the human-readable tag, is the reproducibility key.

### 2.2 Existing capability boundary

The existing [Host Capability & Motion Audit](HOST_CAPABILITY_AND_MOTION_AUDIT.md) and [Rendering Roadmap](RENDERING_CAPABILITY_ROADMAP.md) already establish the relevant baseline:

- Linear gradients, box shadows, and path/custom painting should reuse pinned GPUI APIs where available; they are not reasons to replace the renderer.
- The pinned GPUI primitive transformation API is not a general retained-subtree transform contract.
- `Window::paint_layer` is paint ordering/layering, not a general offscreen subtree capture or backdrop-filter implementation.
- The pinned baseline does not provide the complete offscreen isolation, backdrop sampling, and reusable effect-resource boundary required by the proposed blur features.
- The existing Host Renderer is an interactive, six-platform baseline. Compositor/effect support is an extension to that baseline, not a rewrite of it.

The current Feature Catalog record `FTR-SCN-002` remains authoritative for Host Renderer implementation and verification status. This plan does not change that record or claim that the new effects are verified.

## 3. Architecture decisions

### 3.1 Keep Zed as the only compiled GPUI baseline

**Decision:** Cavetto continues to compile against Zed GPUI `v1.30.2` at the pinned commit above until a separate, evidence-backed upstream upgrade decision is approved.

- Keep `.zed-source` ignored and outside the Cargo workspace.
- Keep local path dependencies into the prepared Zed source tree.
- Do not add GPUI-CE or Sonora as Cargo dependencies or alternative runtime backends.
- Do not merge either repository wholesale into the workspace.
- Do not maintain a permanent Cavetto-wide fork of Zed or a second GPUI branch.
- An upstream version upgrade is a separate migration with its own source audit and six-platform gate. It must not be smuggled into a feature port.

This preserves one layout, event, text, window, and renderer contract instead of creating competing implementations.

### 3.2 Centralize source pinning and patch preparation

The current workflow repeats the tag string `v1.30.2` across multiple independent CI runners. The runners cannot share one checkout, but they must share one source definition.

**Planned source-management files:**

- `tools/upstream/gpui.toml` — canonical repository, tag, full commit SHA, checkout directory, and ordered patch/profile metadata.
- `tools/prepare_gpui_source.py` — validates the checked-out SHA, applies the selected patch profile, checks patch postconditions, and fails on an unknown source state.
- `tools/tests/test_prepare_gpui_source.py` — tests the preparation flow with a temporary source tree and verifies idempotence and wrong-version rejection.

The exact file layout may be adjusted during G0, but there must be one source-of-truth manifest and one preparation entry point.

**Patch categories:**

| Existing patch | Role | Policy |
|---|---|---|
| `tools/patch_zed_android.py` | Adds Cavetto's Android platform dispatch and the Zed `gpui_wgpu` surface/backend integration needed by `cavetto-gpui-android-backend`. | Keep and run as a required platform integration patch. Retain its source-anchor checks and regression test. |
| `tools/patch_zed_macos.py` | Adds an opt-in Metal DisplayLink guard for virtualized/headless macOS CI. | Keep as a CI-environment patch. Default physical-Mac behavior must remain unchanged. |
| `tools/patch_zed_apple_present.py` | Adds opt-in Metal GPU/present instrumentation. | Keep out of the ordinary runtime patch profile; apply only in measurement/probe jobs. |

New upstream-source modifications must be recorded in the same ordered preparation process. Every patch unit must identify its target source SHA, purpose, affected files, provenance, expected postconditions, and verification command. Do not silently absorb source edits into a developer's local `.zed-source` checkout.

Independent CI jobs will continue to fetch their own `.zed-source` directory. The improvement is that all jobs resolve the same manifest and invoke the same preparation/verification rules; sharing a filesystem checkout across jobs is neither required nor intended.

### 3.3 Preserve the Cavetto ownership boundaries

| Layer | Owns | Must not own |
|---|---|---|
| Application framework renderer | Framework-specific reconciliation and component behavior. | GPUI renderer internals, GPU allocations, or platform-specific effect code. |
| `cavetto-scene-mutation` | Backend-neutral typed effect/transform descriptions, stable Scene identity, ordering, and diagnostics. | GPU textures, shader objects, render-target handles, or backend feature flags. |
| `cavetto-motion` | Time, tracks, typed values, interruption, and effective animated presentation values. | A duplicate renderer or per-frame Mutation stream. |
| `cavetto-gpui-host-renderer` | Maps Scene/Motion presentation semantics to GPUI hierarchy and reports unsupported properties. | Owning Metal, DirectX, WebGPU, or GLES resource allocation. |
| Pinned GPUI source | Scene/render-plan boundaries, render-target orchestration, backend-independent compositing semantics, and renderer integration points. | Cavetto application policy or framework-specific behavior. |
| GPUI platform renderers | Native GPU targets, pipelines, texture sampling, filtering, memory/resource lifetime, and device-loss behavior. | Different user-visible semantics for the same Cavetto effect. |

Do not add a new Cavetto renderer crate merely to mirror GPUI internals. Add a crate only if implementation demonstrates a separate ownership boundary that the existing crates cannot express cleanly.

## 4. Target rendering design

### 4.1 Semantic flow

The intended flow is:

1. A framework emits ordinary typed Scene mutations.
2. The Scene stores a backend-neutral transform/effect description on the relevant node or compositing group.
3. The existing Motion Domain resolves animated values without emitting a Mutation for every animation sample.
4. The Host Renderer maps the committed/effective presentation state into GPUI hierarchy and renderer boundaries.
5. GPUI compiles the layer/effect boundaries into a minimal render plan.
6. The active platform renderer executes the required passes and owns all GPU resources.
7. GPUI reports layout/presentation bounds; the Host keeps hit testing and input semantics aligned with transformed visuals.

GPU resources never cross the JS/Hermes boundary and are not serialized into Scene state.

### 4.2 Minimal compositor foundation

Implement the smallest compositor that satisfies the selected UI effects; do not build a general-purpose graphics graph or arbitrary user shader platform.

The first compositor foundation must define:

- A retained subtree/group boundary and deterministic begin/end pairing.
- Offscreen target creation only for groups that actually require isolation.
- Explicit paint order, nested group behavior, inherited clipping, and effect ordering.
- Group opacity semantics distinct from multiplying each child's opacity independently.
- A bounded pass sequence and intermediate-resource dependencies.
- Target size, scale factor, pixel format, sampling region, and resize invalidation.
- Reusable render-target/ping-pong allocation with bounded memory, disposal, and device/backend-loss handling.
- Structured allocation/unsupported diagnostics and a semantically correct non-effect fallback where possible.

GPUI-CE's filter-boundary/render-plan approach is the primary architecture reference. It is a design source, not a dependency decision. Prefer a focused port of the boundary and resource ideas over copying a new crate hierarchy wholesale.

### 4.3 2D subtree transforms

The initial transform scope is **2D affine transforms over a retained subtree**.

The contract must define:

- Matrix representation and transform origin.
- Local, parent, and window coordinate conversion.
- Parent/child transform composition and deterministic paint order.
- How transformed bounds are exposed to layout/inspection.
- Inverse-transform hit testing, pointer capture, drag coordinates, and clipping.
- Interaction with opacity, corner clipping, and Motion interruption/retargeting.

A transform is not complete merely because pixels move. Bounds, hit testing, pointer gestures, accessibility/semantic geometry, and recorded evidence must agree with the visual result.

3D perspective/depth is explicitly deferred until the 2D contract is stable.

### 4.4 Content blur and backdrop blur are separate capabilities

**Content/layer blur** operates on the rendered pixels of the target subtree:

1. Isolate the subtree into an offscreen target.
2. Apply the content blur passes.
3. Composite the filtered result using the group's clip/opacity/order rules.

It must not blur unrelated siblings or the backdrop behind the subtree.

**Backdrop blur** samples the already-rendered content behind the target region:

1. Capture or reference the correct prior backdrop.
2. Restrict sampling to a defined region and coordinate space.
3. Apply blur and optional tint.
4. Composite the target content above the filtered backdrop without sampling the target into itself.

Backdrop capture ordering, scrolling invalidation, clipping, overlap behavior, and feedback prevention must be specified before implementation. It is not an alias for content blur.

### 4.5 Backend implementation boundary

All platforms must expose the same effect semantics, but the low-level implementation may differ:

| Platform | Existing GPUI line | Renderer work to audit |
|---|---|---|
| Linux | Zed GPUI Linux + `gpui_wgpu` path | Offscreen targets, sampling, filter pipelines, and fallback behavior. |
| Web | Zed `gpui_web` + WebGL2/WebGPU | WebGL2 binding/format/texture limits and WebGPU parity; do not infer WebGL2 support from WebGPU success. |
| macOS | Zed GPUI Apple/Metal | Metal render passes, texture formats, synchronization, and memory pressure. |
| iOS | Zed GPUI iOS/Apple/Metal | Same semantic behavior under mobile memory/thermal constraints and lifecycle changes. |
| Windows | Zed GPUI Windows/DirectX | Native target, shader, sampling, and resource-lifetime support. |
| Android | Cavetto's Zed-shaped Android backend + `gpui_wgpu` (Vulkan-first/GLES-fallback) | Vulkan and GLES are separate acceptance paths; GLES limits must be tested explicitly. |

A common API does not imply that a capability is automatically supported by every backend. The capability matrix must report `supported`, `degraded`, or `unsupported` with evidence for each platform/backend.

## 5. Upstream reference and import policy

### 5.1 Pinned research snapshots

The following immutable revisions are the current research references, not runtime dependencies:

- **GPUI-CE:** [`e31acc4802b8c30aec15ec9ed082029770c3bc32`](https://github.com/gpui-ce/gpui-ce/tree/e31acc4802b8c30aec15ec9ed082029770c3bc32) — primary reference for Scene filter boundaries, render-plan ordering, offscreen isolation, target pools, and WebGL-oriented renderer-tier constraints.
- **Sonora GPUI:** [`027d9dbe0f27eb0508e833b09f446667a9c797f6`](https://github.com/sonorahq/gpui/tree/027d9dbe0f27eb0508e833b09f446667a9c797f6) — secondary reference for blur algorithm choices, merging adjacent compatible layers, paint-only scale/translate, and target reuse.

Known limits from the current source audit:

- GPUI-CE introduces broader Scene/renderer structure and a `gpui_render` crate. Its overall branch is not presumed to be a drop-in update for Zed `v1.30.2`.
- Sonora's layer/filter API and its native renderer implementations are useful references, but its current WebGL path does not provide full layer-filter compositing. It is not six-platform acceptance evidence.
- Sonora's Gaussian/Dual-Kawase strategy is a candidate to benchmark, not an algorithm choice to freeze before target-device measurements.

### 5.2 Required audit before importing any code

For every proposed upstream commit, module, or algorithm, record:

1. Exact repository, immutable commit SHA, file path, and original author/license notice.
2. Whether the donor revision contains the exact Zed base commit or shares a usable ancestry.
3. The complete prerequisite commit chain and all API, crate, feature-flag, and dependency changes.
4. Which renderer backends implement the feature and which tests exercise each backend.
5. WebGL2/WebGPU, Metal, DirectX, Vulkan, and GLES constraints where applicable.
6. Runtime cost, allocation behavior, caching, memory budget, and failure semantics.
7. License and NOTICE requirements for every copied or substantially adapted file.

Zed's `gpui` crate, GPUI-CE, and Sonora currently declare Apache-2.0 licensing at the inspected package/repository level. This does not replace per-file provenance review: retain applicable copyright/license notices, preserve required NOTICE material, and mark modified files as required by the source license.

### 5.3 Import classification

Each candidate must be assigned exactly one disposition:

| Disposition | When to use it |
|---|---|
| Direct cherry-pick | Only when the exact commit and its full prerequisite chain apply cleanly to the pinned Zed source and do not import unrelated architecture. |
| Cherry-pick plus prerequisite chain | When required donor commits are available and the resulting API/dependency delta remains bounded and understood. |
| Focused port | Default for code coupled to GPUI-CE/Sonora Scene, render-plan, or backend structures that differ from Zed. Copy only the needed behavior and tests into the Zed-based patch stack. |
| Reimplement from the design | When the algorithm or architecture is useful but source coupling, dependencies, or licensing/provenance make a transplant unattractive. |
| Reject | When the feature is redundant, incomplete on required backends, too expensive, semantically incorrect, or outside current product scope. |

Do not cherry-pick a feature because its commit message looks relevant. The unit of review is the complete dependency closure, not one isolated diff.

## 6. Execution phases and exit gates

The sequence below extends the existing Rendering Roadmap; it does not replace its P0–P3 capability backlog.

| Phase | Scope | Deliverable | Exit gate |
|---|---|---|---|
| **G0 — Source governance** | Canonical Zed pin, checkout validation, patch orchestration, and CI alignment. | One source manifest and one preparation/verification entry point; existing required and optional patch profiles preserved. | Every CI runner resolves the same full Zed SHA; a wrong SHA or unexpected patch state fails clearly; preparation is repeatable and idempotent. |
| **G1 — Donor audit** | File/commit dependency audit of GPUI-CE and Sonora candidates. | Import matrix with source commits, ancestry, dependencies, licensing, backend coverage, and chosen disposition. | No code is imported without a reviewed dependency closure and explicit disposition. |
| **G2 — Compositor foundation** | Group boundaries, offscreen targets, ordered passes, clipping/opacity semantics, resource pooling and diagnostics. | Minimal GPUI compositor patch set plus focused renderer tests. | Nested isolation, paint order, resize/invalidation, target reuse/disposal, and bounded memory are verified before any blur feature is layered on top. |
| **G3 — 2D subtree transform** | Matrix composition, transform origin, bounds, inverse hit testing, and input synchronization. | Typed Scene/Host transform path and GPUI implementation. | Visual bounds, hit testing, pointer capture, drag coordinates, clipping, and Motion interruption agree in live Host tests. |
| **G4 — Content blur** | Offscreen subtree blur and composite. | Typed content-blur contract and backend implementation. | Blur affects only the target content; radius/edge/clip/resize behavior and resource reuse are tested. Compare Gaussian and Dual-Kawase approaches before freezing the default. |
| **G5 — Backdrop blur** | Prior-content capture/sampling and filtered backdrop composition. | Typed backdrop-blur contract and backend implementation. | Correct backdrop under overlap, scrolling, clipping, and animation; no self-feedback; correct invalidation and bounded target cost. |
| **G6 — Six-platform acceptance** | Integrate Host mapping, diagnostics, and backend support matrix. | Six-platform effect acceptance report and regression evidence. | Every claimed platform passes real render and input/hit-test checks. Unsupported platforms remain explicitly marked unsupported/degraded; no source-only or README-only support claims. |

G0 and G1 are prerequisites to source changes. G2 is the technical prerequisite for content/backdrop blur. G3 may proceed after the transform contract and compositor ownership are agreed, but must not be represented as complete until hit testing and geometry are synchronized.

## 7. What changes and what stays unchanged

| Area | Change | Keep unchanged |
|---|---|---|
| Zed source control | Centralize pin verification and source preparation; replace floating tag references with the exact SHA. | Keep Zed `v1.30.2` as the baseline for this plan; do not upgrade as part of blur/transform work. |
| Patch handling | Route current patches through one preparation process and record new imports with provenance. | Preserve Android integration, macOS CI fallback, and optional Apple present instrumentation; do not delete them as cleanup. |
| Host Renderer | Add only the mappings and diagnostics needed for accepted typed capabilities. | Keep `cavetto-gpui-host-renderer` and its existing real-Host behavior. |
| Scene/Motion | Add typed transform/filter semantics when each capability is ready. | Keep framework-neutral Mutation → Scene boundary and the single `cavetto-motion` execution engine. |
| GPUI internals | Add the smallest reusable scene/compositor/resource primitives needed by the effects. | Do not replace GPUI's layout, text, windowing, event, or platform foundations wholesale. |
| Platform backends | Implement required primitives per native backend and report capability accurately. | Preserve platform-native renderer ownership; do not force every platform through one artificial GPU API. |
| Feature Catalog | Add or update feature records only when implementation scope and independent acceptance criteria are established. | Do not alter the verified `FTR-SCN-002` status to imply new effects are complete. |
| Frameworks/Hermes | No change required for this renderer-source plan. | Keep Solid as primary, other framework adapters, Hermes/HBC, and the existing Scene protocol unchanged. |

## 8. Explicit non-goals

- Replacing Zed GPUI with GPUI-CE or Sonora.
- Maintaining three GPUI implementations or a permanent full Zed fork.
- Rewriting the existing Host Renderer, Scene graph, Motion engine, Hermes bridge, or framework adapters.
- Building a browser CSS engine or promising arbitrary HTML/CSS compatibility.
- Exposing GPU resource handles or arbitrary GPU code to JavaScript.
- Building a general-purpose render graph or unrestricted user shader platform.
- Implementing 3D perspective, refraction, Bloom, reflection, glyph effects, or every item in P2/P3 as part of the initial compositor work.
- Claiming six-platform support from a successful compile alone.

## 9. Risks and required controls

| Risk | Required control |
|---|---|
| Upstream tag/source drift | Pin and verify the full commit SHA; reject an unexpected checkout before applying patches. |
| Patch-script brittleness | Check source anchors, patch preconditions/postconditions, and idempotence; fail rather than silently patch a different source shape. |
| Fork architecture mismatch | Audit the full dependency closure; prefer focused ports over wholesale cherry-picks. |
| Backend semantic divergence | Maintain one semantic contract and a platform/backend support matrix with real render evidence. |
| WebGL2 limitations | Test WebGL2 separately from WebGPU; include binding, texture-format, and resource limits in the acceptance matrix. |
| GPU memory growth | Pool targets with explicit size/format keys, invalidation, disposal, memory limits, and allocation diagnostics. |
| Transform/input mismatch | Test transformed hit testing, pointer capture, drag coordinates, bounds, and clipping together. |
| Blur cost | Benchmark quality, frame time, target count, and memory across representative resolutions/devices before selecting algorithms. |

## 10. Repository updates governed by this plan

- Keep `docs/RENDERING_CAPABILITY_ROADMAP.md` as the capability backlog and this file as the upstream-source/porting policy.
- Keep `docs/HOST_CAPABILITY_AND_MOTION_AUDIT.md` as the pinned-baseline capability audit; update it only when new source evidence changes the matrix.
- Keep `docs/ARCHITECTURE_DECISION.md` as the accepted platform/runtime ADR; amendments must reflect current code and CI.
- Keep `docs/product/catalog.json` as the sole source of feature status, ownership, dependencies, and verification evidence. This planning document is not a substitute for a Feature record.
- Before implementation, follow `AGENTS.md`, the owning `DOM-SCN` spec/contracts, and [Debug-First Testing Standard](DEBUG_FIRST_TESTING_STANDARD.md).

**Boundary note (2026-12-16):** This plan documents the historical G0–G6 delivery gates for the pinned upstream. The current downstream patch set is the sole approved third-party-engine exception, is frozen to the scripts and content hashes recorded in [`architecture-policy.json`](architecture-policy.json) `gpui_exception` (checked by `tools/docs_catalog.py --check`), and must not be expanded without explicit architecture review; the exception exits when upstream or an alternative backend covers the capabilities.

**Current state:** G0 source-governance (`tools/prepare_gpui_source.py`, `tools/upstream/gpui.toml`), G1 donor audit ([`GPUI_DONOR_AUDIT_G1.md`](GPUI_DONOR_AUDIT_G1.md)), and G2–G5 WGPU compositor/2D-transform/blur/dual-source-blend passes (`tools/patch_zed_compositor.py`) are implemented on `gpui_wgpu` (Linux/Android/Web). G6 native `gpui_windows` (DirectX 11) and `gpui_apple` (Metal) shader passes remain explicitly marked `unsupported` until compiled and pixel-verified on Windows and macOS runners; track authoritative completion status in [`docs/product/catalog.json`](product/catalog.json) (`FTR-PLT-006`, `FTR-SCN-006`).
