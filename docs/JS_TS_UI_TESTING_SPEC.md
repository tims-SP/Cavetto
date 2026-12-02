# JavaScript / TypeScript UI Testing Framework — Design

- **Status:** Proposed design
- **Version:** 0.1
- **Primary API language:** TypeScript / JavaScript
- **Execution engine:** The repository's pinned Hermes runtime
- **UI host:** GPUI in-process test environment
- **Related implementation:** \`shared/scene.js\`, \`renderers/*\`, \`crates/ui-mutation\`, \`crates/hermes-gpui-spike\`
- **Implementation status:** Design only. This document does not claim that the test DSL, Hermes test runner, GPUI scene host, or integration described here is implemented.

## 1. Decision

Build a Flutter-style UI component testing framework whose tests are written in TypeScript/JavaScript and execute with the application's Hermes runtime.

The developer-facing experience should resemble \`flutter_test\`:

- define a test in JS/TS;
- mount a framework component into an isolated GPUI test surface;
- find elements by user-visible semantics or an explicit test ID;
- send user-like input;
- advance framework time and frames deterministically;
- assert text, state, focus, layout and rendering;
- receive a reproducible failure report.

The test author MUST NOT need to write Rust tests, instantiate \`TestAppContext\`, know about \`TestWindow\`, or manage GPUI entities.

Rust remains responsible for the GPUI host implementation: creating the in-process test app/window, applying the committed Scene, driving GPUI layout and event dispatch, and rendering through GPUI. It is an implementation boundary behind the JS/TS API, not the test authoring model.

## 2. Scope: in-process widget testing, not platform E2E

This framework tests the UI pipeline inside one process:

~~~text
TypeScript test
      |
GPUI Test API (JS)
      |
Framework adapter (Svelte / Solid / Vue / React)
      |
Framework component and reactive scheduler
      |
Existing project renderer
      |
shared Scene + Mutation batches
      |
Hermes / JSI host bridge
      |
Rust Scene + GPUI Test Host
      |
GPUI event dispatch / layout / paint
~~~

There is no need to launch a production app, open a real OS window, connect to a device, or run a browser automation service for these tests.

GPUI's \`TestPlatform\` and \`TestWindow\` may be used internally as a simulated implementation of GPUI's \`Platform\` abstraction. That does not make the test suite platform-bound: the test API, component fixtures, selectors, scenarios, assertions and reports remain the same, and the test window is not an OS window.

Platform Integration Tests are a separate, smaller test layer for behavior that genuinely depends on a native OS or GPU facility. They are not the foundation of this framework.

## 3. Why the test code must execute in Hermes

The app framework code is compiled and executed by Hermes. Running component tests only in Node/V8 would test a different JavaScript engine and a different host environment.

The primary conformance path therefore compiles test files and application components into Hermes bytecode and runs them in the same pinned Hermes runtime implementation used by the project.

Node.js is allowed as a development-time CLI/build orchestrator. It is not the authoritative runtime for Hermes component tests.

Hermes embedding supports execution of bytecode in an embedded runtime. A host-owned event loop must also drain the runtime's microtask queue; the JSI Runtime API defines \`drainMicrotasks()\` for this host responsibility. The project's current Hermes wrapper does not yet expose a test-oriented microtask pump, so this must be verified and added as part of the first implementation spike.

Relevant references:
- [Hermes engine and bytecode execution](https://github.com/facebook/hermes)
- [JSI Runtime microtask queue API](https://github.com/facebook/react-native/blob/main/packages/react-native/ReactCommon/jsi/jsi/jsi.h)
- [Hermes with React Native](https://reactnative.dev/docs/hermes)

## 4. Layer responsibilities

### 4.1 JS/TS Test API

The public test API provides:
- test registration and lifecycle;
- framework-specific render adapters;
- semantic queries and locators;
- user interaction;
- deterministic time/frame control;
- assertions and matchers;
- test isolation and cleanup;
- failure diagnostics.

No GPUI Rust types appear in this API.

### 4.2 Framework adapters

Each framework adapter only owns framework-specific lifecycle and flushing:

| Adapter | Mount / root API | Flush boundary | Dispose |
|---|---|---|---|
| Svelte 5 | \`mount(component, { target, renderer })\` | Svelte \`tick()\` plus Mutation flush | Svelte \`unmount()\` |
| Solid | universal renderer \`render(() => view, root)\` | Solid reactive work plus Mutation flush | renderer disposer |
| Vue 3 | custom \`createRenderer()\` and \`createApp()\` | \`nextTick()\` plus Mutation flush | app unmount |
| React | project-owned custom reconciler host config | React commit/act boundary plus Mutation flush | root unmount |

The adapters MUST NOT implement separate Finder, Matcher, event or assertion systems. Those belong to the shared Test Core.

The adapter's contract is approximately:

~~~ts
interface FrameworkAdapter<Component, Props> {
  mount(component: Component, props: Props, host: SceneRoot): MountedView;
  update(view: MountedView, props: Partial<Props>): Promise<void>;
  flush(): Promise<void>;
  unmount(view: MountedView): Promise<void>;
}

interface MountedView {
  dispose(): Promise<void>;
}
~~~

The exact generic types may differ between frameworks. The important invariant is that a completed adapter flush means all framework work and resulting Mutation batches visible to the test have been committed to the shared Scene.

Svelte's custom renderer explicitly supports components outside the DOM and accepts a project-provided renderer. Vue exposes a custom renderer API. Solid already provides a universal renderer. React supports custom renderers through a reconciler host config, although that API is experimental and should remain isolated inside the React adapter.

References:
- [Svelte custom renderers](https://svelte.dev/docs/svelte/custom-renderers)
- [Vue custom renderer](https://vuejs.org/api/custom-renderer.html)
- [React custom reconciler](https://github.com/react/react/blob/main/packages/react-reconciler/README.md)

### 4.3 Rust GPUI Test Host

The Rust host is intentionally small and internal. It owns:
- a GPUI test application and window;
- a GPUI view that renders the committed Scene using the same Scene-to-GPUI mapping as the application;
- bounds and frame information from GPUI layout;
- dispatch of test input through GPUI's own event path;
- callbacks from GPUI event handlers into the active Hermes runtime;
- optional GPUI headless rendering for image assertions;
- deterministic scheduler/time operations exposed to the JS Test API.

Use existing GPUI test support where possible:
- \`TestAppContext\`;
- \`VisualTestContext\`;
- \`TestWindow\`;
- \`TestDispatcher\`;
- \`TestPlatform\`;
- \`PlatformHeadlessRenderer\`.

These are host implementation details. The JS test author sees a \`tester\`, a \`screen\`, and a \`user\` API, not these Rust types.

Do not create a second GPUI layout engine or a test-only rendering implementation that differs from the application renderer. The test host must exercise the same Scene-to-GPUI mapping used by the real app.

## 5. Public JS/TS API

The public surface is inspired by WidgetTester and user-centric UI testing, but is specific to this project's non-DOM renderer.

### 5.1 Test definition

~~~ts
import { test, expect } from "@gpui/test";
import { render } from "@gpui/test/svelte";
import Counter from "./Counter.svelte";

test("counter increments", async ({ screen, user }) => {
  const view = await render(Counter);

  expect(screen.getByTestId("counter.value"))
    .toHaveTextContent("0");

  await user.click(
    screen.getByRole("button", { name: "Increment" })
  );

  expect(screen.getByTestId("counter.value"))
    .toHaveTextContent("1");

  await view.unmount();
});
~~~

The API above is illustrative. `screen`, `user`, `clock` and `tester` are test-scoped fixture values supplied to the callback. They must not be mutable module-level singletons; this keeps tests isolated and prevents concurrent tests from sharing state. The framework-specific `render` adapter binds to the active test scope.

### 5.2 Framework-specific render entry points

The shared API is framework-neutral; mounting is selected explicitly by the adapter.

~~~ts
// Svelte
import { render } from "@gpui/test/svelte";
const view = await render(Counter);

// Solid
import { render } from "@gpui/test/solid";
const view = await render(() => <Counter />);

// Vue
import { render } from "@gpui/test/vue";
const view = await render(Counter, { props: { title: "Hello" } });

// React
import { render } from "@gpui/test/react";
const view = await render(<Counter title="Hello" />);
~~~

The render syntax can remain natural to each framework. Querying, input, pump, assertions and result reporting must remain common.

### 5.3 Finder / screen

Provide semantic queries first, with test IDs as the explicit escape hatch:

~~~ts
screen.getByRole("button", { name: "Save" });
screen.queryByRole("checkbox", { name: "Remember me" });
screen.getAllByRole("listitem");
screen.findByText("Saved");
screen.getByText("Welcome");
screen.getByLabelText("Search");
screen.getByTestId("player.play");
~~~

Required query families:
- \`getByRole\`, \`queryByRole\`, \`findByRole\`;
- \`getByText\`, \`queryByText\`, \`findByText\`;
- \`getByLabelText\`;
- \`getByTestId\`;
- \`getAllBy...\` variants.

Query behavior:
- \`getBy...\` fails when no node matches or when a supposedly unique query matches multiple nodes;
- \`queryBy...\` returns null for no match but still fails for ambiguous matches;
- \`findBy...\` waits for a semantic revision/condition with a bounded deadline, not a fixed sleep;
- query results refer to a logical node in the current Scene revision and become stale after removal/replacement;
- no CSS selector, DOM node, React Fiber, Vue instance, or framework-private object is exposed.

Prefer role + accessible name, then visible text, then explicit test ID. Do not encourage tests to assert internal component names or private state.

### 5.4 Semantics normalization

The JS Scene currently stores tag name, attributes, text, children and listener-presence information. It does not yet provide a complete semantic query model.

Add one normalized test-semantic projection derived from the Scene:

~~~ts
interface TestSemantics {
  nodeId: number;          // current Scene node reference; not a durable public ID
  testId?: string;
  role?: string;
  name?: string;
  description?: string;
  text?: string;
  states: {
    enabled?: boolean;
    focused?: boolean;
    selected?: boolean;
    checked?: boolean;
    expanded?: boolean;
    busy?: boolean;
    visible?: boolean;
    value?: string | number | boolean | null;
  };
  children: TestSemantics[];
}
~~~

Rules:
- explicit role is preferred; otherwise use a small, documented mapping for known intrinsic tags such as button, textbox, checkbox, list and listitem;
- accessible name is derived from explicit accessibility label/name metadata or the control's visible text according to a documented precedence;
- common state is normalized from attributes and GPUI test-host state;
- hidden/disabled elements have explicit query behavior;
- duplicate test IDs and invalid role/name metadata produce useful diagnostics;
- framework-specific metadata remains in namespaced extensions and is not required for generic tests.

A dedicated \`data-testid\` / \`testId\` is preferred for controls whose user-facing semantics are insufficient. Existing \`id\` attributes can be supported as a migration fallback, but should not silently be conflated with accessible names.

This semantic projection is an in-process testing view. It may later feed GCP or other tooling, but the Test Framework must not require a separate GCP server, IPC transport, or external accessibility tree.

### 5.5 Matchers

Initial matchers:

~~~ts
expect(locator).toBePresent();
expect(locator).toBeVisible();
expect(locator).toBeEnabled();
expect(locator).toBeFocused();
expect(locator).toHaveRole("button");
expect(locator).toHaveAccessibleName("Save");
expect(locator).toHaveTextContent("Saved");
expect(locator).toHaveValue("query");
expect(locator).toHaveAttribute("aria-expanded", "true");
expect(locator).toHaveBounds({ x: 0, y: 0, width: 120, height: 40 });
expect(locator).toHaveCount(3);
~~~

Also provide generic value assertions and helpful structural diffs. Assertions must report:
- query used;
- match count;
- actual and expected values;
- current Scene revision;
- whether the node was stale, hidden or detached.

Do not expose framework-internal state as a default assertion surface. Developers should assert observable UI behavior, not how a component happens to store its state.

## 6. User interaction must go through GPUI

This is a critical difference from a test helper that invokes a framework listener directly.

### 6.1 User interaction path

The normal \`user\` API exercises the GPUI event path:

~~~text
user.click(locator)
       |
Resolve current Scene node and GPUI bounds
       |
Test Host sends pointer input to GPUI TestWindow
       |
GPUI hit testing / focus / capture / event dispatch
       |
GPUI node handler calls the Hermes event bridge
       |
Framework listener runs in Hermes
       |
State update and framework reconciliation
       |
Mutation batch reaches Rust Scene
       |
GPUI view is invalidated and updated
       |
Test API observes the postcondition
~~~

This gives the test real coverage of the integration between the JS framework renderer and GPUI's own hit-testing/event system, while remaining entirely in-process and independent of a real device or desktop window.

### 6.2 Event callback bridge

The current JS Scene keeps event callback closures in Hermes, while the Rust Scene mutation protocol records only whether an event listener exists. Rust must not attempt to serialize JavaScript closures into Scene nodes.

Instead:
- JavaScript retains callback ownership.
- Rust GPUI nodes retain stable current Scene node IDs.
- A GPUI input callback calls a narrow host function that dispatches to the corresponding live JS listener.
- The callback re-enters Hermes only when the runtime is not already being evaluated.
- Mutation batches emitted by that callback update the committed Rust Scene.
- Event source and event type are preserved for tracing.

This preserves the JS ownership model and lets GPUI perform the actual hit test.

### 6.3 Low-level event dispatch is separate

A direct event dispatch helper may exist for narrowly scoped framework tests, but it must be named and documented as a low-level event operation. It cannot be used as evidence that GPUI hit testing, focus or pointer routing works.

The default APIs should be user-like:

~~~ts
await user.click(locator);
await user.type(input, "hello");
await user.keyboard("{Enter}");
await user.tab();
await user.hover(locator);
await user.drag(source, target);
await user.scroll(container, { y: 240 });
~~~

The first implementation need only support click, keyboard, text entry and focus. Add drag, wheel/scroll and multi-pointer only after the basic event round-trip passes.

## 7. Pump, settle and deterministic time

The Test API must control the framework and GPUI lifecycle without real sleeps.

~~~ts
await tester.pump();
await tester.pump({ duration: 16 });
await tester.pumpAndSettle({ maxFrames: 100 });
await tester.advanceTime(500);
~~~

Define the operations precisely:

- \`pump()\`: flush bounded JS microtasks, run the selected framework adapter's flush boundary, apply emitted Mutation batches, update GPUI, and produce a committed observation.
- \`pump({ duration })\`: advance the test clock by the specified virtual duration, deliver due timers/animation callbacks, then run one pump cycle.
- \`pumpAndSettle()\`: repeat until no framework tasks, Mutation batches, GPUI invalidations or due test tasks remain.
- \`advanceTime()\`: advance the test clock without pretending that a real amount of wall-clock time elapsed.

\`pumpAndSettle\` MUST have a maximum frame/step budget and a timeout. Continuous animation or recurring timers must produce a clear "did not settle" result instead of hanging the test.

### 7.1 Framework-specific flush adapters

A universal \`Promise.resolve()\` is not a sufficient flush strategy.

- Svelte requires its \`tick()\` boundary.
- Vue requires its \`nextTick()\` boundary.
- Solid needs its queued reactive work and Mutation emission to complete.
- React needs a supported commit/act boundary and scheduler integration.

The adapter reports when framework work is flushed. The shared host then commits Mutation batches and advances GPUI. This is how one API can test multiple frameworks without assuming they share the same scheduler.

### 7.2 Clock and host globals

The test host supplies deterministic implementations for the time-related globals needed by the supported framework/runtime subset:
- \`Date.now()\` / test clock;
- \`setTimeout\` / \`clearTimeout\`;
- \`requestAnimationFrame\` / \`cancelAnimationFrame\`;
- microtask queue integration.

Do not fake timers by executing every timeout immediately. The current Node protocol test does this for a narrow smoke test; it is not a valid animation/timer model.

The host must integrate Hermes microtask draining with the GPUI \`TestDispatcher\` and use a bounded cooperative loop. The test API should see one coherent clock, not independent JS, Rust and GPUI clocks.

## 8. Test Host and Hermes execution model

### 8.1 Runtime composition

The first implementation should add a Rust host crate or equivalent internal host target that composes:
- pinned Hermes runtime and JSI Mutation callback;
- \`gpui-ui-mutation::Scene\`;
- GPUI \`TestAppContext\` / \`VisualTestContext\`;
- a generic Scene-to-GPUI view using the production mapping;
- an operation/event queue for asynchronous JS test requests;
- a structured result/artifact writer.

The host is not a public test language. It is the minimum native bridge required to execute JS tests against GPUI.

### 8.2 Cooperative operation loop

JS tests need asynchronous methods such as \`await user.click(...)\` and \`await tester.pump()\`, but GPUI must execute the corresponding Rust work outside an active Hermes evaluation.

Use a cooperative host-command model:

1. JS Test API submits a typed host operation and returns a pending Promise.
2. The Hermes evaluation yields to the host.
3. Rust drains the operation queue and performs GPUI input, scheduler, layout, or capture work.
4. Rust resolves the corresponding Promise on the Hermes-owning thread.
5. The host drains Hermes microtasks.
6. The next JS continuation executes.
7. The loop repeats until the test Promise settles or the deadline is reached.

Do not re-enter a mutably borrowed Hermes runtime or GPUI App. The event and operation bridge must enforce single-thread ownership and explicit re-entry boundaries.

A narrow set of host operations is sufficient:
- get current semantic/layout observation;
- submit pointer/keyboard/text input;
- pump framework/GPUI work;
- advance test time;
- capture supported GPUI render output;
- report diagnostics.

Never expose arbitrary Rust function calls or arbitrary host-language evaluation to test files.

### 8.3 Test isolation

Each test receives:
- a fresh Scene root;
- a fresh framework mount and disposal scope;
- reset event/listener state;
- a deterministic clock and random seed;
- a new GPUI test surface;
- isolated assertion and artifact state.

For the first implementation, prefer one isolated Hermes VM per test case if runtime startup cost is acceptable. If the runner later reuses a VM for performance, it must prove complete reset of globals, framework roots, timers, listeners, pending Promises and Scene node IDs. Do not trade isolation for premature throughput.

## 9. Layout and rendering assertions

### 9.1 Layout

The shared JS Scene is not itself the layout engine. GPUI computes layout.

The Scene-to-GPUI view should associate each current Scene node ID with a GPUI layout observation, using the same layout/Element pipeline as the application. Test Host exposes:
- bounds;
- visibility/clipping where known;
- focus;
- hit-test target;
- window logical size and scale;
- current frame/revision.

A node ID is a current runtime reference, not a durable test ID. It must be re-resolved after the Scene changes.

This allows:
- \`toHaveBounds\`;
- click center/edge testing;
- overlap and hit-test checks;
- resize/reflow checks;
- focus and keyboard routing tests.

### 9.2 Golden testing

Golden testing is a later layer, not a prerequisite for the first component test.

GPUI already defines a \`PlatformHeadlessRenderer\` interface capable of rendering a Scene to RGBA pixels, and \`TestPlatform\` has an optional headless-renderer factory. The normal \`TestAppContext::build()\` path currently creates a TestPlatform without a headless renderer. A test-host builder or GPUI test-support extension will be needed to inject a renderer.

Golden requirements:
- capture actual GPUI output, not a JS Scene serialization or a synthetic HTML representation;
- record image dimensions, scale factor, color format, renderer identity and relevant font configuration;
- compare like-for-like renderer/capture environments;
- report image diff plus the related semantic/layout snapshot;
- do not assume every GPU backend produces byte-identical pixels.

Start with layout and interaction assertions. Add actual renderer-backed Golden capture after the generic Scene host is proven.

## 10. CLI and build pipeline

The CLI is an orchestrator. It should not be the test engine.

The intended flow:

~~~text
gpui test
   |
Discover *.test.ts / *.test.tsx files
   |
Compile TS + framework components + adapter
   |
Bundle one test entry per framework/runtime group
   |
Compile bundle to Hermes bytecode
   |
Start the in-process Rust GPUI/Hermes test host
   |
Execute tests and collect structured results
   |
Write JSON report / traces / optional images
~~~

Suggested commands:

~~~bash
gpui test
gpui test --list
gpui test --filter counter
gpui test --framework svelte
gpui test --framework all
gpui test --seed 12345
gpui test --report json
gpui test --update-goldens
~~~

Node.js may use the existing esbuild and framework compilers to compile TS/TSX/Svelte sources. Hermes bytecode must be generated with a compiler compatible with the pinned embedded Hermes runtime.

Do not use Node's \`vm\` as the authoritative component-test runtime. Node may still run pure JS unit tests and build-time checks.

## 11. Current repository alignment

The design extends existing pieces:

| Existing code | Existing responsibility | Testing-framework reuse |
|---|---|---|
| \`shared/scene.js\` | JS-side nodes, hierarchy, attributes, listeners, snapshots and dispatch | Source of live framework tree and query metadata |
| \`renderers/svelte.js\` | Svelte custom renderer operations | Svelte adapter |
| \`renderers/solid.js\` | Solid universal renderer operations | Solid adapter |
| \`crates/ui-mutation\` | Typed Mutation decoding and transactional Rust Scene | Commit boundary between Hermes and GPUI |
| \`crates/hermes-gpui-spike\` | Embedded pinned Hermes, JSI callback, HBC execution and Scene snapshots | Hermes Test Runtime base |
| \`platforms/native/bench_view.rs\` | Existing live Hermes/Scene-to-GPUI native view | Reference for the Scene-to-GPUI host view |
| GPUI test support (pinned GPUI) | TestAppContext, VisualTestContext, TestWindow, TestDispatcher | Internal GPUI test surface |

### 11.1 Existing gaps that must be fixed

1. **Node tests are not Hermes tests.** \`tools/test-protocol.mjs\` executes generated bundles in Node \`vm\`, so it is useful for Scene/protocol smoke tests but cannot be the authoritative component-test runner.
2. **The Scene test selector is incomplete.** \`shared/scene.js\` has \`findById\` and \`snapshot\`, but no common role/name/testId query contract.
3. **Event dispatch is currently direct.** \`dispatchEvent()\` invokes listener callbacks on the JS Scene node. It does not, by itself, prove GPUI bounds, hit testing, focus or pointer routing.
4. **Rust Scene currently records listener presence, not closures.** Keep closures in Hermes and add an explicit GPUI-to-Hermes event callback path; never serialize callback closures.
5. **There is no general Scene-to-GPUI widget test view.** The current native benchmark view extracts a few hard-coded fields and builds a simplified GPUI tree. Widget tests need a generic mapping shared with the actual app path.
6. **Timers are not coherent yet.** Existing Node protocol tests use immediate timer/RAF shims, and the embedded Hermes bridge does not expose a complete test microtask/frame pump.
7. **Headless pixels are optional.** The current basic TestAppContext constructor does not inject a Headless Renderer.

These are implementation gaps, not reasons to add an external automation framework.

## 12. Test pyramid and responsibility

| Layer | Executes | Primary assertions |
|---|---|---|
| JS Unit | Pure JS in the normal JS test runner | Utilities, adapters, pure state logic |
| Framework Component | Framework in Hermes + shared Scene | mount, update, unmount, semantics, text, events |
| GPUI Widget | Hermes + Scene + GPUI Test Host | GPUI hit testing, focus, layout, resize, event round-trip |
| GPUI Golden | Hermes + Scene + GPUI headless renderer | Actual GPUI render output |
| Property / Stateful | Repeated JS operations in deterministic Hermes/GPUI host | State, tree, reconciliation and layout invariants |
| Platform Integration | Only where OS/GPU behavior is the subject | Native integration boundaries |

Do not run a full platform matrix for every component edit. The first four layers are the everyday developer feedback loop. Platform Integration is a targeted outer layer.

## 13. Initial delivery plan

Do not implement a universal feature set before proving the first vertical slice.

| Phase | Deliverable | Acceptance evidence |
|---|---|---|
| T0 | JS/TS DSL and test result contract | TS test file compiles and registers one named test |
| T1 | Svelte/Solid adapter contract | Both can mount, flush and unmount through the same Test Core |
| T2 | Hermes test host | Test bundle executes in the pinned embedded Hermes runtime, not Node VM |
| T3 | Scene queries and assertions | \`getByTestId\`, \`getByText\`, \`getByRole\`, text/count/state matchers work |
| T4 | GPUI Scene test view | Same Scene-to-GPUI mapping is used; GPUI layout bounds are observable |
| T5 | GPUI input round-trip | A TS \`user.click()\` travels through TestWindow/GPUI hit testing, calls the JS listener in Hermes, updates the component, and satisfies an assertion |
| T6 | Pump and deterministic clock | Svelte tick / Solid flush / Hermes microtasks / GPUI dispatcher can settle without fixed sleeps |
| T7 | Vue and React adapters | Same public Test API and conformance suite |
| T8 | Headless Golden and property testing | Actual GPUI image output and reproducible operation-sequence failures |

### First vertical slice

Implement one Svelte counter component test using the existing project pipeline:

1. TS test imports the existing Svelte Counter component and the project Svelte adapter.
2. The build step bundles the test and compiles it to bytecode for the pinned Hermes version.
3. The Rust host creates an isolated GPUI test surface and embedded Hermes runtime.
4. The Svelte component mounts into the existing shared Scene renderer.
5. Test API finds the counter and increment button by semantics/test ID.
6. \`user.click()\` injects a pointer event through the GPUI test window and GPUI hit testing.
7. The GPUI node event callback calls the live Hermes listener.
8. Svelte updates, Mutation batches commit, and GPUI redraws.
9. The JS test asserts the updated text.
10. The host emits a structured pass/fail result.

Repeat the same test with Solid after the Svelte vertical slice works. That proves the shared API is genuinely framework-independent.

## 14. Acceptance criteria

The first release is acceptable when:
1. UI test cases are authored entirely in JS/TS.
2. The authoritative component-test path executes the tested framework and test code in the pinned Hermes runtime.
3. The app does not need to start in a real OS window, browser automation session, emulator or device.
4. The component mounts through the same framework renderer and Scene protocol used by the application.
5. Semantic queries and matchers do not depend on DOM APIs.
6. \`user.click()\` uses GPUI TestWindow and GPUI hit testing rather than directly calling a framework handler.
7. GPUI input callbacks can safely reach the active Hermes runtime without re-entrant mutable borrows.
8. Pump/settle and virtual time use a controlled scheduler and bounded work loop.
9. Tests are isolated and can be replayed by test name and seed.
10. The same public test API works for Svelte and Solid; Vue/React can be added through adapters.
11. No third-party GUI automation framework is a runtime dependency.
12. The CLI only builds, selects and reports tests; it does not implement another UI testing model.

## 15. Explicit non-goals

Do not build in this project phase:
- a remote GUI Probe server;
- a per-platform UI Driver architecture;
- a browser automation layer;
- a DOM implementation;
- a second scene or layout engine;
- a Rust macro as the primary test authoring API;
- a general autonomous Agent;
- a broad snapshot/record/replay service before the counter vertical slice passes;
- Golden tests before the actual GPUI Scene mapping can be captured.

## 16. Research references

- [Flutter WidgetTester](https://api.flutter.dev/flutter/flutter_test/WidgetTester-class.html)
- [Flutter widget testing introduction](https://docs.flutter.dev/cookbook/testing/widget/introduction)
- [Testing Library guiding principles](https://testing-library.com/docs/dom-testing-library/intro/)
- [Svelte custom renderers](https://svelte.dev/docs/svelte/custom-renderers)
- [Vue custom renderer API](https://vuejs.org/api/custom-renderer.html)
- [React custom reconciler](https://github.com/react/react/blob/main/packages/react-reconciler/README.md)
- [Hermes](https://github.com/facebook/hermes)
- [JSI Runtime microtask API](https://github.com/facebook/react-native/blob/main/packages/react-native/ReactCommon/jsi/jsi/jsi.h)
- [GPUI test context, pinned v1.30.2](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui/src/app/test_context.rs)
- [GPUI TestDispatcher, pinned v1.30.2](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui/src/platform/test/dispatcher.rs)
- [GPUI Headless Renderer interface, pinned v1.30.2](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui/src/platform.rs)
