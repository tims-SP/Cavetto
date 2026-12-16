# Cavetto Rendering Capability & Visual Effects Roadmap

- **Status:** Candidate capabilities and technical sequencing; existing compositor/transform/blur evidence in FTR-SCN-006. Default product styling does not freeze engine capabilities.
- **P0.1 audit:** [RENDERING_CAPABILITY_AUDIT.zh-CN.md](RENDERING_CAPABILITY_AUDIT.zh-CN.md) records the source-backed capability matrix for the pinned GPUI baseline and separates existing Host mappings from remaining gaps.
- **Owning domain:** `DOM-SCN` — Scene & Rendering
- **Consumer domain:** `DOM-UIK` — Cavetto UI Kit & Components
- **Runtime baseline:** Project-pinned Zed GPUI `v1.30.2`
- **Task intake:** [Feature Inbox](product/feature-inbox.md#gpui-rendering--visual-effects-dom-scn)
- **Upstream source and porting policy:** [GPUI Upstream Integration Plan](GPUI_UPSTREAM_INTEGRATION_PLAN.md) — pinned Zed source, patch profiles, donor audit, and controlled imports.

## 1. Objective

Establish a reusable rendering capability foundation for Cavetto so advanced visual effects are implemented as compositions over shared Host/GPUI primitives, rather than as one-off component implementations.

The scope includes:
- exposing drawing capabilities already present in pinned GPUI but not fully connected to the Host Contract;
- identifying and implementing the minimum missing compositor, GPU effect, geometry, and resource primitives;
- implementing visual effects on top of those primitives;
- defining honest capability reporting and verifiable rendering behavior across supported backends.

This roadmap does not create a second rendering runtime, a general CSS engine, or a promise to reproduce every Apple system material. Cavetto's design direction governs first-party default presentation; general rendering capabilities serve applications and skins independently. Effects are optional expressive tools, not the default product identity.

## 2. Ownership and implementation boundary

| Layer | Owns |
|---|---|
| TS/JS component packages | Effect composition, semantic props, variants, application state, static texture-based approximations |
| Shared Scene / Host Contract | Typed effect descriptions, stable node identity, effect ordering, bounds and transform semantics |
| Rust GPUI Host Renderer | Mapping Scene descriptions to GPUI primitives, effect execution and capability diagnostics |
| GPUI rendering backend | Actual GPU render targets, sampling, shader execution, compositing and backend resource management |
| Platform adapters | Backend-specific support, resource lifecycle and explicit unsupported reporting |

Do not classify an effect as a GPUI-core gap until the exact pinned `v1.30.2` API and backend behavior have been checked. Several capabilities already exist in GPUI in a narrower form, while the current Host may simply not expose them.

## 3. Priority model

- **P0 — Unblock and establish foundations:** work that either reuses existing GPUI APIs immediately or enables many downstream effects.
- **P1 — Core rendering capabilities:** shared primitives that require Host/GPUI implementation and enable whole classes of effects.
- **P2 — Common advanced effects:** high-value user-visible results built on P0/P1.
- **P3 — Refinement and optional effects:** lower-dependency, niche or polish capabilities. Static approximations may be implemented in TS/JS without waiting for lower-level work.

The priority labels express dependency and leverage, not a commitment to implement every listed feature.

## 4. Task backlog

### P0 — Audit and expose existing GPUI capabilities

**P0.1 — Pinned GPUI rendering capability audit**
- Inspect the actual vendored/pinned `v1.30.2` source and each supported backend.
- For each capability, record: exact API, current Host use, platform/backend availability, limitations, and a compile/render proof.
- Separate “GPUI has it but Host does not expose it” from “GPUI lacks a complete general-purpose implementation”.
- Do not use capabilities from unrelated forks as evidence of support in the pinned baseline.

**Acceptance**
- A capability matrix exists for gradient, shadow, path, clipping, transforms, custom paint, offscreen targets, texture sampling and shaders.
- Each row is marked `reuse`, `Host mapping`, `minimal GPUI extension`, or `unsupported`, with source/API evidence.
- No proposed task is described as a confirmed core gap without this evidence.

**P0.2 — Expose gradient fills through Host Contract**
- Add typed linear and radial gradient descriptions where supported by pinned GPUI.
- Define coordinate space, stops, interpolation and bounds behavior.
- Keep gradient values typed; do not introduce CSS parsing or a general style engine.

**Acceptance**
- Scene updates can set and update gradient fills.
- Actual GPUI render tests cover direction, stops, transparency and resize behavior.
- Unsupported gradient variants produce diagnostics rather than silent fallback.

**P0.3 — Expose box shadows through Host Contract**
- Add typed shadow parameters: offset, blur radius, spread if supported, color and multiple-shadow ordering.
- Distinguish element shadow blur from backdrop/image blur.
- Keep unsupported spread/inset behavior explicit if pinned GPUI cannot render it faithfully.

**Acceptance**
- At least one shadow renders through the real Host Renderer.
- Multiple shadows have deterministic ordering where supported.
- Tests distinguish shadow blur from content/backdrop blur.

**P0.4 — Complete CustomPaint / Path rendering mapping**
- Extend the current paint command path beyond the currently rendered rectangle case.
- Support line and text commands already present in the contract, plus a bounded vector path representation if the pinned renderer supports it.
- Define stroke/fill, cap/join, coordinate space, clipping and invalid-command diagnostics.

**Acceptance**
- Rect, line, text and supported path commands render in a live GPUI window.
- Geometry and clipping are covered by visual tests.
- The contract does not claim arbitrary SVG/CSS compatibility.

**P0.5 — Expose existing text-rendering controls**
- Audit the pinned GPUI `TextRenderingMode` and application-level setter.
- Decide whether the setting belongs to application/Host configuration rather than per-node `VisualProps`; do not promise per-node text rasterization controls unless GPUI supports them.
- Document platform recommendations and limitations, especially where subpixel rendering conflicts with transparency, transforms or compositing.

**Acceptance**
- The selected Host/application configuration reaches the real GPUI text system.
- Supported modes and platform behavior are documented and tested.
- The contract does not claim glyph blur, stroke or arbitrary per-node rasterization controls.

**P0.6 — Audit existing transform and animation execution paths**
- Trace existing GPUI `TransformationMatrix` usage and Cavetto's Scene/Host animation path end-to-end.
- Separate single primitive transforms from retained subtree transforms; the latter remain in P1.8.
- Trace `AnimationCommand` from mutation/Scene storage through `NodeHostState`, scheduling, interpolation and actual visual property updates.
- Connect only properties that can be executed faithfully by the pinned Host; do not count stored animation commands as implemented animation.

**Acceptance**
- A source-backed matrix records each transform/animation property as reusable, Host mapping, incomplete execution or core gap.
- At least one supported single-element transform and one basic animation are demonstrated in a real GPUI Host window, or the exact blocker and required API extension are recorded.
- Start, pause, resume, cancel and finish behavior has deterministic tests for every action claimed as supported.
- Subtree transform and transformed hit testing remain governed by P1.8.

### P1 — Shared rendering foundations

**P1.1 — Offscreen render targets**
- Render a node/subtree into a reusable intermediate texture.
- Define size, scale factor, pixel format, lifetime, invalidation and backend fallback.
- Avoid mandatory offscreen rendering for ordinary components.

**P1.2 — Layer isolation and group compositing**
- Treat a subtree as a compositing group.
- Define group opacity separately from per-child opacity.
- Specify clip inheritance, paint order, effect order and isolation boundaries.

**P1.3 — Multi-pass effect graph**
- Represent ordered render passes and intermediate resources.
- Support pass dependencies, resize invalidation, cache reuse and cleanup.
- Avoid building a general-purpose graph framework beyond the UI rendering needs.

**P1.4 — Texture and backdrop sampling**
- Sample an offscreen layer or already-rendered backdrop.
- Define capture region, coordinate mapping, sampling scale, update timing and recursion/feedback prevention.
- Do not assume every platform can sample content behind a native window; report backend limits.

**P1.5 — Shader / material execution interface**
- Define a bounded material contract for shader identity, typed parameters, texture inputs and output.
- Handle compilation/cache failures and resource lifecycle.
- Prefer a curated set of built-in effects first; arbitrary user-supplied GPU shader code is not a requirement.

**P1.6 — Blend and isolation modes**
- Add the required compositing blend modes at the group/layer boundary.
- Distinguish blend modes from ordinary alpha opacity.
- Verify premultiplied-alpha and color-space behavior.

**P1.7 — GPU resource lifecycle and cache**
- Manage render targets, textures, shader programs and intermediate buffers.
- Define reuse, invalidation, memory-pressure behavior, device/backend loss and disposal.
- Add diagnostics for allocation failure and unsupported backend features.

**P1.8 — Subtree transform and hit-test synchronization**
- Support transform composition across parent/child nodes, transform origin and coordinate conversion.
- Ensure pointer hit testing, bounds reporting, drag coordinates and clipping agree with transformed visuals.
- Start with 2D transforms; keep 3D projection as a later extension.

**P1.9 — Path clipping and alpha masks**
- Clip a rendered subtree to a path or mask, not just draw the path itself.
- Include rounded/continuous shapes, mask coordinate space and nested clip behavior.
- Add gradient-mask support as a composition over the mask primitive.

**Acceptance for P1**
- All capabilities have an explicit Host Contract and backend support matrix.
- Real rendering tests demonstrate layer isolation, effect order, resize/invalidation, clipping and transformed hit testing.
- Resource creation and disposal are observable; repeated updates do not cause unbounded texture/resource growth.
- Unsupported platforms return structured diagnostics and preserve a correct non-effect fallback where that fallback is semantically valid.

### P2 — Common advanced effects

**P2.1 — Blur and Backdrop Blur**
- Support content/layer blur and backdrop blur as separate operations.
- Define radius, sampling scale, clipping, edge behavior, tint and update policy.
- Backdrop blur must sample the correct underlying content and remain synchronized during scrolling and animation.

**P2.2 — Color adjustment**
- Saturation, brightness/contrast and Color Matrix.
- Apply to an isolated layer or selected image content without changing unrelated siblings.
- Define color space and alpha handling.

**P2.3 — Gradient masks**
- Linear/radial alpha masks, directional fades and mask composition with path clipping.

**P2.4 — Bloom / true Glow**
- Define bright-region extraction, blur/downsample strategy and compositing.
- Keep simple decorative glow approximations as an upper-layer option; do not confuse them with multi-pass Bloom.

**P2.5 — Dynamic highlight**
- Parameterized moving highlights and surface response using the material/shader interface.
- Define whether the effect is purely decorative or responds to pointer/gesture position.

**P2.6 — Displacement and refraction**
- Texture displacement and background refraction over an explicitly bounded sampling region.
- Treat these as optional advanced effects, not prerequisites for basic frosted materials.

### P3 — Geometry, typography and refinement

**P3.1 — 3D transform and perspective**
- Add 3D matrix, perspective, depth ordering and transformed hit-test behavior only after 2D subtree transforms are stable.

**P3.2 — Continuous corners / squircle**
- Support continuous curvature/superellipse profiles and consistent child clipping.
- Preserve ordinary rounded rectangles as the low-cost default.

**P3.3 — Reflection**
- Static image reflection can be composed in TS/JS immediately.
- Dynamic subtree reflection uses offscreen textures, transform and alpha/gradient masks.

**P3.4 — Noise / grain**
- Static noise/grain texture overlays are upper-layer compositions.
- Dynamic/procedural grain may use the shader pipeline where a demonstrated product need justifies it.

**P3.5 — Advanced shadow refinements**
- Inset shadows, spread, contact shadows and layered shadow recipes, subject to actual backend support and visual need.

**P3.6 — Glyph effects**
- Text shadow, stroke/outline, glyph blur and gradient glyph fill.
- Preserve text layout, selection, accessibility and crispness; do not rasterize ordinary text unnecessarily.

**P3.7 — Subpixel rendering controls**
- Investigate fractional positioning, rasterization quality and platform/backend controls.
- Promote only with reproducible text-rendering defects and measurable acceptance criteria.


## 4.1 Reference implementations and source-level findings

**Research date:** 2026-12-07. These repositories are implementation references, not approved replacement dependencies. The project remains pinned to Zed GPUI `v1.30.2`. A feature present in a fork does not become available in Cavetto until its API, renderer behavior, target backends, license/provenance, and maintenance cost have been audited against the pinned baseline.

### Reference projects

| Reference | Existing implementation evidence | What Cavetto should study | What must not be assumed |
|---|---|---|---|
| [GPUI-CE](https://github.com/gpui-ce/gpui-ce/tree/e31acc4802b8c30aec15ec9ed082029770c3bc32) | [`Window::paint_backdrop_filter` and `with_filter_layer`](https://github.com/gpui-ce/gpui-ce/blob/e31acc4802b8c30aec15ec9ed082029770c3bc32/crates/gpui/src/window.rs); [`Filter`, `FilterBoundary`, `BackdropFilter`, and render plan](https://github.com/gpui-ce/gpui-ce/blob/e31acc4802b8c30aec15ec9ed082029770c3bc32/crates/gpui/src/scene.rs); [Style filter and backdrop-filter integration](https://github.com/gpui-ce/gpui-ce/blob/e31acc4802b8c30aec15ec9ed082029770c3bc32/crates/gpui/src/style.rs) | Scene-level filter boundary representation; pairing start/end boundaries; offscreen isolation for a subtree; separate content filter and backdrop filter semantics; bounds, corner radius and corner smoothing propagation; render-plan ordering | Current exposed `Filter` variants show Gaussian Blur, not a complete arbitrary shader/material, color-matrix, blend-mode or refraction system. The fork is not binary/API-compatible by assumption with pinned Zed `v1.30.2`. |
| [Sonora GPUI](https://github.com/sonorahq/gpui/tree/027d9dbe0f27eb0508e833b09f446667a9c797f6) | [Feature inventory and backend claims](https://github.com/sonorahq/gpui/blob/027d9dbe0f27eb0508e833b09f446667a9c797f6/README.md); [window/layer implementation](https://github.com/sonorahq/gpui/blob/027d9dbe0f27eb0508e833b09f446667a9c797f6/crates/gpui/src/window.rs); [scene and filter representation](https://github.com/sonorahq/gpui/blob/027d9dbe0f27eb0508e833b09f446667a9c797f6/crates/gpui/src/scene.rs) | Dual-Kawase blur for larger radii and Gaussian for small radii; merging neighboring layers with matching filters; paint-only scale/translate for animation; offscreen target reuse/idle release; squircle, text shadow and edge fades | README statements that the fork works on wgpu, Metal and DirectX are upstream project claims, not Cavetto's cross-platform acceptance evidence. Validate implementation and limitations per backend before adapting. |
| [Pinned Zed GPUI v1.30.2](https://github.com/zed-industries/zed/tree/v1.30.2/crates/gpui) | [Window paint APIs](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui/src/window.rs); [Style](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui/src/style.rs); [Scene geometry and primitives](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui/src/scene.rs) | Treat this as the implementation truth for immediate Host mapping. Reuse its APIs before changing GPUI. | `paint_layer()` is a scene ordering/layer primitive; it is not equivalent to a general subtree offscreen filter target. |

### Confirmed pinned-baseline facts relevant to the backlog

| Capability | Zed GPUI v1.30.2 evidence | Cavetto Host state found in source | Classification |
|---|---|---|---|
| Linear gradient | GPUI background representation and painting understand a linear-gradient background | `VisualProps.background` is only `RgbaColor`; no typed gradient model/renderer mapping | Host Contract + Renderer mapping |
| Radial gradient | No complete radial-gradient Host path established by this audit | No typed representation or mapping | Keep conditional; verify exact pinned API before task commitment |
| Box shadow | `Style` contains `box_shadow: Vec<BoxShadow>`; Window exposes drop and inset shadow painting | No shadow fields/parser in `VisualProps` and no mapping in Host renderer | Host mapping |
| Path drawing | Window exposes `paint_path()`; GPUI Scene has path primitives | `PaintCommand` contains Rect/Line/Text, but renderer currently paints only Rect; no path command | Host mapping and bounded command extension |
| 2D transform | GPUI has `TransformationMatrix` and transformed primitive bounds | Host has no general transform property/transform stack or inverse-hit-test mapping | Existing primitive reuse plus Host/Scene geometry work |
| Clipping | GPUI content masks and element overflow clipping exist; pinned content mask is rectangular | Host maps basic overflow-hidden/clip only | Basic clip mapping exists; arbitrary path/alpha mask remains a core gap |
| Text rendering | GPUI exposes an application-level `TextRenderingMode` control and platform recommendations | No Host-facing control mapping found | Host/app configuration mapping; do not treat as glyph-pipeline rewrite |
| Offscreen/filter isolation | Pinned `paint_layer()` records paint-layer ordering; no equivalent generic Host-callable `with_filter_layer()` / backdrop-filter API was established | No filter boundaries or effect passes in Host contract | Genuine compositor/core gap |
| GPU resources | Backends naturally own GPU resources internally; this audit did not establish a public reusable generic subtree Render Target contract | No Host-side target pool, effect resource cache or lifecycle contract | Core/backend architecture gap |

The audit must retain source references and compile/render evidence when it becomes a permanent capability matrix. “Not found in the inspected API” means the capability is not currently available through the inspected public path; it does not prove that no private backend helper exists.

### Implementation difficulty and feasibility

Difficulty describes engineering complexity, not calendar duration. “Feasible” means technically implementable within the existing project direction, subject to backend-specific validation.

| Backlog item | Difficulty | Feasibility / implementation boundary |
|---|---:|---|
| P0.1 pinned API and backend audit | Low–Medium | Direct source audit and minimal compile/render probes |
| P0.2 linear/radial gradient mapping | Low–Medium | Linear is a Host mapping; radial remains conditional on pinned API proof |
| P0.3 box shadow mapping | Low | Host Contract/parser/Renderer mapping to existing GPUI API |
| P0.4 CustomPaint and Path | Medium | Expand typed commands and implement all supported variants; no arbitrary SVG promise |
| P0.5 text rendering controls | Low | Reuse existing GPUI app-level control; decide whether Host config or application config owns it |
| P0.6 existing transform/animation path audit | Medium | Audit primitive and animation execution; distinguish single primitive from subtree transform |
| P1.1 offscreen target | High | Requires backend Render Target allocation, resize, format, scale and lifetime |
| P1.2 layer isolation/group compositing | High | Requires correct subtree boundaries, paint order, opacity and clipping |
| P1.3 multi-pass effect graph | Very High | Requires ordered pass scheduling, intermediate-resource dependencies and invalidation |
| P1.4 texture/backdrop sampling | Very High | Requires correct prior-content capture and feedback/recursion prevention |
| P1.5 shader/material interface | Very High | Feasible as a curated built-in pipeline; arbitrary user shader execution is not required |
| P1.6 blend modes | High | Standard blend operations are simpler; advanced destination-dependent modes need sampling/intermediate targets |
| P1.7 GPU resource lifecycle/cache | High | Must be designed with P1.1, not deferred until after effects |
| P1.8 subtree transform/hit testing | High | 2D is feasible; full perspective/3D is deferred |
| P1.9 path clipping/alpha mask | High | Stencil, path coverage or mask textures; nested clipping and transform semantics are key risks |
| P2.1 Blur/backdrop blur | High | Feasible after compositor and sampling foundations |
| P2.2 saturation/color matrix | Low–Medium | Small built-in shader or fused color-effect pass |
| P2.3 gradient masks | Medium | Composition of mask primitive, sampling and clipping |
| P2.4 Bloom/true Glow | High | Multi-pass bright extraction, downsample/blur and composite |
| P2.5 dynamic highlight | Medium–High | Feasible with bounded material parameters and animation/input |
| P2.6 displacement/refraction | Very High | Needs backdrop texture, stable UV mapping and explicit sampling bounds |
| P3.1 3D transform/perspective | Very High | Technically feasible, but requires 3D geometry/depth/clipping and hit-test decisions |
| P3.2 continuous corners/squircle | Medium | GPUI-CE/Sonora provide implementation references; still needs clipping parity in pinned backend |
| P3.3 reflection | Low static / High dynamic | Static image composition is upper-layer; dynamic subtree reflection needs compositor |
| P3.4 noise/grain | Low static / Medium procedural | Prefer texture overlay unless a measured need justifies shader generation |
| P3.5 advanced shadows | Low mapping / Medium–High refinements | Reuse pinned shadows first; contact/environment effects require separate research |
| P3.6 glyph effects | High | Needs glyph masks/atlas treatment while preserving text layout, selection and accessibility |
| P3.7 subpixel controls | Low–Medium | Expose existing global mode first; per-node controls require separate proof |

### Reference-adaptation rules

1. Keep Zed GPUI `v1.30.2` as the baseline. Do not switch the workspace to GPUI-CE or Sonora merely to obtain visual effects.
2. Prefer small, reviewable cherry-picks only after comparing the exact upstream source, dependency delta, renderer backend coverage and tests. If an implementation is tightly coupled to a fork's Scene/Renderer architecture, port the design rather than copying isolated methods.
3. Treat GPUI-CE's Scene filter boundary and render-plan model as the primary reference for compositing architecture; treat Sonora's blur strategy, adjacent-layer merging, paint-only transforms and resource reuse as secondary references.
4. Keep the Host Contract backend-neutral. A backend may use Metal, wgpu/Vulkan, DirectX or GLES-specific implementations, but all must expose the same semantic effect contract and honest capability reporting.
5. Do not claim cross-platform support from source inspection or a fork README. Require compile/render evidence for every backend marked supported.
6. Implement resource pooling, memory budgeting, resize invalidation, device-loss recovery and disposal in the first offscreen prototype. They are not late-stage cleanup tasks.
7. Prefer built-in effects with typed parameters. Arbitrary user-authored GPU shader code is explicitly out of the initial scope.

## 5. Upper-layer effects that must not block the renderer roadmap

The following can be implemented or approximated by existing TS/JS composition and should not become standalone GPUI-core blockers:

- Static noise/grain texture overlays.
- Static image reflection.
- Gradient highlight made from ordinary gradient fills and animation.
- Simple glow approximation using layered shapes/shadows.
- Basic image tint or opacity where existing image/style properties are sufficient.
- Basic 2D animation of already-supported properties.

Promote an upper-layer effect to a Host/GPUI task only when it requires shared subtree processing, correct pixel sampling, high performance, or behavior that cannot be faithfully represented by composition.

## 6. Verification strategy

Each implementation task needs evidence at the layer that owns it:

1. **API proof:** compile against the exact pinned GPUI source and target backend.
2. **Host contract test:** typed Scene update, validation and unsupported-property diagnostics.
3. **Visual proof:** deterministic screenshots or pixel comparisons for effect output, clipping and ordering.
4. **Interaction proof:** hit testing, pointer coordinates and focus remain correct under transforms and overlays.
5. **Lifecycle proof:** resize, Scene removal, cache invalidation and GPU resource disposal.
6. **Performance proof:** frame cost, texture allocation/reuse and memory behavior on representative layered scenes.
7. **Platform proof:** test every backend that claims support; unsupported backends must report that status explicitly.

Do not use export parity, JS-only rendering tests or screenshots from a separate benchmark summary view as proof of real Host rendering.

## 7. Sequencing and exit criteria

Recommended execution:
1. Complete P0.1 capability audit against the pinned source and supported backend matrix.
2. Deliver P0.2–P0.5 Host/application mappings in parallel where the audit confirms support.
3. Complete P0.6 transform/animation tracing and connect only the basic behavior backed by the pinned API.
4. Design P1.1–P1.7 as one coherent compositor/effect foundation. Resource pooling, memory budgeting, resize invalidation and disposal must be part of the first offscreen prototype, not deferred cleanup.
5. Prototype P1.1–P1.4 in dependency order, then integrate P1.5–P1.7. Start P1.8–P1.9 geometry/mask work in parallel once coordinate, transform and clipping semantics are agreed.
6. Implement P2 effects in dependency order.
7. Implement P3 refinements only when a concrete Cavetto surface or component requires them.

The roadmap is ready to promote into permanent `FTR-*` entries only when each candidate has a clear owner, behavioral boundary, dependencies, and independent acceptance criteria. Do not create a permanent feature ID for every filter or helper.
