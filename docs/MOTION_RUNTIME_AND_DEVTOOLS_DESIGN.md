# Cavetto Motion Architecture — Runtime & DevTools

- **Status:** Proposed architecture; implementation not started
- **Scope:** Motion execution in Cavetto Runtime; inspection, testing, diagnostics, and Agent iteration in Cavetto DevTools
- **Design authority:** [Cavetto Design System](design-system/README.md) and [Design Philosophy](design-system/PHILOSOPHY.md)
- **Product backlog:** [Motion Engine & DevTools Motion](product/feature-inbox.md#motion-engine--devtools-motion)
- **Naming authority:** [Cavetto Project Naming and Clean-Break Rename Plan](PROJECT_NAMING_AND_REBRANDING_PLAN.md)

## 1. Purpose and product boundary

Cavetto needs one motion architecture that can express complex interface transitions, execute them consistently across supported targets, and expose enough structured evidence for developers and Coding Agents to debug and test them.

This is the technical architecture. It does not define visual motion tokens or freeze duration/easing values.

| Area | Owner | Responsibility |
|---|---|---|
| Motion design language | Cavetto Design System | Spatial Continuity, motion principles, reduced-motion behavior, semantic tokens, visual recipes, platform adaptation |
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
| Proposed motion engine crate | `cavetto-motion` |
| GPUI-backed renderer | Cavetto GPUI Host Renderer |
| Dev Runtime module | `motion` |
| CLI entrypoint | `cavetto-dev` |
| CLI command group | `cavetto-dev motion` |
| MCP server identity | `cavetto-dev-mcp` |

The proposed `cavetto-motion` crate is a new, platform-independent Runtime component. It must not depend on GPUI, Hermes, a particular UI framework, Dev Runtime, or CLI. The GPUI host adapter consumes its presentation output.

Motion inspection, control, and evaluation are capabilities/modules of Cavetto Dev Runtime, not separate daemons. CLI and MCP are protocol clients/adapters; they do not implement another motion engine.

The repository-wide Clean Break rename is a separate, unfinished repository workstream. Existing source paths cited below still use pre-rename names. They are source-audit locations, not approved names for new Cavetto-owned identifiers. Apply target names from the naming plan when the paths are renamed.

## 3. Architecture and data flow

~~~text
Cavetto Design System
  motion principles / tokens / recipes
                 |
                 v
Application + Framework Adapter
  semantic motion declarations and trigger context
                 |
                 v
Cavetto Runtime: cavetto-motion
  Clock -> Drivers -> Motion Models -> Sampler
                    -> Property Mixer
                    -> Effective Presentation State
                 |
                 v
Cavetto GPUI Host Renderer
  layout / prepaint / paint / hit-test geometry
                 |
                 v
             Actual Frame
                 |
       +---------+----------+
       |                    |
       v                    v
Presentation Snapshot   Frame Evidence
       |                    |
       +---------+----------+
                 |
                 v
Cavetto Dev Runtime
  Motion Graph / Inspector / Controller / Evaluator
                 |
       +---------+----------+
       |                    |
       v                    v
cavetto-dev motion       MCP / Test SDK
       |
       v
Existing Scenario + Evidence Collector + SQLite Evidence Store
~~~

Ownership constraints:

1. Cavetto Runtime owns motion correctness and executes motion in production and development builds. Motion must not require DevTools.
2. Framework adapters declare motion intent, targets, triggers, and owners; they must not run competing hidden animation algorithms for host-controlled properties.
3. Cavetto GPUI Host Renderer is the authoritative GPUI presentation path. A debug preview or summary renderer is not evidence that the real Host Renderer applied a motion.
4. Cavetto Dev Runtime observes and controls the same Runtime engine; it does not mirror animation state in a second implementation.
5. CLI, MCP, and Test SDK share the same versioned Dev Runtime protocol, validation, permissions, leases, receipts, and evidence references.
6. Motion events and samples use the existing Runtime Evidence Collector. Do not add a Motion-only bus or database.

## 4. Existing repository baseline and gaps

The initial source audit was performed against the current repository before the Clean Break rename.

| Current source location | Observed baseline | Consequence |
|---|---|---|
| `crates/ui-mutation/src/contract.rs` | `AnimationCommand` has one track ID, action, string property, scalar `f32` from/to, duration, and optional easing. Actions are Start, Pause, Resume, Cancel, Finish. | Narrow command shape, not a typed multi-property model or complete transition graph. |
| `crates/gpui-framework-host/src/host_state.rs` | `AnimationTrackRuntime` stores command, `started_at`, and paused state. | Stored track state does not prove the motion is sampled and applied to final rendered properties. |
| `crates/gpui-framework-host/src/host_state.rs` | `sync_with_scene()` reinserts observed tracks with `started_at = now`; `render_scene_tree()` calls this reconciliation. | Repeated reconciliation can reset a running track's start time. Reconciliation must preserve unchanged active state and only create/retarget when its descriptor or lifecycle changes. |
| `crates/gpui-framework-host/src/renderer.rs` | The inspected renderer synchronizes HostState and builds GPUI elements; the initial audit did not identify a complete sampler-to-effective-property-to-frame path. | M0 must trace and verify the complete execution path before adding inspection commands. |
| `crates/gpui-agent-runtime/src/scenario.rs` | Scenario steps are generic UI actions and assertions cover general UI/application outcomes. No motion-specific clock, gesture trajectory, or continuity assertions were identified. | Extend the existing Scenario IR/Test Control instead of creating a motion runner. |
| `crates/gpui-dev-cli/src/main.rs` | The current command enum has no Motion command group. | Add Motion under the renamed `cavetto-dev` after Dev Runtime operations exist. |

These findings are a starting audit, not a claim that every call site has been exhaustively inspected. M0 must trace declaration/mutation, Scene storage, HostState reconciliation, scheduling, sampling, composition, GPUI layout/render, frame identity, Trace, and evidence.

**Immediate correctness issue:** a render callback must never silently restart an unchanged track. A new start or retarget must be caused by an authoritative descriptor/lifecycle change, not by repeated Scene-to-Host synchronization.

## 5. Hard-case architecture validation

Do not freeze the architecture after testing only a simple opacity tween. The following are architecture stress tests: the model, Host boundary, interruption rules, clock, and observation contract must all be capable of expressing them.

### 5.1 Shared-element / Hero transition

A source element in one component/page transitions into a corresponding destination element, potentially across page ownership and Scene subtree lifetimes.

Required capabilities:

- Stable shared-element identity independent of ephemeral Scene node IDs.
- Source and destination geometry snapshots in declared coordinate spaces.
- A transition-owned flight/presentation layer that can outlive either original subtree.
- Interpolation of position, size, transform, corner geometry, clipping, and content presentation.
- Explicit z-order, hit-test ownership, and handoff at completion/cancellation.
- A traceable record of source, destination, transition owner, and handoff frame.

A normal node-local track is insufficient for the complete lifecycle.

### 5.2 Interactive edge-back / gesture-driven transition

The transition is driven by pointer/touch input, not elapsed time alone.

Required capabilities:

- Pointer capture and normalized gesture trajectory.
- Progress driven by displacement, with velocity available for completion decisions.
- Distinct commit and cancel outcomes.
- Cancel/reversal beginning from the current presentation state.
- Interruption/handoff without position or velocity discontinuity.
- Explicit OS ownership and system-reserved gesture boundaries. Cavetto must not assume it can intercept a gesture owned by the operating system.

A deterministic Host-injected gesture test does not replace physical-device OS gesture acceptance.

### 5.3 Spring interruption and retargeting

A running spring receives a new destination before settling. Preserve current value and velocity, define the target handoff, and emit a traceable retarget event. Do not restart from the original source or silently drop velocity.

### 5.4 Additional required model coverage

Also validate:

- Layout/FLIP transitions using before/after geometry and layout invalidation.
- Scroll-linked and continuously input-driven motion.
- Parallel, sequential, staggered, and nested multi-track transitions.
- Navigation enter/exit transitions with overlapping lifetimes.
- Morphing, 2D/3D transforms, clipping, masks, color, and opacity where supported by the Host.
- Competing tracks targeting one property, with explicit ownership/composition semantics.
- Reduce Motion and platform-specific motion policy without changing semantic task outcomes.

M0 produces a feasibility matrix per archetype: required data, driver, lifecycle, Host capabilities, replay method, evidence, and platform limitations. Resolve architecture-level blockers before freezing the model.

## 6. Core motion model

Keep expected behavior, actual declarations, engine state, final presentation, and evaluation separate. The same object must not define the expectation and then serve as proof that it passed.

| Model | Meaning | Authority |
|---|---|---|
| `MotionSpec` | Expected behavior, measurable constraints, tolerances, sampling plan | Test/DevTools input |
| `MotionDescriptor` | Semantic transition, owner, trigger, source, targets, track graph | Application/framework adapter |
| `MotionTrackDescriptor` | Property channel, driver, model, dependencies, interruption policy | Motion declaration |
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
- Clock, run/session, Scene revision, and frame identity on observations.

An Agent must be able to navigate from an observed track to its declaration and owner. Missing source mapping must be explicit.

### 6.2 Typed values and property channels

Do not represent every animated property as scalar `f32` endpoints. Define a typed `MotionValue` with explicit units and coordinate spaces.

Initial families:

- Scalar: opacity, scale, radius, angle, numeric offsets.
- Point: position and translation.
- Size and Rect: dimensions and geometry.
- Transform: 2D/3D matrices or normalized transform components.
- Color: color channels and alpha.
- Clip/Shape: supported clipping and shape parameters.

Each track declares its channel type and interpolation/mixing rules. Unsupported types or interpolators fail explicitly rather than being silently coerced.

### 6.3 Drivers, models, and composition

Keep the driver separate from the mathematical model.

| Driver | Input | Typical use |
|---|---|---|
| Time | Runtime clock | Timed transitions and keyframes |
| Gesture | Pointer/touch progress and velocity | Interactive navigation, drag, swipe |
| Scroll | Scroll position/velocity | Scroll-linked effects |
| Timeline | Parent timeline and dependency edges | Sequence, parallel, stagger, orchestration |

Initial models:

- Tween with explicit easing.
- Spring with mass/stiffness/damping and initial velocity.
- Keyframes with normalized or time-based segments.
- Physics/inertial motion where required.

Sequence, parallel, delay, stagger, and nesting are composition structures, not separate interpolation algorithms.

### 6.4 Property ownership and interruption

The property mixer owns the final value for each supported presentation channel.

- A property slot is keyed by target identity and typed property channel.
- Default policy: one authoritative active owner per channel.
- Composition is allowed only with an explicit channel rule, such as additive translation or ordered transform composition.
- Retargeting defines whether current value and velocity are preserved.
- Cancellation/replacement defines the final value and ownership handoff.
- Conflicting tracks without a declared composition rule produce a diagnostic; do not rely on last-writer timing.

Base Scene value and effective animated presentation value are distinct. Sampling must not create a framework Scene mutation/Scene revision for every animation tick.

## 7. Runtime execution and GPUI presentation

~~~text
Committed Scene / Semantic Motion Declaration
                  |
                  v
          Motion Descriptor
                  |
                  v
          Driver + Motion Model
                  |
                  v
            Clock / Input
                  |
                  v
             Sampler
                  |
                  v
           Property Mixer
                  |
                  v
     Effective Presentation State
                  |
                  v
       Host Layout / Prepaint / Paint
                  |
                  v
             Actual Frame
~~~

1. Framework adapters declare motion intent, target, trigger, and owner. They do not run a hidden competing engine for host-controlled properties.
2. Motion Runtime owns time-dependent calculations and lifecycle state.
3. Property Mixer produces effective values without mutating base Scene state each tick.
4. Host Renderer maps values to GPUI properties. Layout-affecting properties trigger required layout work; paint/compositor properties may use a presentation-only path only when the pinned Host supports it. Do not assume all properties bypass layout.
5. Presentation observation occurs after the relevant Host stage and is tied to the actual frame identity.
6. Frame capture is supporting evidence, not a substitute for engine trajectory or final geometry measurements.

The implementation must define scheduler invalidation and frame wake-up behavior. A logically running motion that schedules no further frame is not a working animation.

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

Virtual time must never be used to report real rendering performance.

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
| property-owner-valid | Detect undeclared property conflicts |
| frame-observed | Confirm associated Host frame exists |
| max-frame-time / missed-frames | Real-clock performance checks |

Each assertion result contains expected constraint, actual observation, motion/track/target, test time, tolerance/units, status, and evidence references. Status distinguishes passed, failed, inconclusive, unsupported, timed out, and infrastructure failed.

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

These are dependency-ordered gates, not permission to skip prerequisite validation.

### M0 — Existing-path audit and hard-case feasibility

Trace declaration, Scene storage, HostState reconciliation, scheduling, sampling, property application, frame identity, Trace, and evidence. Verify the repeated-render reset risk. Audit pinned GPUI APIs for frame scheduling, layout updates, transforms, clipping, and frame completion. Produce the hard-case feasibility matrix and freeze ownership, type, coordinate-space, interruption, mixer, clock, and evidence contracts.

**Gate:** Every hard case has a valid model/path or a specific blocker and architectural resolution; the actual sample-to-frame path is identified; no unresolved property ownership, time, or lifecycle contradiction remains.

### M1 — Platform-independent Motion Engine

Add proposed `cavetto-motion`. Implement typed values/channels, drivers, Tween, Spring, keyframes, composition, lifecycle, retargeting, cancellation, and property mixing. Test interpolation, spring behavior, state transitions, interruption, and conflicts.

**Gate:** Core runs without GPUI/Hermes dependencies; deterministic unit/state tests cover normal, boundary, and interruption cases; unsupported combinations fail explicitly.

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

- Do not make a third-party JavaScript animation library the authoritative Runtime engine.
- Do not make screenshot recognition the only way to understand or test motion.
- Do not add a second UI tree, animation scheduler, Scenario Runner, trace bus, or evidence database.
- Do not execute every animation frame through Hermes or DevTools RPC.
- Do not turn DevTools into an autonomous Agent or source-code mutation system.
- Do not define visual timing tokens here; they belong to the Cavetto Design System Motion specification.
- Do not claim platform support or GPU presentation latency without target-specific evidence.

## 15. Decision summary

1. Motion Engine belongs to Cavetto Runtime; inspection/control belong to Cavetto DevTools through Cavetto Dev Runtime.
2. The proposed engine is a platform-independent `cavetto-motion` crate; GPUI-specific application belongs in Cavetto GPUI Host Renderer.
3. Agent reasoning uses Motion Graph and source mapping, not screenshots alone.
4. Engine state and final Host presentation are separate evidence layers.
5. Clock control and input replay extend existing Test Control and Scenario.
6. Evaluation compares explicit expectations with independent Runtime/Host evidence.
7. Existing Trace and SQLite Evidence Store remain the single evidence system.
8. Begin with M0 hard-case feasibility and actual execution-path audit, not CLI commands or simple tween demos.
