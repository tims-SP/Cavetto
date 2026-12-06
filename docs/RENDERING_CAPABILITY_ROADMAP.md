# Cavetto Rendering Capability & Visual Effects Roadmap

- **Status:** Candidate task plan; not an implementation commitment
- **Owning domain:** `DOM-SCN` — Scene & Rendering
- **Consumer domain:** `DOM-UIK` — GPUI UI Kit & Components
- **Runtime baseline:** Project-pinned Zed GPUI `v1.30.2`
- **Task intake:** [Feature Inbox](product/feature-inbox.md#gpui-rendering--visual-effects-dom-scn)

## 1. Objective

Establish a reusable rendering capability foundation for Cavetto so advanced visual effects are implemented as compositions over shared Host/GPUI primitives, rather than as one-off component implementations.

The scope includes:
- exposing drawing capabilities already present in pinned GPUI but not fully connected to the Host Contract;
- identifying and implementing the minimum missing compositor, GPU effect, geometry, and resource primitives;
- implementing visual effects on top of those primitives;
- defining honest capability reporting and verifiable rendering behavior across supported backends.

This roadmap does not create a second rendering runtime, a general CSS engine, or a promise to reproduce every Apple system material. Cavetto's accepted Architectural Geometric design direction remains authoritative; effects are optional expressive tools, not the product identity.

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
1. Complete P0.1 capability audit.
2. Deliver P0.2–P0.4 Host mappings in parallel where the audit confirms support.
3. Design and prototype P1.1–P1.7 as one coherent compositor/effect foundation.
4. Deliver P1.8–P1.9 geometry/mask foundations.
5. Implement P2 effects in dependency order.
6. Implement P3 refinements only when a concrete Cavetto surface or component requires them.

The roadmap is ready to promote into permanent `FTR-*` entries only when each candidate has a clear owner, behavioral boundary, dependencies, and independent acceptance criteria. Do not create a permanent feature ID for every filter or helper.
