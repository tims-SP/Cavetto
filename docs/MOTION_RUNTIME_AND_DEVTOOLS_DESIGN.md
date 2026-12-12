# Cavetto Motion Architecture — Runtime & DevTools

- **Status:** Accepted design; actual implementation and verification are tracked in the product catalog.
- **Scope:** Application-source Motion authoring and build integration; Motion execution in Cavetto Runtime; inspection, testing, diagnostics, and Agent iteration in Cavetto DevTools
- **Design authority:** [Cavetto Design System](design-system/README.md), [Design Philosophy](design-system/PHILOSOPHY.md), and [P3 Motion Specification](design-system/MOTION.md)
- **Product backlog:** [Motion Engine & DevTools Motion](product/feature-inbox.md) and [Product Catalog](product/catalog.json)
- **Naming authority:** [Cavetto Project Naming and Clean-Break Rename Plan](PROJECT_NAMING_AND_REBRANDING_PLAN.md)

## 1. Purpose and product boundary

Cavetto needs one motion architecture that can express complex interface transitions, execute them consistently across supported targets, and expose enough structured evidence for developers and Coding Agents to debug and test them.

This is the technical architecture. It does not define visual motion tokens or freeze duration/easing values.

| Area | Owner | Responsibility |
|---|---|---|
| Motion design language | Cavetto Design System | Spatial Continuity, motion principles, reduced-motion behavior, semantic tokens, visual recipes, platform adaptation |
| Motion authoring API | Application source / framework adapters | Declarative transitions, timelines, state machines, bindings, shared identities and gesture/scroll intent beside application code |
| Motion validation and compilation | Existing project Build Toolchain | Static validation and lowering into the versioned Motion IR/Program as part of the application build |
| Motion execution | Cavetto Runtime | Typed models, clocks, sampling, lifecycle, track composition, effective presentation values |
| GPUI integration | Cavetto GPUI Host Renderer | Apply effective values to real GPUI layout/presentation and associate them with rendered frames |
| Inspection and control | Cavetto DevTools through Cavetto Dev Runtime | Motion Graph, snapshots, source mapping, test-time control, replay, diagnostics |
| Test execution | Existing Test Control and Scenario facilities | Fixtures, clock control, input replay, assertions, independent replay |
| Evidence | Existing Runtime Evidence Collector and Evidence Store | Persist correlated events, samples, presentation observations, frames, evaluations, artifacts |

Motion is a Cavetto Runtime capability and a Cavetto DevTools tool surface. It is not a separate product, second UI runtime, or autonomous Agent. Do not create a standalone “Motion Lab” product identity, second Scenario Runner, second trace bus, or separate motion database.

The technical architecture is separate from the planned [Design System P3 Motion specification](design-system/README.md): that specification owns design rules and values; this document owns execution, observability, testability, and implementation boundaries.

## 2. Canonical names and implementation identities

Use these names in new designs and code:

| Item | Canonical name |
|---|---|
| Application execution environment | Cavetto Runtime |
| Developer and Agent toolchain | Cavetto DevTools |
| Developer-facing runtime service/core | Cavetto Dev Runtime |
| Application-facing authoring surface | Cavetto Motion API (inside normal application source) |
| Build integration | Motion Build Pass (inside the existing project Build Toolchain) |
| Canonical compiled semantic representation | Motion IR |
| Runtime execution representation | Motion Program (inside the application Build Artifact) |
| Proposed motion engine crate | `cavetto-motion` |
| GPUI-backed renderer | Cavetto GPUI Host Renderer |
| Dev Runtime module | `motion` |
| CLI entrypoint | `cavetto-dev` |
| CLI command group | `cavetto-dev motion` |
| MCP server identity | `cavetto-dev-mcp` |

The proposed `cavetto-motion` crate is a new, platform-independent Runtime component. It must not depend on GPUI, Hermes, a particular UI framework, Dev Runtime, or CLI. The GPUI host adapter consumes its presentation output.

The Motion API is authored inside application source and lowered by the existing project build pipeline. The Motion Build Pass is a logical build stage, not a second compiler service or standalone product. The Motion Program is packaged with the application artifact and activated with the same App Generation; it does not have an independent install/reload lifecycle.

Motion inspection, control, and evaluation are capabilities/modules of Cavetto Dev Runtime, not separate daemons. CLI and MCP are protocol clients/adapters; they do not implement another motion engine.

The repository-wide Clean Break rename is a separate, unfinished repository workstream. Existing source paths cited below still use pre-rename names. They are source-audit locations, not approved names for new Cavetto-owned identifiers. Apply target names from the naming plan when the paths are renamed.

## 3. Architecture and data flow

Cavetto Motion is not a separate animation project. It participates in the same application source, build, artifact, Runtime, test, and release lifecycle as every other application capability.

~~~text
Application Project (Agent edits ordinary source files)
  framework components / pages / application state / navigation / interactions
  Cavetto Motion API declarations / Design System tokens / Rive-Lottie asset references
                         |
                         v
Existing Project Build Toolchain
  Application framework transforms + Motion Build Pass + JS/HBC + resource packaging
                         |
                         v
One immutable Application Build Artifact
  app bundle(s) + versioned Motion Program + resources + manifest + source/debug map
                         |
                 Proposed app.update operation in the existing Dev Runtime protocol
                         |
                         v
Cavetto Runtime App Generation
  Hermes + framework + Logical UI Scene + Motion Runtime + Window Motion Domain
                         |
                         v
Cavetto GPUI Host Renderer -> actual rendered frames
                         |
                         v
Existing Dev Runtime / Scenario / Trace / Evidence
  inspect + clock/input control + replay + assertions + frame evidence
                         |
                         v
Agent maps failure to source -> edits application -> rebuilds -> updates -> replays
~~~

The Motion API is a source-level, declarative authoring surface. It should make high-level intent expressible without forcing the Agent to hand-author low-level per-frame instructions: shared-element/shared-bounds transitions, layout/FLIP policies, timelines, sequence/parallel/stagger composition, state machines, typed property tracks, gesture/scroll drivers, and explicit interruption/retarget policies.

The authoring model should be data-driven. Arbitrary JavaScript closures must not execute once per frame or be sent through Hermes/Dev Runtime RPC for every sample. Dynamic application values are exposed through typed bindings and discrete state/input changes; high-frequency pointer, touch, scroll, and frame-time data enters through the Host-owned Runtime path and is evaluated by the Rust Motion Runtime.

The compiler must retain semantic intent in the Motion IR instead of flattening every high-level transition into anonymous scalar tweens. This allows Runtime inspection, useful diagnostics, source mapping, and target-specific capability validation after optimization.


### 3.1 Three separate scenes

The architecture separates the application's logical UI, the current motion presentation, and final GPUI rendering. These are different responsibilities, not three competing UI trees.

~~~text
Logical UI Scene
  component/framework ownership
  semantic state and target layout
            |
            | stable motion declarations / node registration
            v
Window Motion Domain
  identity registry / scopes / transition sessions
            |
            +--------------------+
            |                    |
            v                    v
Layout Transition Engine    Motion Runtime
  old/target snapshots       drivers / graph / solvers
  coordinate resolution     controllers / composition
  lookahead / FLIP           mixer / lifecycle
            |                    |
            +---------+----------+
                      |
                      v
             Effective Presentation
                      |
                      v
               Presentation Scene
  ordinary GPUI node references + temporary presentation proxies
  transition groups / clips / transforms / effects / z-order
                      |
                      v
             Cavetto GPUI Host Renderer
       layout / prepaint / hit-test / paint / composite
                      |
                      v
                 Actual Frame
                      |
          +-----------+-----------+
          |                       |
          v                       v
 Presentation Snapshot       Frame Evidence
          |                       |
          +-----------+-----------+
                      |
                      v
              Cavetto Dev Runtime
       inspect / control / replay / evaluate
                      |
                      v
 Existing Scenario + Evidence Collector + SQLite Evidence Store
~~~

**Logical UI Scene** is the application's authoritative component and semantic structure. Framework adapters create, update, and remove logical nodes. Business state and target layout belong here.

**Motion Domain** is a Window-level coordination boundary. It maintains stable motion identity, scoped matching, active Transition Sessions, and references to logical nodes. It is not owned by Navigator, a page, a component, or a framework adapter.

**Presentation Scene** is a render-oriented projection assembled for a frame. It contains references to ordinary GPUI-rendered content plus temporary presentation proxies for content that must move independently of its original logical node.

Presentation Scene is **not a second UI tree**:
- It does not own component reconciliation, application state, or independent layout semantics.
- It does not duplicate every logical node.
- Ordinary nodes are referenced or mapped into presentation entries.
- Temporary proxy entries exist only when a transition needs independent presentation or lifetime.
- Its values are derived from the Logical UI Scene, Motion Runtime, layout snapshots, and renderer resources.

The Presentation Scene exists so that an element, subtree, or page surface can remain visible while its original logical node moves, changes parent, or is removed.

**Render output** is owned by the GPUI Host Renderer, the only authoritative path that turns Presentation Scene entries into actual frames. Motion calculations or debug snapshots alone do not prove that the Host applied the intended result.

### 3.2 Runtime ownership and boundaries

| Area | Owner | Responsibility |
|---|---|---|
| Motion semantics and product policy | Cavetto Design System | Motion principles, reduced-motion behavior, semantic tokens, platform adaptation |
| Application Motion declarations | Application source / framework adapters | Declare semantic transitions, targets, bindings, state/input triggers, and asset references |
| Static validation and lowering | Existing project Build Toolchain | Motion Build Pass produces typed Motion IR and Motion Program; no separate build service |
| Platform-independent motion model | Cavetto Runtime / proposed `cavetto-motion` | Typed values, graph, drivers, solvers, composition, mixing, lifecycle |
| Window coordination and transition lifecycle | Cavetto GPUI Host Renderer integration | Motion Domain registry, layout snapshots, Transition Sessions, presentation proxies |
| Actual GPUI presentation | Cavetto GPUI Host Renderer | Layout integration, transforms, clips, effects, hit testing, paint/composition, frame identity |
| Platform input integration | GPUI platform backends / Cavetto adapters | Touch, pointer, system transition progress, OS gesture ownership |
| Inspection and control | Cavetto Dev Runtime | Motion Graph, snapshots, source mapping, clock/input control, trace, replay, evaluation |
| Test execution | Existing Test Control and Scenario facilities | Fixtures, virtual clock, timestamped input replay, assertions |
| Evidence | Existing Runtime Evidence Collector and Evidence Store | Correlated events, bounded samples, frame references, evaluations, artifacts |

The proposed `cavetto-motion` remains platform-independent. It must not depend on GPUI, Hermes, a particular UI framework, Dev Runtime, CLI, or MCP. It defines the model and evaluates motion values. The GPUI integration owns node discovery, coordinate/renderer integration, proxy presentation, and final application of those values.

Motion Domain and Presentation Scene are Host coordination/presentation concepts. They must not force GPUI-specific types into the platform-independent motion core. Under the [UI backend architecture reservation](UI_BACKEND_ARCHITECTURE.md), any future backend must use the same authoritative Motion semantics, time/evaluation ownership and observation contract. Its selected capability profile governs effective presentation support, rather than OS identity alone. The current GPUI-specific capability mapping remains valid for the sole current backend; no extraction of that mapping is scheduled until needed.

### 3.3 Execution flow

1. The current App Generation loads its validated Motion Program from the same Build Artifact as the application bundle. Framework adapters register semantic identities/bindings and commit the new logical state that triggers the declared transition, participants, drivers, and target properties.
2. Motion Domain resolves stable participant identities without requiring a shared component parent or Navigator Route.
3. Layout Transition Engine captures source geometry, obtains the target layout, resolves coordinate spaces, and produces target snapshots.
4. Transition Coordinator creates a Transition Session and chooses the presentation strategy for each participant.
5. Motion Runtime evaluates the graph using active drivers, models, and inputs.
6. Property Mixer produces one deterministic effective value per target property channel.
7. Presentation Scene assembly maps effective values to ordinary nodes and creates temporary proxies where necessary.
8. GPUI Host applies layout-affecting values at the appropriate layout stage and presentation-only values at the appropriate prepaint/paint/composition stage.
9. Hit testing uses the same effective presentation geometry as rendering, subject to the declared interaction ownership policy.
10. Host emits frame-correlated presentation observations. Dev Runtime observes or controls the same Motion Runtime; it never runs a mirrored engine.

### 3.4 Non-negotiable ownership constraints

1. Cavetto Runtime owns motion correctness and executes motion in production and development builds. Motion must not require DevTools.
2. Framework adapters declare intent, identities, targets, and triggers; they must not run hidden competing animation algorithms for Host-controlled properties.
3. Logical application state and target layout are not overwritten with per-frame presentation samples.
4. Motion Runtime owns time-dependent calculations and lifecycle state; the GPUI Host owns how effective presentation is applied to the actual renderer.
5. A Transition Session may outlive any participating logical node, but it must not keep obsolete application components alive merely to preserve a visual transition.
6. Presentation Scene is derived and frame-scoped. It is not a second retained application UI tree or another source of truth.
7. CLI, MCP, and Test SDK reuse the existing Dev Runtime protocol, validation, permissions, leases, receipts, and evidence references.
8. Motion events and samples use the existing Runtime Evidence Collector. Do not add a Motion-only bus or database.
9. A frame that was not actually rendered cannot be reported as a successful Host presentation.
10. Unsupported platform or compositor capabilities fail explicitly or use a declared fallback; they must not be silently simulated by a different semantic operation.

## 4. Historical initial source audit and gaps

The following table preserves pre-M0 observations, not current source or a new implementation queue. Consult the current source and catalog for remaining gaps.

| Source location at audit | Observed historical baseline | Design consequence |
|---|---|---|
| `crates/cavetto-scene-mutation/src/contract.rs` | `AnimationCommand` has one track ID, action, string property, scalar `f32` from/to, duration, and optional easing. Actions are Start, Pause, Resume, Cancel, Finish. | Narrow command shape, not a typed multi-property model or complete transition graph. |
| `crates/cavetto-gpui-host-renderer/src/host_state.rs` | `AnimationTrackRuntime` stores command, `started_at`, and paused state. | Stored track state does not prove the motion is sampled and applied to final rendered properties. |
| `crates/cavetto-gpui-host-renderer/src/host_state.rs` | `sync_with_scene()` reinserts observed tracks with `started_at = now`; `render_scene_tree()` calls this reconciliation. | Repeated reconciliation can reset a running track's start time. Reconciliation must preserve unchanged active state and only create/retarget when its descriptor or lifecycle changes. |
| `tools/build.mjs` | Existing build uses Svelte compilation, a Solid Babel transform, and esbuild bundling; development sourcemaps are inline while release sourcemaps are disabled. No Motion Build Pass is present in the inspected file. | Motion validation/lowering belongs inside this build pipeline, and release diagnostics need a private source-map/debug-symbol sidecar strategy if source-level repair is required. |
| `shared/scene.js` | `emitAnimation()` emits a Scene animation command containing one property, scalar from/to values, duration, and easing. | Current authoring output is a narrow transport command, not a semantic authoring API or compiled Motion graph. |
| `crates/cavetto-gpui-host-renderer/src/renderer.rs` | The inspected renderer synchronizes HostState and builds GPUI elements; the initial audit did not identify a complete sampler-to-effective-property-to-frame path. | M0 must trace and verify the complete execution path before adding inspection commands. |
| `crates/cavetto-dev-runtime/src/scenario.rs` | Scenario steps are generic UI actions and assertions cover general UI/application outcomes. No motion-specific clock, gesture trajectory, or continuity assertions were identified. | Extend the existing Scenario IR/Test Control instead of creating a motion runner. |
| `crates/cavetto-dev-cli/src/main.rs` | The current command enum has no Motion command group. | Add Motion under `cavetto-dev` after Dev Runtime operations exist. |

These findings are a starting audit, not a claim that every call site has been exhaustively inspected. M0 must trace declaration/mutation, Scene storage, HostState reconciliation, scheduling, sampling, composition, GPUI layout/render, frame identity, Trace, and evidence.

**Immediate correctness issue:** a render callback must never silently restart an unchanged track. A new start or retarget must be caused by an authoritative descriptor/lifecycle change, not by repeated Scene-to-Host synchronization.

## 5. Hard-case architecture validation

Architecture is designed against difficult cases first. A simple opacity Tween is not an adequate architecture test. The cases below are capability requirements, not an implementation priority list.

The architecture must express each case without adding a special-purpose parallel animation engine or making the core depend on a specific navigation, component, or framework abstraction.

### 5.1 Shared Element / Hero across arbitrary components

A source element and destination element may belong to unrelated components, different subtrees, different pages, or different framework owners.

Required capabilities:
- Stable identity independent of ephemeral Scene node IDs, component instances, or Navigator Route IDs.
- Window-level Motion Domain with explicit namespace, key, instance identity, and optional nested scope.
- Source and destination geometry snapshots in explicit coordinate spaces.
- A transition-owned presentation proxy that can outlive either original logical node.
- Interpolation of bounds, transform, corner geometry, clipping, opacity, content, and z-order.
- Source/destination visibility suppression and explicit handoff at completion or cancellation.
- A policy for duplicate keys, missing sources, missing targets, virtualized nodes, and nodes destroyed mid-transition.
- Traceable matching and handoff events.

A node-local animation track and a Route-scoped Hero registry are insufficient as the general model.

### 5.2 Shared Bounds and Container Transform

Two different contents may share a changing visual container, such as a card expanding into a detail surface, a search field expanding into results, or a Bottom Sheet becoming full-screen.

Required capabilities:
- Shared container geometry separate from shared content identity.
- Container bounds, corner radii, clip, shadow, and background interpolation.
- Independent source-content exit and target-content enter policies.
- Nested child transitions with independent timing and curves.
- Gesture-driven partial expansion and reversal.
- Optional background dimming, blur, and material effects when the renderer supports them.

Shared Element and Shared Bounds are separate semantic transition modes. Container Transform composes shared bounds with content and child transitions; it is not just a larger Hero.

### 5.3 Interactive navigation and predictive back

Examples include iOS edge-back, Android Predictive Back, in-app navigation, and interactive modal dismissal.

Required capabilities:
- A page/surface can participate as a transition group, not only as individual nodes.
- Outgoing and incoming surfaces can coexist in Presentation Scene during the transition.
- Gesture displacement maps to normalized transition progress.
- Velocity is available for commit/cancel decisions.
- Commit and cancel are distinct terminal outcomes.
- A cancelled transition returns to the current logical destination without a visual jump.
- Reversal, interruption, and a new navigation request can be handled by the existing session lifecycle.
- System-owned gesture boundaries and platform callbacks remain explicit. Cavetto must not claim ownership of OS-reserved gestures.

A deterministic Host-injected gesture test does not replace validation of actual OS gesture acceptance on physical devices.

### 5.4 Layout change, reflow, and virtualization

Examples include Grid/List conversion, reorder, insert/remove, responsive reflow, expanding sidebars, and list virtualization.

Required capabilities:
- Before/after layout snapshots.
- Target layout measurement or lookahead.
- Stable node identity across layout revisions.
- Coordinate-space conversion, including ancestor transforms.
- A distinction between layout-affecting animation and presentation-only compensation.
- FLIP/inverse-transform presentation for cases where final layout can be computed first.
- Continuous relayout for cases where the real layout itself must evolve.
- Snapshot/resource fallback when a virtualized source node is removed.
- Explicit behavior when a target is not mounted or cannot yet be measured.

Do not animate layout by blindly applying visual transforms where sibling layout must also change. Do not force a full layout pass every frame where presentation-only compensation is sufficient.

### 5.5 Scroll physics and nested scroll handoff

Examples include iOS rubber-banding, Android nested scroll, collapsing headers, pull-to-refresh, snapping, and scroll-linked parallax.

Required capabilities:
- Direct user-offset physics.
- Boundary condition and overscroll policy.
- Fling/friction simulation and spring-back.
- Carried momentum where applicable.
- Scroll delta consumption and propagation.
- Nested pre-scroll/post-scroll and pre-fling/post-fling coordination.
- Velocity handoff when one scroll container reaches a boundary.
- Scroll-linked properties driven from actual scroll position.
- Distinct handling for touch, wheel, and trackpad event sources.

A free-fling simulation alone is not a complete scroll architecture.

### 5.6 Multi-touch and gesture arbitration

Examples include simultaneous pan/pinch/rotate, drag between containers, card tilt, and nested gesture surfaces.

Required capabilities:
- Pointer/touch identity and capture.
- Gesture recognizer arbitration and explicit priority/failure relationships.
- Multiple pointers and combined gesture values.
- Coordinate conversion across transformed surfaces.
- Velocity tracking per relevant degree of freedom.
- Cancellation and ownership handoff.
- Interaction policy for moving transition proxies.

The Motion Runtime consumes normalized inputs. Platform backends and the Host input coordinator own event capture, recognition, and OS integration.

### 5.7 Retargeting, interruption, and overlapping transitions

Examples include reversing a page transition mid-gesture, changing a spring target while moving, starting another transition before the previous one settles, or removing a transition participant.

Required capabilities:
- Current value and velocity are first-class runtime state.
- Explicit Replace, Reverse, Retarget, ContinueVelocity, Blend, Freeze, and Cancel policies where meaningful.
- Session-level and property-level interruption rules.
- Atomic property ownership handoff.
- No implicit last-writer-wins behavior.
- Safe cleanup of stale participants and proxies.
- Deterministic terminal state and trace events.

### 5.8 Multi-object choreography and state-driven motion

Examples include a complete media-player expansion, coordinated page enter/exit, interactive onboarding, and layered Rive-like state-driven UI.

Required capabilities:
- Nested Motion Graphs.
- Sequence, parallel, delay, stagger, dependencies, loops, and nested groups.
- State machines with typed inputs and guarded transitions.
- Multiple independent state layers where appropriate.
- Blend states and explicit blending rules.
- One shared progress input driving multiple tracks with different mappings.
- Independent tracks that can continue or be interrupted without resetting unrelated tracks.

A State Machine is a discrete controller: it selects states and activates or retargets motion graphs, but it is not a value evaluator or a replacement for interpolation, physics, or property-mixing rules.

### 5.9 Shape, path, mask, and reveal transitions

Examples include icon morphs, circle-to-rounded-rectangle transitions, SVG path morphing, radial reveal, liquid/shape transitions, and animated clipping.

Required capabilities:
- Typed path/shape representation.
- Path compatibility/topology validation.
- Explicit path correspondence or resampling strategy for compatible morphs.
- Clip and mask coordinate spaces.
- Nested clipping and reveal composition.
- Deterministic behavior for incompatible paths: declared cross-fade, replacement, or unsupported result rather than fabricated interpolation.

### 5.10 2D/3D spatial transitions

Examples include card flips, perspective carousels, depth-based navigation, layered parallax, and spatial window movement.

Required capabilities:
- Transform decomposition and composition.
- Transform origin and parent/child transform propagation.
- 3D transform, perspective/camera parameters, and depth ordering where renderer capabilities permit.
- Consistent hit testing under the supported transform model.
- Explicit unsupported/fallback behavior on renderers without the required 3D path.

### 5.11 Material and compositor effects

Examples include backdrop blur, glass-like surfaces, blur/dim transitions, color matrix changes, gradients, shadows, and blend modes.

Required capabilities:
- Typed effect properties and grouping.
- Correct effect order and clip interaction.
- Backdrop sampling semantics.
- Renderer capability declaration.
- Bounded resource/layer allocation and predictable fallback.
- Frame scheduling and invalidation for animated effects.

A Motion property being expressible does not prove every GPUI backend can render it. Renderer support must be independently verified.

### 5.12 Text and content transitions

Examples include numeric text changes, title replacement, font-size/weight changes, line reflow, glyph effects, and symbol animation.

Required capabilities:
- Distinguish text-layout properties from glyph/presentation effects.
- Re-layout when font metrics or content changes require it.
- Stable semantic identity for content continuity.
- Explicit policy for incompatible text/glyph structures.
- Correct accessibility and selection semantics during temporary presentation.

### 5.13 Adaptive and system-integrated transitions

Examples include window resizing, orientation changes, fold/unfold, keyboard/IME appearance, safe-area updates, and platform-controlled navigation transitions.

Required capabilities:
- New target layout snapshots after environment changes.
- Retargeting without presentation jumps.
- Platform adapters for system progress and completion/cancellation callbacks.
- Explicit distinction between app-controlled and OS-controlled animation.
- Capability reporting for each platform/backend.
- Reduced-motion adaptation without changing the semantic outcome.

### 5.14 Architecture stress matrix

The following matrix is the minimum architecture acceptance set. It is not ordered by implementation priority.

| ID | Stress case | Required architecture |
|---|---|---|
| H01 | Shared element between unrelated components | Motion Domain, stable identity, transition proxy |
| H02 | Shared element across page replacement | Session-owned lifetime, source/target snapshots, handoff |
| H03 | Apple Music-style multi-element expansion | Transition group, shared progress, nested composition |
| H04 | Interactive iOS edge-back | Gesture driver, page surfaces, commit/cancel, velocity handoff |
| H05 | Android Predictive Back | Platform progress adapter, OS ownership boundary |
| H06 | Bottom Sheet drag/expand/dismiss | Direct manipulation, physics, nested-scroll arbitration |
| H07 | Grid/List reflow and reorder | Layout snapshots, stable identity, FLIP/lookahead |
| H08 | Nested scroll with collapsing header | Delta consumption and velocity handoff |
| H09 | Multi-touch pan/pinch/rotate | Gesture arbitration and multi-pointer input |
| H10 | Spring target changes mid-flight | Retargetable simulation and velocity continuity |
| H11 | Multiple animations write related properties | Typed channels and explicit mixer rules |
| H12 | Path morph and radial reveal | Shape/path model, mask and clip pipeline |
| H13 | 3D card/spatial transition | Transform3D, perspective, depth and hit-test policy |
| H14 | Blur/glass/material transition | Effect graph and backend capability contract |
| H15 | Text and number transition with reflow | Text layout/presentation separation |
| H16 | Window resize/orientation during a transition | Environment retarget and layout snapshots |
| H17 | Virtualized source removed during Hero | Snapshot/resource proxy and stable identity |
| H18 | A second transition starts before the first ends | Session interruption and participant handoff |
| H19 | Gesture, state machine, and timeline affect one element | Shared graph, drivers, typed mixer, ownership |
| H20 | Reduced-motion preference during navigation | Motion policy that preserves semantic navigation |

M0 must produce a feasibility record for every row: participant type, required geometry/data, driver, property channels, lifecycle, Host stage, renderer capability, replay method, expected evidence, and platform limitation. An unresolved architecture-level blocker must be resolved or documented as an explicit unsupported capability before the core contract is frozen.

## 6. Core motion model

Keep expected behavior, actual declarations, engine state, final presentation, and evaluation separate. The same object must not define the expectation and then serve as proof that it passed.

| Model | Meaning | Authority |
|---|---|---|
| `MotionSpec` | Expected behavior, measurable constraints, tolerances, sampling plan | Test/DevTools input |
| `MotionDescriptor` | Semantic transition, owner, trigger, source, targets, track graph | Application/framework adapter |
| `MotionTrackDescriptor` | Property channel, driver, model, dependencies, interruption policy | Motion declaration |
| `MotionAuthoringSource` | Agent-editable declarations stored beside application code and resources | Application project |
| `MotionIR` | Versioned, typed, serializable semantic representation retaining high-level transition meaning, bindings, dependencies, capability requirements, and source-map identity | Existing project Build Toolchain |
| `MotionProgram` | Validated/optimized Runtime execution representation packaged in the application Build Artifact | Application Build Artifact |
| `MotionGraph` | Queryable view of transitions, tracks, dependencies, targets, property ownership | Derived from descriptors and Runtime state |
| `MotionSnapshot` | Actual value, progress, velocity, lifecycle, and clock position at a sample point | Motion Runtime |
| `MotionTrace` | Ordered lifecycle/input/retarget/interruption events and selected causal samples | Runtime Evidence Collector |
| `PresentationSnapshot` | Effective values after mixing and Host presentation/layout, tied to a real frame | Cavetto GPUI Host Renderer |
| `MotionEvaluation` | Comparison of MotionSpec with independently collected engine and presentation evidence | Motion Evaluator |

### 6.1 Identity and source mapping

Each motion/track needs:

- `motion_id`, `track_id`, and optional `parent_motion_id`.
- Owner and semantic trigger.
- Stable `target_public_id` where available.
- Generation-scoped `scene_node_id` and `app_generation`; raw node IDs are not stable across generations.
- Group and dependency edges.
- `source_location` (file and symbol/range) when source mapping is available.
- Build Artifact digest, Motion IR node identity, and Motion Program instruction/track identity.
- Clock, run/session, Scene revision, and frame identity on observations.

The source map must bridge application source → MotionDescriptor/MotionTrackDescriptor → Motion IR → Motion Program → Runtime motion/track instance. It is bound to the immutable Build Artifact and App Generation. Development builds can expose source maps directly; optimized builds may use private sidecar debug symbols keyed by artifact digest. Do not require publishing application source to end users.

An Agent must be able to navigate from an observed track to its declaration and owner. Missing, stripped, ambiguous, or unavailable source mapping must be explicit.

### 6.2 Typed values and property channels

Do not represent every animated property as scalar `f32` endpoints. Define a typed `MotionValue` with explicit units and coordinate spaces.

Initial channel families:

- Scalar and vector: opacity, scale, radius, angle, offsets, position, and translation.
- Geometry: size, bounds, and Rect values with explicit coordinate spaces.
- Transform: 2D/3D transform components, origin, perspective, and depth where supported.
- Color and material: color/alpha, gradients, shadows, blur, and other renderer-declared effect parameters.
- Shape and clipping: corner geometry, path, clip, mask, and reveal parameters.
- Content-specific: text layout/glyph parameters, asset progress/inputs, and supported skeletal/joint values.

A target binding identifies a semantic target (node, transition group/surface, or renderer resource), a typed property channel, units/coordinate space, and the evaluator output expected by that channel. Channel support is capability-gated: declaring a type does not imply every renderer can present it. Each track declares its channel type and interpolation/mixing rules. Unsupported types or interpolators fail explicitly rather than being silently coerced.

### 6.3 Controllers, signal drivers, and evaluators

Motion control, value evaluation, target binding, and composition are separate responsibilities in one Motion Graph. They are orthogonal roles, not mutually exclusive animation types. A single transition may combine a State Machine, a Timeline, one or more Signal Drivers, several Evaluators, multiple targets, and explicit mixing rules.

The complete model has four orthogonal axes:

| Axis | Question | Main constructs |
|---|---|---|
| **Control** | When does motion activate, and what drives its progress or state? | Timeline Controller, State Machine Controller, Signal Drivers |
| **Evaluation** | How are values or geometry calculated? | Keyframes, Tween/Easing, Spring/Decay, procedural evaluators, layout/path/constraint solvers, asset adapters |
| **Target binding** | Which object and typed output are affected? | Logical node, transition participant/group, renderer resource, typed property channel |
| **Composition** | How are concurrent motions organized and resolved? | Sequence/Parallel/Stagger, nested graphs, Blend, Property Mixer, explicit ownership |

These axes form one composable graph and one Runtime, not four engines. The three control mechanisms are broad control patterns, **not an exhaustive taxonomy of animation types**. A specialized phenomenon such as particles, fluid motion, skeletal animation, path morphing, or a material effect is represented by an appropriate evaluator/solver or asset/render adapter, then driven and composed through the same graph. Conversely, any evaluator can be time-driven, state-activated, or signal-driven where its contract permits.

~~~text
Clock / Events / External Signals
              |
       Controllers / Drivers
              |
       Evaluators / Solvers
              |
         Target Bindings
              |
    Composition / Property Mixer
              |
     Effective Presentation Values
~~~

#### 6.3.1 Control mechanisms

The three primary control mechanisms are:

| Mechanism | Responsibility | Inputs and outputs | Typical use |
|---|---|---|---|
| **Timeline Controller** | Owns a temporal coordinate, schedules tracks/segments, and coordinates labels, offsets, dependencies, seeking, pause/resume, reverse, and completion. | Consumes the shared Runtime clock or an explicitly bound progress signal; emits normalized progress and activation windows for child nodes. | Timed transitions, multi-track choreography, sequence/parallel/stagger, delayed or synchronized tracks. |
| **State Machine Controller** | Owns discrete states, typed inputs, guarded transitions, and state entry/exit behavior. It decides which motion graph, timeline, or target state should become active. | Consumes discrete events and typed state inputs; emits state changes and activation/retarget/cancel decisions. | Buttons, menus, component states, navigation phases, multi-state interactions, and layered state-driven UI. |
| **Signal Driver** | Converts a continuously varying source into a typed, timestamped signal for one or more downstream evaluators/controllers. | Emits values with source identity, units, timestamp, and velocity/derivative when meaningful. | Gesture progress, drag position, scroll offset/velocity, system predictive-back progress, sensor/device motion, audio envelope, or explicitly exposed application/task progress. |

Interactive Drivers are Signal Drivers whose source is user or platform interaction. They include pointer/touch gestures, drag, scroll, and system transition progress. The broader Signal Driver contract also allows other bounded, typed Runtime signals; this does not authorize arbitrary per-frame JavaScript callbacks or unbounded application-code execution.

High-frequency signals must enter through the Host/Runtime-owned input path and be consumed by the Rust Motion Runtime. Discrete application changes may update typed bindings at commit boundaries. They must not be routed through per-frame Hermes or Dev Runtime RPC.

A Timeline Controller is **not** itself a Signal Driver or an interpolation algorithm. It coordinates time and child activation. It may use the shared Runtime clock, or its progress may be explicitly driven/scrubbed by a Signal Driver. A State Machine Controller is also not an Evaluator: it chooses state and activation policy but does not calculate intermediate property values.

A Motion State Machine owns only the motion/interaction states and transitions declared for its graph. It may consume application state changes and events, but it does not become the authority for application business state, navigation state, or component data. Those remain owned by the application; the adapter exposes typed state inputs and events to the Motion graph.

Discrete event triggers (for example `pressed`, `dismiss-requested`, `load-completed`, or `navigation-committed`) enter as typed State Machine inputs or explicit graph events. They do not require a fourth top-level control engine. Continuous values (for example drag progress, scroll offset, audio envelope, or system back progress) enter through Signal Drivers.

These mechanisms are composable rather than exclusive. For example, a gesture can drive timeline progress; a State Machine can choose between expanded and collapsed timelines; a timeline can sequence several evaluators; and a state change can retarget a Spring while preserving its current velocity.

#### 6.3.2 Keyframes, value evaluators, and specialized solvers

A **keyframe track** describes how a typed property value changes at ordered keyframe positions. A **Timeline** describes when and how tracks or segments are scheduled and coordinated. They are related but not interchangeable:

- Keyframes define sampled values and optional per-segment interpolation/curve behavior.
- A Timeline defines temporal positions, labels, sequencing, parallel regions, delays, dependencies, and parent/child coordination.
- A keyframe track may be placed on a Timeline, but it can also be driven by normalized gesture/scroll progress or another typed signal.
- One Timeline can coordinate many keyframe tracks, Spring-driven tracks, asset adapters, and discrete state transitions.

Value Evaluators map time/progress/input and model parameters to typed MotionValues:

| Evaluator family | Responsibility | Typical parameters or constraints |
|---|---|---|
| Keyframe evaluator | Interpolate between ordered typed values at keyframe positions. | Keyframe positions, typed values, per-segment interpolation and easing. |
| Tween / easing | Map normalized progress between explicit start and end values. | Start/end values, duration or normalized progress, easing curve. |
| Spring | Simulate convergence toward a target while preserving meaningful velocity. | Mass, stiffness, damping, initial velocity, rest thresholds. |
| Decay / inertia / friction | Evolve a value from initial velocity under a decay or friction model. | Initial velocity, decay/friction parameters, boundaries and stopping rules. |
| Procedural evaluator | Produce bounded, deterministic values from declared inputs and parameters. | A versioned built-in model and serializable parameters; not an arbitrary per-frame JS closure. |
| Constraint solver / IK | Solve coupled values subject to declared geometric or kinematic constraints. | Constraint graph, anchors, limits, topology and convergence policy. |

Some transitions require geometry-aware solvers rather than a generic scalar/vector interpolator. The architecture must keep explicit contracts for:

- **Layout / FLIP / lookahead:** consume source and target layout snapshots and produce coordinate-aware presentation compensation or continuous layout values through the Layout Transition Engine.
- **Path / shape morph:** validate topology and correspondence, then produce typed path/shape values; incompatible paths use an explicit cross-fade, replacement, or unsupported result.
- **Constraint / inverse kinematics:** solve related degrees of freedom as one bounded system rather than pretending each property is an independent Tween.
- **Asset animation:** delegate internal animation semantics to the asset runtime adapter described in section 7.9.

Every evaluator or solver emits typed values/contributions. It does not write directly to GPUI nodes, bypass the Property Mixer, or own the final rendered result.

#### 6.3.3 Temporal composition and property mixing

Keep two different forms of composition explicit:

1. **Temporal composition** arranges when graph nodes are active. Its structures include sequence, parallel groups, offsets/delays, stagger, dependencies, nesting, bounded loops, and synchronization. Timeline Controllers own the temporal coordinate and scheduling semantics for these structures.
2. **Property mixing** resolves simultaneous contributions that affect the same target/property channel. The Property Mixer owns this responsibility and follows the ownership rules in section 6.4.

Sequence, parallel, delay, and stagger are not interpolation models. A State Machine is not a substitute for temporal scheduling. The Property Mixer is not a Timeline. Keeping these concepts distinct prevents one layer from silently taking over another layer's responsibility.

#### 6.3.4 Combined example: interactive Bottom Sheet

A Bottom Sheet is not implemented by choosing one of the three control mechanisms. It combines them:

| Concern | Motion role |
|---|---|
| Closed, Dragging, Settling, Expanded, Dismissing | State Machine Controller owns discrete interaction states and commit/cancel decisions. |
| Finger position, drag progress, release velocity, nested-scroll remainder | Host-fed Signal Drivers provide continuous values and timestamps. |
| Direct manipulation while dragging; Spring/Snap after release | Evaluators map the live signal to presentation values, then use a retargetable Spring or bounded snap model on release. |
| Sheet bounds, translation, corner radius, clip, shadow, backdrop opacity | Typed target/property bindings define the visual outputs. |
| Sheet and backdrop move together; child content enters with stagger | Temporal composition coordinates the tracks; Property Mixer resolves any shared channel ownership. |

The same graph can be reversed during a drag, cancelled on release, or retargeted after layout changes without creating a second animation engine.

#### 6.3.5 Coverage boundary and extension rule

These roles cover the control and execution patterns needed by the H01–H20 interactive UI transition matrix, but they do **not** claim that Timeline, State Machine, and Signal Driver alone implement every animation phenomenon. Particle systems, fluid simulations, procedural noise, custom materials, skeletal rigs/IK, path morphing, text/glyph effects, and complex animated assets may require a specialized evaluator, solver, renderer capability, or asset-runtime adapter. Such mechanisms are evaluation/target capabilities, not new competing control engines by default.

Add a specialized mechanism only when a concrete target behavior requires it. It must declare typed inputs/outputs, lifecycle and determinism rules, resource bounds, renderer capability requirements, and evidence behavior, and it must integrate with the same Motion Graph, Property Mixer, Host presentation path, and DevTools evidence model. Do not create a parallel scheduler, target tree, or test runtime. Unsupported behavior remains explicit rather than being approximated as a semantically different animation.

### 6.4 Property ownership and interruption

The property mixer owns the final value for each supported presentation channel.

- A property slot is keyed by target identity and typed property channel.
- Default policy: one authoritative active owner per channel.
- Composition is allowed only with an explicit channel rule, such as additive translation or ordered transform composition.
- Retargeting defines whether current value and velocity are preserved.
- Cancellation/replacement defines the final value and ownership handoff.
- Conflicting tracks without a declared composition rule produce a diagnostic; do not rely on last-writer timing.

Base Scene value and effective animated presentation value are distinct. Sampling must not create a framework Scene mutation/Scene revision for every animation tick.

### 6.5 Motion Domain and stable identity

Motion identity must be independent of component instance identity, raw Scene node IDs, and Navigator Route IDs.

Conceptual identity fields:
- Domain/window identity.
- Logical application identity and optional provider-owned Surface instance identity.
- Namespace.
- Stable semantic key.
- Optional repeated-instance key.
- Generation-scoped logical node handle.
- Source mapping and owner, when available.

The Host-side Motion Domain registry resolves a stable semantic key to currently mounted logical participant(s). A key must not silently resolve to multiple ambiguous participants. Duplicate resolution requires an explicit instance key or deterministic matching policy.

Nested scopes narrow matching but do not change the identity format. The Window Motion Domain is a coordination boundary, not an authorization boundary: default participant matching is constrained to the owning logical application and its namespace, even when multiple applications share one Runtime Window. A provider-owned Surface may participate in a cross-application visual transition only through an explicit composition/Surface contract that exports bounded participant handles for Host orchestration; the consumer cannot enumerate or inspect the provider's private component tree. Cross-Window matching requires an explicit compositor/platform capability and is outside the default contract.

### 6.6 Transition Session and participant types

A Transition Session owns the lifetime of one semantic transition, independently of the lifetime of its logical participants.

A session can contain:
- A single element.
- Multiple shared elements.
- A subtree or container.
- A page/surface group.
- A renderer resource such as an image or vector asset.

Each participant records stable motion identity and node generation, source/target snapshots, presentation strategy, property bindings, visibility/hit-test/accessibility handoff policy, and resource cleanup behavior.

Session lifecycle is explicit: created, prepared, running, settling, committed, cancelled, failed. Terminal states release session-owned resources exactly once.

### 6.7 Presentation Proxy model

A Presentation Proxy is a temporary render participant that is not required to remain attached to its original logical node.

| Strategy | Meaning | Typical use |
|---|---|---|
| Live Proxy | References live renderable content without moving/reparenting the logical component | Dynamic controls or content that must keep updating |
| Snapshot Proxy | Presents a captured render snapshot | A complex subtree whose original lifetime may end |
| Resource Proxy | Presents an existing image, texture, vector, or other renderer resource | Covers, icons, images, vector assets |

A proxy declares coordinate space, effective transform, clip chain, corner geometry, opacity, z-order, input ownership, accessibility semantics, and cleanup/handoff policy.

Do not assume snapshot capture is supported for every GPUI element/backend. Unsupported capture must fail explicitly or use a declared live/resource fallback. A proxy is a Presentation Scene entry, not a new application component and not a second UI subtree.

### 6.8 Layout snapshots and coordinate spaces

A Rect alone is insufficient for cross-component transitions. A LayoutSnapshot should contain, where available:
- Generation-scoped node identity and layout revision.
- Local bounds and Window-space bounds.
- Local-to-parent and local-to-Window transform.
- Ancestor transform context.
- Effective clip chain and corner geometry.
- Z-order/stacking context.
- Relevant opacity and visibility.
- Optional text/image/resource geometry needed by the transition.

Snapshots declare units and coordinate spaces. Physical pixels, device-independent logical units, and normalized transition progress must not be mixed implicitly.

Source and target geometry are captured at defined Host layout barriers. If a target does not yet exist, the caller must request a target layout/materialization phase or provide an explicitly estimated target; the Runtime must not invent geometry.

### 6.9 Presentation and layout property semantics

Keep three values distinct:
- Base logical value: the value committed by the application/framework.
- Target layout value: the geometry/layout result that the application intends to reach.
- Effective presentation value: the value currently shown after motion evaluation and mixing.

Property channels are classified by their effect:
- Layout-affecting: width, height, flex basis, constraints, layout position.
- Presentation transform: translation, scale, rotation, skew, transform origin.
- Paint/compositor: opacity, color, shadow, blur, blend mode.
- Geometry/clip: bounds, corner radii, clip path, mask.
- Spatial: 3D transform, perspective, depth.
- Content-specific: text/glyph, path morph, asset progress.

The Host selects a valid application stage for each class. A transform-only transition must not mutate target layout. A real layout animation must update layout according to its declared mode; it must not pretend a paint transform moved siblings.

### 6.10 Continuous motion state and transform semantics

For continuously evolving properties, the Runtime preserves the meaningful handoff state: current value, current velocity when defined, current target, active driver/model, logical time, and lifecycle. Not every property has meaningful velocity; discrete/content changes use explicit transition policies.

Transform interpolation must not blindly interpolate matrix elements if that can produce invalid rotation/scale behavior. Prefer decomposition into translation, rotation, scale, skew, and perspective when supported. Path morph validates topology/correspondence; incompatible paths use a declared fallback rather than fabricated interpolation.

## 7. Runtime execution and GPUI presentation

### 7.1 Frame pipeline

~~~text
Framework / Application
  logical state + MotionDescriptor
              |
              v
       Window Motion Domain
  identity registry / Transition Session
              |
              +-----------------------------+
              |                             |
              v                             v
  Layout Transition Engine             Motion Runtime
  source/target snapshots              graph / drivers
  coordinate resolution                controllers / models
  lookahead / FLIP                     simulation / composition
              |                             |
              +--------------+--------------+
                             |
                             v
                      Property Mixer
                             |
                             v
                Effective Presentation State
                             |
                             v
                    Presentation Scene
             normal entries + temporary proxies
                             |
                             v
                 Cavetto GPUI Host Renderer
          layout / prepaint / hit-test / paint / composite
                             |
                             v
                         Actual Frame
~~~

The Host frame pipeline must define barriers between source capture, target layout, motion evaluation, presentation assembly, hit testing, painting, and frame completion. A transition must not read half-updated geometry from one layout revision and half-updated content from another.

### 7.2 Layout Transition modes

The Layout Transition Engine supports three semantic modes:

1. **Presentation compensation / FLIP**: compute final layout first, apply an inverse presentation transform, and animate it away. Use when the target layout can be resolved up front and visual compensation is sufficient.
2. **Lookahead-driven bounds transition**: measure target bounds before committing their presentation and animate observed bounds toward the target. Use when the layout system can provide a stable target measurement.
3. **Continuous relayout**: animate actual layout inputs and recompute layout as values evolve. Use only when the layout itself must change continuously, such as text reflow or constraints whose intermediate states matter.

The mode is selected by semantic property behavior and Host capability, not by a blanket rule that all layout animation should use transforms.

### 7.3 Presentation Scene assembly and proxy lifecycle

Presentation Scene assembly:
- Maps ordinary logical nodes to renderer presentation entries.
- Applies effective property values after mixing.
- Inserts transition-owned proxies for participants requiring independent presentation.
- Preserves explicit z-order and stacking relationships.
- Resolves clip/effect ancestry.
- Determines the single owner of input and accessibility semantics during a transition.
- Removes proxies only after a committed/cancelled handoff barrier.

For a shared-element transition, source and destination logical nodes must not both paint duplicate copies of the same visual element. The session declares when each original is suppressed and when the destination resumes normal presentation.

A page-level transition may use a Presentation Group representing a subtree or surface. It is not necessary to move every child node into the global layer individually.

### 7.4 GPUI integration stages

1. **Build/Commit**: commit logical Scene and semantic motion declarations.
2. **Layout**: resolve source/target layouts at explicit revisions.
3. **Motion evaluation**: evaluate Runtime state using clock and normalized inputs.
4. **Presentation assembly**: produce effective values and proxy entries.
5. **Hit testing**: use the same effective transform/clip geometry used by rendering, with declared input-owner policy.
6. **Prepaint/Paint/Composite**: render Presentation Scene through the authoritative GPUI Host path.
7. **Frame completion**: correlate MotionSnapshot and PresentationSnapshot with the completed frame identity.

Define invalidation and wake-up behavior. A logically running motion that schedules no further frame is not a working animation. A completed motion must stop requesting frames.

### 7.5 Transform, clipping, and hit-test consistency

- Define transform origin, local-to-Window transform, parent/child composition order, and coordinate conversion once.
- Transform decomposition must be consistent with the interpolation model.
- Clip chains must be represented in the coordinate spaces in which they are applied.
- Hit testing must account for the same presentation transforms and clips used to paint.
- A proxy's interaction ownership must be explicit: non-interactive, source-owned, destination-owned, proxy-owned, or redirected.
- Accessibility ownership must be declared by transition semantics; it must not be inferred solely from visual z-order.

### 7.6 Renderer capability contract

The Host exposes real capabilities for:
- Presentation transforms and transformed hit testing.
- Subtree/resource snapshot capture.
- Clip/mask and nested clip composition.
- Backdrop effects and blend modes.
- Transform3D, perspective, and depth.
- Dynamic path/shape rendering.
- Frame completion and presentation observation.

Motion descriptions can be portable while renderer support differs. Capability negotiation is explicit. Unsupported effects fail explicitly or use a documented fallback. A semantic requirement must not be silently downgraded to a visually different operation without recording that downgrade.

### 7.7 Platform input and system transition adapters

Platform adapters normalize input and system transition participation into Motion Runtime inputs:
- Touch/pointer trajectories, timestamps, capture, cancellation, and coordinate space.
- Gesture progress and release velocity.
- System-provided predictive-back/interactive-transition progress.
- Commit/cancel/completion callbacks.
- Scroll delta and velocity where the platform exposes them.

The adapter does not implement a second animation engine. It exposes available platform inputs and ownership constraints. App-controlled navigation and OS-controlled transitions remain distinct capabilities.

### 7.8 Scroll and nested-interaction coordinator

Nested scrolling belongs to the Host interaction coordinator, while motion physics belongs to Motion Runtime.

The coordinator defines:
- Which recognizer/container receives an input first.
- How much delta each participant consumes.
- How unconsumed delta propagates.
- How pre-scroll/post-scroll and fling phases are represented.
- How velocity is handed to a parent or sibling when a child reaches a boundary.
- How scroll-driven Motion Graph inputs are updated.

Do not let multiple nested scroll containers independently consume the same full delta.

### 7.9 Animation asset boundary

Rive, Lottie/dotLottie, and other asset runtimes are adapters/resources, not the UI Motion core.

Motion Runtime may control an asset adapter through typed inputs such as play, pause, seek/progress, speed, state-machine inputs, and lifecycle. The asset runtime owns its internal timeline/state/renderer semantics. Its output appears as a renderable resource or proxy in Presentation Scene.

This permits gesture progress to drive an asset or a Rive input without converting the asset's internal animation graph into Cavetto UI property tracks.

## 8. Motion Graph, snapshots, and events for DevTools

Cavetto DevTools reads a semantic graph, not inferred screenshots or a raw Scene tree.

### 8.1 Motion Graph query

It should answer:

- Which motions are active, scheduled, paused, completed, interrupted, or cancelled?
- Which tracks belong to a transition and which depend on others?
- Which target elements and property channels are controlled?
- Which owner/trigger/source declaration created the motion?
- Which track currently owns a property?
- Which transition replaces, retargets, or interrupts another?

### 8.2 Snapshot contents

MotionSnapshot includes, where applicable:

- Motion/track/target identity and lifecycle status.
- Clock ID, logical time, monotonic sample time, and progress.
- Typed current value, target value, velocity, and acceleration when meaningful.
- Driver/model identity and relevant effective parameters.
- Scene revision and App Generation.
- Related event sequence and frame identity when a corresponding frame exists.

PresentationSnapshot includes, where supported:

- Target identity and coordinate space.
- Logical layout bounds and effective presentation bounds.
- Transform, opacity, clip, z-order, and hit-test geometry.
- Renderer stage and exact frame identity.

MotionSnapshot is engine state. PresentationSnapshot is final Host state. Their difference is a primary diagnostic boundary.

### 8.3 Lifecycle events and sampling

Publish typed events such as:

- `motion.created`, `motion.scheduled`, `motion.started`
- `motion.paused`, `motion.resumed`
- `motion.interrupted`, `motion.retargeted`, `motion.reversed`
- `motion.completed`, `motion.cancelled`, `motion.failed`

Do not send one RPC or Hermes callback per frame. Use lifecycle events, bounded Runtime-owned sample buffers, explicit sample requests, test-configured sampling schedules, and event/cursor subscriptions. Record sampling interval, dropped samples, and buffer overflow. Never present sparse samples as a complete per-frame trace.

### 8.1 Development-only Motion and Presentation interventions

Authorized development execution may temporarily override Motion parameters, effective visual attributes and test signals in the actual Runtime/Host, including custom diagnostic scripts and stress trajectories. Reuse existing Motion/Presentation ownership and receipts; identify original, effective and measured values, scope and revoke outcome. No second scheduler or mirror renderer. Normal production frame evaluation remains Rust-owned; experimental JS and its cost are distinguished from production behavior and performance.

## 9. Time control, replay, and test modes

Use one Runtime clock abstraction. Do not create an independent Motion-only clock service.

| Mode | Clock/scheduler | Purpose | What it proves |
|---|---|---|---|
| Live Debug | Real monotonic time and actual Host scheduling | Observe a running app | Behavior on the observed target |
| Deterministic Test | Runtime virtual time and controlled task scheduling where supported | Stable assertions and replay | Logical behavior under declared controls |
| Performance Profiling | Real monotonic/VSync/frame scheduling | Frame time, missed frames, CPU/GPU stages, latency | Actual performance on the tested target |

### 9.1 Deterministic Clock contract

The test controller needs operations equivalent to:

- Reset clock and motion state to a declared Scenario baseline.
- Advance logical time by a specified duration.
- Step one controlled animation/frame sample.
- Read logical time and active motion state.
- Seek only when motion is stateless/time-addressable, or replay from a valid checkpoint/input history when motion depends on prior input or physics.

Advancing virtual time must run the actual sampler and Host presentation path. A test that computes a mathematical value without rendering must declare that it proves engine math only, not GPUI presentation.

A frame-step waits for the relevant renderer/frame completion barrier. Timeout or unsupported backend produces explicit incomplete/inconclusive evidence.

### 9.2 Input replay

Extend existing Host input and Scenario facilities to replay timestamped trajectories:

- Pointer/touch down, move, up, cancellation.
- Pointer capture and coordinate space.
- Velocity derived from recorded trajectory or explicitly supplied fixture.
- Scroll position and delta where supported.
- Gesture driver changes and commit/cancel outcomes.

Replay passes through actual Cavetto Host input, hit-testing, event bridge, framework callback, Scene commit, Motion Runtime, and Host rendering. Direct callback invocation may test an adapter but does not prove interaction acceptance.

### 9.3 Determinism limits

Determinism covers only controls the Runtime owns. Do not promise control over OS window management, system-reserved gestures, GPU driver scheduling, display refresh, external processes, physical-device event timing, or real presentation latency.

Virtual time measures controlled logical behavior, not physical presentation or real application throughput. Wall-clock execution costs under virtual control may be measured and labeled separately from real-clock profiling. Configurable load duration, rate, concurrency and resource budgets support both modes.

## 10. Motion Evaluation and diagnostics

Motion Evaluator compares MotionSpec with actual MotionSnapshot and PresentationSnapshot evidence. It verifies and diagnoses; it does not edit source code or self-tune animation parameters.

Initial assertion families:

| Assertion | Purpose |
|---|---|
| started / completed / cancelled | Lifecycle correctness |
| value-at-time / value-range | Track value and timing |
| target-reached / settled | End-state and convergence |
| no-position-discontinuity | Detect jumps at handoff |
| no-velocity-discontinuity | Detect velocity breaks during interruption/retarget |
| presentation-bounds-match | Compare intended and rendered geometry |
| visual-frame-match | Compare selected actual Host frames with target-specific reference frames under declared region/tolerance rules |
| property-owner-valid | Detect undeclared property conflicts |
| frame-observed | Confirm associated Host frame exists |
| max-frame-time / missed-frames | Real-clock performance checks |

Each assertion result contains expected constraint, actual observation, motion/track/target, test time, tolerance/units, status, and evidence references. Status distinguishes passed, failed, inconclusive, unsupported, timed out, and infrastructure failed.

Each MotionSpec may declare a bounded visual sample plan: normalized timeline times, key state-machine states, gesture progress points, and transition commit/cancel boundaries. Captures are made from the actual Host frame and recorded with the exact frame, target environment, Build Artifact, and App Generation identities.

Visual baselines are test inputs under the application/project's existing test-fixture ownership; the Evidence Store holds the run's captured frames and comparison results. Compare like-for-like target environments and renderer configurations. Support explicit dynamic-region masks and per-region tolerances so clocks, data, text or platform chrome do not make the whole frame unusable. Selected frames may be assembled into a contact sheet or short review sequence as Evidence Artifacts for Agent inspection; this is evidence output, not a separate Motion editor or media pipeline.

Pixel/region comparison is a useful regression oracle, not a complete judgement of motion quality. Combine it with semantic geometry, lifecycle, continuity, and performance assertions. An image/vision model may produce a diagnostic hypothesis, but must not be the sole authority for PASS on subjective qualities such as naturalness or visual polish.

Diagnostic hypotheses must be separate from measured facts and carry a confidence label. Missing evidence is inconclusive, not pass.

Target reach, position/velocity discontinuity, and geometry mismatch are machine-testable. “More natural”, “more elegant”, or “closer to Apple Music” requires a reference, structured human review, or supplementary visual assessment. Image recognition must not be the sole test oracle.

## 11. Evidence and persistence

Reuse the existing Cavetto Runtime Evidence Collector and SQLite Evidence Store.

Correlate, where applicable:

- Project, Target Environment, Runtime Process Instance, Development Session, App Generation.
- Scenario run, operation ID, motion ID, track ID, owner/trigger.
- Clock ID, logical/monotonic timestamps, event sequence.
- Scene revision, renderer stage, exact frame identity.
- MotionSnapshot, PresentationSnapshot, MotionTrace, MotionEvaluation.
- Source mapping and content-addressed frame/diagnostic artifacts.

Do not store every frame or raw sample by default. Use bounded sampling, selected frame artifacts, and explicit capture policies. High-frequency data stays off the GPUI UI thread and Hermes owner thread; the existing evidence ingestion contract owns durable writes and backpressure.

A Scenario passes only after required assertions and evidence are committed under existing Scenario/Evidence rules. Evidence collection failure cannot become PASS.

## 12. Proposed DevTools interface

This is the intended CLI surface, not an implementation claim:

~~~bash
cavetto-dev motion list
cavetto-dev motion inspect --id album-expand
cavetto-dev motion graph --id album-expand
cavetto-dev motion watch --id album-expand
cavetto-dev motion trace --id album-expand
cavetto-dev motion snapshot --id album-expand

cavetto-dev motion replay --scenario hero-transition
cavetto-dev motion evaluate --spec motion-spec.json
cavetto-dev motion compare --before run-a --after run-b
cavetto-dev motion report --run run-a
~~~

Clock/input operations are exposed through the same Dev Runtime protocol and existing Test Control surface. CLI syntax is a client concern; typed Runtime operations/receipts are authoritative. MCP and Cavetto Test SDK expose the same capabilities only after Runtime protocol operations are defined.

## 13. Implementation plan and acceptance gates

These are dependency-ordered gates **after the complete architecture has been designed and frozen**. They are not an animation-feature priority list. Do not implement only Tween/Fade/Spring first and defer Shared Element, interactive navigation, layout transitions, presentation proxies, nested scrolling, or interruption semantics. Section 5's hard-case matrix is the architecture authority.

### M0 — Existing-path audit and hard-case feasibility

Trace declaration, Scene storage, HostState reconciliation, controller activation, signal ingestion, scheduling, sampling, property application, frame identity, Trace, and evidence. Verify the repeated-render reset risk. Audit pinned GPUI APIs for frame scheduling, layout updates, transforms, clipping, and frame completion. Produce the hard-case feasibility matrix and freeze the orthogonal Controller/Signal Driver/Evaluator/Target Binding/Temporal Composition/Property Mixer contracts, plus ownership, type, coordinate-space, interruption, clock, and evidence semantics.

**Gate:** Every hard case has a valid model/path or a specific blocker and architectural resolution; the actual sample-to-frame path is identified; no unresolved property ownership, time, or lifecycle contradiction remains.

### M1 — Platform-independent Motion Engine

Add proposed `cavetto-motion`. Freeze and implement the serializable Motion Graph contracts for Timeline Controllers, State Machine Controllers, Signal Drivers, typed target bindings, evaluator/solver nodes, temporal composition, and property mixing. Implement the evaluator families required by the H01–H20 feasibility matrix, including keyframe/Tween interpolation, Spring and decay/inertia behavior, and the geometry-aware solver boundaries. Preserve lifecycle, retargeting, cancellation, and deterministic ownership semantics.

This gate establishes the complete extension contracts before implementation is narrowed to verified requirements; it does not require implementing every conceivable procedural, material, particle, or asset-specific solver in the first engine increment.

**Gate:** Core runs without GPUI/Hermes dependencies; deterministic unit/state tests cover controller transitions, signal sampling, interpolation, physics, geometry/constraint boundaries, normal operation, retargeting, interruption, and property conflicts; unsupported combinations fail explicitly.

### M2 — Runtime and Host presentation integration

Connect descriptors/sampling to Cavetto GPUI Host Renderer. Preserve unchanged track state across reconciliation. Apply values at the correct Host stage, relayout where required, and correlate presentation with real frame identity.

**Gate:** A live GPUI app executes Tween and Spring; reconciliation does not restart motion; engine and Presentation snapshots match the rendered result; Runtime-driven animation requires no per-frame Scene mutation or Hermes callback.

### M3 — Semantic Motion Graph and Runtime observation

Publish descriptors, graph queries, stable targets, source mappings, lifecycle events, snapshots, bounded sampling, subscriptions, overflow reporting, and Trace/evidence integration.

**Gate:** An Agent discovers a transition, inspects tracks/owners, watches events, and retrieves samples with exact clock/generation context. Missing source mapping, stale references, and dropped samples are explicit.

### M4 — Deterministic Clock and Host input replay

Add virtual clock control and frame-step barriers. Extend Scenario/Test Control with clock operations and timestamped pointer/touch/scroll trajectories. Define replay/checkpoint rules for history-dependent motion.

**Gate:** The same controlled Scenario reproduces state and presentation within tolerances; gesture tests use real Host input/rendering; invalid seek is rejected or replay-backed.

### M5 — MotionSpec and Motion Evaluator

Define MotionSpec and assertion semantics. Compare engine and presentation evidence, generate structured violations, evidence references, and separate diagnostic hypotheses. Promote stable scenarios into regression suites.

**Gate:** Injected position jumps, velocity discontinuities, target-not-reached, invalid property ownership, and missing-frame evidence are classified correctly. Missing evidence never passes.

### M6 — Cavetto DevTools interfaces

Add Motion commands to `cavetto-dev`. Expose identical typed operations through MCP and Cavetto Test SDK. Produce machine-readable reports and persisted evidence references.

**Gate:** An Agent inspects, replays, evaluates, compares, and reports through the shared Dev Runtime protocol. CLI/MCP/SDK receipts are equivalent. No client-specific motion engine/state exists.

### M7 — Cross-platform quality and performance validation

Validate representative archetypes on supported desktop, mobile, and Web targets. Test reduced motion, OS gesture ownership, refresh-rate variance, device-input differences, real frame-time distributions, missed frames, CPU/GPU stages, and input-to-render latency where available.

**Gate:** Support/unsupported behavior is documented per capability. Performance uses real clocks and measured stages. Virtual-clock results are never reported as real performance.

## 14. Non-goals and constraints

- Do not create a standalone Motion project/workspace, Motion application package lifecycle, separate Motion build service, or Motion-only preview Runtime. Authoring source belongs to the application; compiled programs belong to the application Build Artifact.
- Do not move application compilation or source mutation into Cavetto Dev Runtime. The project Build Toolchain owns build passes; Dev Runtime owns live application control and diagnostics.

- Do not make a third-party JavaScript animation library the authoritative Runtime engine.
- Do not make screenshot recognition the only way to understand or test motion.
- Do not add a second application UI tree, framework runtime, animation scheduler, Scenario Runner, trace bus, or evidence database.
- Do not execute every animation frame through Hermes or DevTools RPC.
- Do not turn DevTools into an autonomous Agent or source-code mutation system.
- Do not design or implement a Motion GUI editor, visual timeline editor, or user-facing animation debugging application as part of this architecture. Agent-driven development uses structured declarations, CLI, Runtime operations, trace, simulation, and replay. A human-facing inspection UI is a later product concern and is intentionally out of scope here.
- Do not define visual timing tokens here; they belong to the Cavetto Design System Motion specification.
- Do not promise cross-Window transitions unless the platform compositor explicitly supports them.
- Do not claim platform support or GPU presentation latency without target-specific evidence.
- Do not silently downgrade unsupported effects, transforms, snapshots, or platform transition capabilities.

## 15. Research references and adopted lessons

These references inform the architecture; they are not dependencies approved for direct inclusion in Cavetto Runtime.

| Reference | Verified capability | Adopted architectural lesson |
|---|---|---|
| [After Effects animation basics](https://helpx.adobe.com/after-effects/desktop/animate-in-after-effects/animation-basics/animation-basics.html) | Layer/property timeline, keyframes, interpolated values, Value Graph and Speed Graph, and property expressions | Preserve track/keyframe/curve and property-dependency concepts in the authoring model. Do not confuse rendered video output with an interactive UI Motion Program. |
| [Rive CLI overview](https://github.com/rive-app/rive-docs/blob/main/cli/overview.mdx) and [Rive for AI agents](https://rive.app/agents) | Text-based RML authoring, CLI compilation, inspection, no-window frame capture, simulated input/data, script tests, and CI integration | Agent-authored source, deterministic build artifacts, inspectable outputs, and tests belong in one development pipeline. Rive remains an optional graphical-asset runtime, not Cavetto's UI-transition engine. |
| [Figma Motion timeline](https://help.figma.com/hc/en-us/articles/41405906446999-Use-the-Figma-Motion-timeline), [Figma Motion handoff](https://help.figma.com/hc/en-us/articles/41296356954263-Hand-off-animations-to-development) | Keyframes, timeline/playhead, easing/timing variables, reusable animated components, and MCP-delivered animation context; Figma Motion is documented as open beta | Preserve high-level keyframe/timeline semantics and design references in authoring/IR; do not require a GUI editor inside Cavetto. |
| [Anime.js Timeline](https://animejs.com/documentation/timeline) | Timelines synchronize animations, timers, callbacks, labels, and relative positions | Use explicit timeline coordinates and reusable composition semantics rather than unrelated node-local scalar tracks. |
| [GSAP Flip](https://gsap.com/docs/v3/Plugins/Flip/) | First/Last/Invert/Play; geometry snapshots; nested transforms; multiple elements; interruption handling | Layout transitions require source/target layout capture, coordinate-aware inverse presentation, and session-level ownership. |
| [React Native Reanimated Worklets](https://docs.swmansion.com/react-native-reanimated/docs/guides/worklets/) | Worklets are transformed into serializable objects and run on the UI Runtime to calculate view styles/react to events | Keep high-frequency evaluation close to the Host/render thread; do not route every animation frame through framework renders or cross-runtime RPC. |
| [Flutter WidgetTester.pump](https://api.flutter.dev/flutter/flutter_test/WidgetTester/pump.html) | A duration advances FakeAsync time and triggers a frame; live mode uses real delay | Reuse one controlled Runtime clock and explicit frame-step barriers for deterministic tests, while keeping real-time performance tests separate. |
| [Android predictive back](https://developer.android.com/guide/navigation/custom-back/predictive-back-gesture) | Compose exposes a progress stream for custom animations; callbacks can change whether system predictive animations run | Model system-owned versus app-owned gesture control explicitly. A framework must not assume it can always replace OS navigation motion. |
| [Figma animation export limitations](https://help.figma.com/hc/en-us/articles/41307983648407-Export-animations-from-Figma) | Lottie export does not preserve all shader/video/gradient/glass behavior | Import/export adapters must perform capability checks and report semantic loss; an exported preview file is not proof of Runtime equivalence. |

## 16. Decision summary

### Application build and source integration

- The application build pipeline statically validates Motion definitions and emits a versioned Motion IR/Program within the same immutable Build Artifact as the app bundle.
- Motion Program, application bundle, assets, manifest, source/debug mappings, and App Generation remain bound to one artifact identity; no independent Motion activation lifecycle exists.
- The Agent can trace an actual Runtime track to its source declaration through Build Artifact-bound source mapping, then rebuild/update/replay through the existing project and DevTools toolchain.
- Dynamic geometry, input trajectories, and live renderer capability are resolved at Runtime, not baked into the Motion Program.

### Runtime and Host architecture decisions

1. Motion Engine belongs to Cavetto Runtime; inspection/control belong to Cavetto Dev Runtime through the existing DevTools control plane.
2. The platform-independent engine is the proposed `cavetto-motion` component. It does not depend on GPUI, Hermes, a framework, CLI, or Dev Runtime.
3. Logical UI Scene remains the authoritative application structure. Motion does not mutate business state or target layout every frame.
4. Every Window has a default Motion Domain with stable semantic identities and nested matching scopes. Motion identity is independent of component, page, and Route identity.
5. Transition Session owns cross-node, cross-subtree, and page/surface transition lifetime.
6. Presentation Scene is a derived render-oriented projection, not a second UI tree. It contains ordinary node references and temporary proxies.
7. Shared Element, Shared Bounds, Container Transform, page transitions, and Layout/FLIP are different transition policies built on the same Domain, Session, layout snapshot, and Presentation infrastructure.
8. Motion Graph uses four orthogonal axes: Control (Timeline Controller, State Machine Controller, Signal Drivers), Evaluation (typed value evaluators and specialized geometry/physics/procedural solvers), Target Binding (logical nodes, transition participants, resources, and typed property channels), and Composition (temporal graph composition plus Property Mixer). The three control mechanisms are not an exhaustive animation taxonomy. Timeline is not a Driver; Keyframes are value-track data/evaluation, not a Timeline; a Motion State Machine does not own application business state. These roles compose in one graph rather than becoming separate engines.
9. Typed Property Channels provide deterministic ownership and composition. Retargeting and interruption preserve meaningful current value and velocity.
10. Layout-affecting values, presentation transforms, paint/compositor effects, geometry/clip, and content-specific animation use distinct Host application stages.
11. GPUI rendering and hit testing share effective presentation geometry. Renderer capabilities and platform limitations are explicit.
12. Platform input adapters supply normalized gestures and system transition progress; they do not implement a competing animation engine or claim OS-owned gestures.
13. Rive/Lottie and other animated assets remain separate asset runtimes controlled through adapters and represented as Presentation Scene resources.
14. Agent development uses CLI, Runtime inspection, Manual Clock, input simulation, Trace, and Replay. No Motion GUI is in scope for this architecture.
15. The hard-case matrix H01–H20 is the architecture acceptance authority. Freeze the complete model before implementation; implementation gates are dependency constraints, not a simple-animation-first strategy.
16. Existing Trace, Scenario, Test Control, and SQLite Evidence Store remain the single testing and evidence infrastructure.
