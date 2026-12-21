# TV Platform Support Plan — Android TV and Apple TV

- **Status:** Frozen post-P9 candidate plan; pre-implementation (Design System P2 + `contract.rs` defines minimal `FocusScope`/`Focusable`/`Tab`/`Esc` first and reserves extensible directional-focus slots without implementing D-pad or TV targets yet)
- **Date:** 2026-12-05
- **Scope:** Android TV / Google TV and Apple TV (tvOS)
- **Parent roadmap:** [Agent-Native GPUI Framework Runtime Implementation Plan](../specs/dev-runtime-control-plane.md)
- **Related platform baseline:** [Android GPUI Porting](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md), [Architecture Decision](../archive/ARCHITECTURE_DECISION.md)
- **Product intake:** [Feature Inbox](../product/feature-inbox.md)

## 1. Goal and boundary

Extend the GPUI + Hermes runtime to support television-class devices without creating a second UI engine or a second JavaScript runtime.

The intended targets are:

1. **Android TV / Google TV** — an Android TV application target, using the Android host and renderer path.
2. **Apple TV / tvOS** — a distinct tvOS application target, reusing eligible UIKit, Metal, text and GPUI infrastructure from the iOS path while adding tvOS-specific platform behavior.

The shared application path remains:

**SolidJS → Hermes → typed Mutation → Scene → Cavetto GPUI Host Renderer → platform backend.**

The TV work is primarily an input, focus, application-shell, layout-profile and packaging extension. It is not a request to scale the phone UI to a larger resolution.

### Explicit non-goals

- This plan does not claim that Android TV or tvOS is currently supported.
- It does not change the existing six-platform benchmark or package acceptance baseline.
- It does not renumber or silently expand P0–P9. TV is a post-P9 platform expansion candidate.
- It does not introduce a second rendering engine, framework runtime, Scene graph or TV-only JavaScript framework.
- It does not revive or extend the legacy Android gpui-pre 0.3.6 fork as a production backend.
- It does not define a lowest-common-denominator public JS/TS API for remote controls. Native input semantics remain platform-specific at the Host boundary.

## 2. Current repository baseline and constraints

### 2.1 Shared runtime and Host

The architecture already intends to keep the framework runtime, Mutation/Scene model and Cavetto GPUI Host Renderer shared across targets. The P1 Host plan includes persistent NodeHostState and GPUI FocusHandle state, which provide a likely starting point for focus retention and restoration.

However, the current plan does not yet define a complete remote-first focus contract, directional navigation rules, TV interaction states or TV-specific acceptance evidence. Those are prerequisites, not assumed existing capabilities.

Relevant project references:

- [Framework Host Contract](../specs/scene-and-host.md)
- [GUI Testing and Debugging Iteration Plan](../specs/devtools-and-ci-runbook.md)
- [Master P0–P9 Plan](../specs/dev-runtime-control-plane.md)

### 2.2 Android

The current project documentation records Android as a bounded community-backend path, with the long-term production direction being an official-shaped gpui_android backend on Zed v1.30.2 after the required convergence and hardware QA.

The inspected gpui-mobile snapshot already receives Android key events and includes D-pad key codes (up, down, left, right and center) in its keyboard mapping. This is useful input plumbing, but it does not provide a TV application by itself. In particular, event delivery is not equivalent to directional focus navigation, TV launcher discoverability or remote-only usability.

The inspected example manifest is a phone-oriented NativeActivity example; it does not yet declare the Android TV Leanback launcher experience or provide the required TV banner resources.

**Production constraint:** TV productization must follow the project's official gpui_android-on-Zed-v1.30.2 direction. The legacy backend may be used only for a bounded input feasibility probe if that avoids adding production dependencies to it.

Relevant source references:

- [Android GPUI Porting decision](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md)
- [gpui-mobile Android keyboard mapping at the pinned evaluation snapshot](https://github.com/itsbalamurali/gpui-mobile/blob/5fd54f455426/src/android/keyboard.rs)
- [gpui-mobile Android input delivery at the pinned evaluation snapshot](https://github.com/itsbalamurali/gpui-mobile/blob/5fd54f455426/src/android/window.rs)
- [gpui-mobile example manifest at the pinned evaluation snapshot](https://github.com/itsbalamurali/gpui-mobile/blob/5fd54f455426/example/android/gradle/app/src/main/AndroidManifest.xml)

### 2.3 Apple TV / tvOS

The current GPUI iOS backend uses UIKit and Metal, so there is a meaningful reuse path. It is not a drop-in tvOS backend:

- The current platform dispatch selects gpui_ios for target_os = ios; it has no tvOS dispatch branch.
- The iOS window implementation hosts GPUI drawing through a Metal-backed UIView. GPUI controls are drawn inside that surface rather than represented as individual UIKit focusable controls.
- The existing iOS event path is primarily touch-oriented and does not define Siri Remote navigation or tvOS Focus Engine integration.
- The tvOS SDK, framework availability, application lifecycle, text entry and distribution constraints still require an explicit target audit.

Rust publishes Apple tvOS targets, including ARM64 device and ARM64 simulator targets, but these targets require the corresponding Xcode tvOS SDK. Rust target availability proves only that a compile target exists; it does not prove that the GPUI backend, native dependencies or app can be built and run successfully.

**Primary Apple TV risk:** UIKit's Focus Engine navigates native focus environments. A single GPUI Metal view does not automatically expose every Scene control as an individual focusable UIKit element. A proof must determine whether to use native focus proxies, a custom focus environment, or a GPUI-managed focus path driven by native remote input. Do not select one before validating it on tvOS.

Relevant source references:

- [Zed GPUI iOS window implementation](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui_ios/src/ios/window.rs)
- [Zed GPUI iOS input event implementation](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui_ios/src/ios/events.rs)
- [Zed GPUI platform dispatch](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui_platform/src/gpui_platform.rs)
- [Rust Apple tvOS target support](https://doc.rust-lang.org/rustc/platform-support/apple-tvos.html)
- [Apple: About focus interactions for Apple TV](https://developer.apple.com/documentation/uikit/about-focus-interactions-for-apple-tv)

## 3. Architectural direction

The [Shell and Skin proposal](APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md) assigns home layout and navigation choices to the selected App. Remote input, focus dispatch, packaging and device verification remain platform work. A TV-style Skin alone does not change this plan’s status.

### 3.1 Shared focus model in the GPUI Host

Directional focus is a Host/UI interaction concern, not a second renderer and not an OS capability API.

The proposed Host model should cover:

- Whether a rendered node is focusable, disabled, or excluded from directional traversal.
- The currently focused Scene node and its stable identity across Scene revisions.
- Focus scopes for pages, dialogs, menus, tabs, lists and overlays.
- Focus movement in four directions, activation, cancellation/back and optional secondary/menu actions.
- Explicit next-focus relationships for irregular layouts, with geometry-based navigation considered as a fallback for regular layouts.
- Focus restoration after insertion/removal, list virtualization, overlay close, navigation and app resume.
- Scrolling a target into view before or while it receives focus.
- Distinct focused, pressed, disabled and focus-visible presentation states.
- A11y focus and system accessibility behavior, which must not be assumed identical to GPUI visual focus.

The exact navigation algorithm and contract remain a TV0/TV1 design decision. Avoid building a global focus framework before the minimum vertical slice proves which semantics are required.

### 3.2 Native adapters preserve platform differences

The shared Host owns Scene-node focus state and focus presentation. Each native platform adapter owns its own input source, event details, lifecycle and system integration.

- Android TV should preserve Android KeyEvent / NDK details such as D-pad direction, center/enter, back, repeat and long-press behavior.
- tvOS should preserve the native focus and remote interaction model, including Siri Remote navigation, selection and back/menu behavior where supported by the target OS.
- Game controllers and attached keyboards can be added as input sources without redefining the shared focus state.

Do not pretend that Android D-pad events and tvOS Focus Engine callbacks are identical. The adapter may deliver the Host actions needed by GPUI, but platform-specific event information must remain available when behavior depends on it.

No new application-facing general-purpose JS/TS remote-control API is proposed here.

### 3.3 TV UI profile

TV layout is an application presentation mode, not merely a high-resolution phone layout.

The profile should provide:

- Landscape-first composition with responsive handling of actual viewport dimensions and aspect ratios.
- Readable type, larger interaction targets, deliberate spacing and high-contrast focused states for viewing from a distance.
- Safe margins for display overscan and device-specific visible areas.
- Focus-first navigation with no touchscreen-only action path.
- Appropriate on-screen text entry and search behavior.
- Layouts suited to remote navigation, including predictable grid/list traversal and visible focus restoration.

Do not hard-code a single resolution or assume every TV is exactly 1920×1080. The UI must respond to the real logical viewport and display scale.

## 4. Platform workstreams

### TV0 — Feasibility and dependency audit

**Purpose:** Eliminate platform/toolchain blockers before implementation.

**Work:**

- Verify current Xcode installation provides AppleTVOS and AppleTVSimulator SDKs and identify supported Rust target triples for device and simulator.
- Compile minimal Rust + UIKit/Metal host-shell probes for tvOS; record unsupported symbols, framework availability, linker requirements and deployment target.
- Audit gpui_ios dependencies and source for APIs unavailable on tvOS. Identify which code can be shared and which requires conditional compilation or a distinct adapter.
- Prototype delivery of Siri Remote navigation to the GPUI host surface and test the Focus Engine integration options.
- Verify Android TV emulator/device images and the official gpui_android P9 dependency path.
- Audit current Android permissions and feature declarations that may accidentally imply touchscreen, camera, microphone or other unavailable TV hardware is required.
- Confirm whether one Android application/package can serve both handheld and TV layouts or whether store/product constraints require a separate application variant.

**Deliverable:** A source-backed feasibility report with compile/run proof, API availability table, blockers and a go/no-go decision for each platform.

**Gate:** Do not start production platform work until both the platform SDK/toolchain and the native input/focus integration paths have a reproducible proof.

### TV1 — Freeze the TV focus and input contract

**Purpose:** Define the minimum shared Host behavior required by remote-only applications.

**Work:**

- Add focusability and focus-state semantics to the Host Contract.
- Define focus scopes, directional navigation, activation, back/cancel and focus restoration.
- Decide explicit directional links versus geometry fallback and document conflict resolution.
- Define focus behavior for virtualized lists, nested scroll containers, overlays and dialogs.
- Define the boundary between GPUI visual focus and OS accessibility focus.
- Add deterministic unit tests for navigation decisions and Scene mutation/lifecycle cases.

**Deliverable:** A versioned Host focus/input contract and a minimal reusable focus-navigation implementation.

**Gate:** A framework-neutral test Scene can be navigated and activated entirely by directional input, including list updates and overlay transitions, without relying on pointer input.

### TV2 — Android TV target

**Purpose:** Turn the Android runtime path into a TV-launchable and remote-operable application.

**Work:**

- Implement against the official gpui_android backend on Zed v1.30.2 after the P9 backend convergence gate.
- Preserve D-pad, center/enter, back, key repeat and long-press details through the Android host input path.
- Add the Android TV manifest declarations: android.software.leanback (required=false when the same app also targets handheld Android), android.hardware.touchscreen (required=false), a CATEGORY_LEANBACK_LAUNCHER intent filter, and android:banner resources. Add localized banner/icon assets and TV-specific resource/configuration handling.
- If one package supports both mobile and TV, declare Leanback support as optional and touchscreen as not required; avoid making phone installation unavailable.
- Review manifest permissions and implied hardware requirements so camera, microphone and other phone-only features do not exclude TV devices.
- Use the shared Host focus model; do not implement a parallel Android-only focus graph.
- Provide a TV layout profile and verify cold launch, resume, app switching and remote text entry.

**Deliverable:** A Release Android TV APK/AAB that is discoverable from the TV launcher and usable without touch.

**Gate:** On an Android TV emulator and at least one physical Android TV / Google TV device, complete the required app flows using only a remote. Emulator success alone is not evidence of full device support.

Official Android references:

- [Create and run a TV app](https://developer.android.com/training/tv/get-started/create)
- [Handle TV hardware and optional hardware features](https://developer.android.com/training/tv/get-started/hardware)

### TV3 — Apple TV / tvOS target

**Purpose:** Reuse the Apple rendering foundation while implementing the distinct tvOS host and focus behavior.

**Work:**

- Add explicit tvOS target dispatch and platform identity; do not silently report tvOS as iOS.
- Reuse the iOS UIKit/Metal implementation only where tvOS SDK and runtime availability are confirmed.
- Separate tvOS-specific application lifecycle, window/surface initialization, input, text-entry and capability behavior from iOS-only behavior.
- Prototype native focus integration for GPUI-drawn controls. First test native focus-proxy UIViews mapped to Scene nodes, with UIKit focus updates synchronized back into the GPUI Host. Test a custom focus environment only if proxy mapping proves unsuitable; do not assume the app can programmatically drive UIKit's directional Focus Engine.
- Handle Siri Remote directional navigation, selection, back/menu and touch-surface gestures only where available in the supported tvOS versions.
- Validate on-screen keyboard/search entry, focus restoration, app suspension/resumption and controller attachment/disconnection.
- Produce a tvOS application bundle with the correct SDK, signing and provisioning configuration.

**Deliverable:** A tvOS simulator application and a device-buildable Apple TV application using the shared GPUI/Hermes/Scene runtime.

**Gate:** The app is navigable and operable with Siri Remote alone on a tvOS simulator and physical Apple TV. The native focus behavior must not lose or desynchronize GPUI's focused Scene node.

Official Apple references:

- [About focus interactions for Apple TV](https://developer.apple.com/documentation/uikit/about-focus-interactions-for-apple-tv)
- [Adding user-focusable elements to a tvOS app](https://developer.apple.com/documentation/uikit/adding-user-focusable-elements-to-a-tvos-app)

### TV4 — Matrix, packaging and support promotion

**Purpose:** Make TV support independently measurable and prevent it being confused with phone support.

**Work:**

- Add explicit Android TV and tvOS target/profile identifiers only after TV0–TV3 acceptance criteria and target metadata are stable.
- Keep Android handheld and Android TV evidence distinguishable even if they share an APK/AAB or Rust target triple.
- Keep tvOS device and simulator build/run evidence separate.
- Verify Release profile, package metadata, architecture, signatures and required assets.
- Run the same Solid primary-framework vertical slice and the required Host/remote interaction tests on each target.
- Keep T4 physical display/presentation metrics null unless the actual hardware measurement source is available.

**Deliverable:** TV-specific package records, remote-control E2E evidence, device compatibility report and an updated support matrix.

**Gate:** Promote a target to supported only after build, package, runtime, remote-only interaction, lifecycle and physical-device evidence all pass. A successful compile or simulator launch is not sufficient.

## 5. Acceptance checklist

A TV target is not considered supported until all applicable checks pass:

- [ ] Release package builds with the target SDK and correct architecture.
- [ ] App is discoverable and launchable through the platform's TV application surface.
- [ ] No touchscreen, mouse or keyboard is required for the primary user journey.
- [ ] Directional navigation is deterministic and focus is always visible.
- [ ] Activation, back/cancel, dialogs, menus and overlays behave correctly.
- [ ] Focus survives list virtualization, Scene mutation, view transitions and resume.
- [ ] Text input and search work through the platform's TV text-entry mechanism.
- [ ] App lifecycle and native surface recreation do not leave stale focus or input state.
- [ ] Primary flows pass on a physical TV device.
- [ ] Package and runtime evidence identify the exact commit, target, device class and build profile.

The existing G1–G5 benchmark gates remain separate. TV interaction acceptance must not be inferred from benchmark replay results.

## 6. Execution order and dependencies

Recommended order:

1. **TV0:** SDK, API, backend and focus feasibility audit.
2. **TV1:** shared GPUI Host focus/input contract and deterministic tests.
3. **TV2:** Android TV prototype and production target after P9 Android backend convergence.
4. **TV3:** tvOS prototype and Apple TV integration, gated by the Focus Engine proof.
5. **TV4:** target-specific packaging, physical-device acceptance and support promotion.

Dependencies:

- P1 Host Renderer and its persistent NodeHostState.
- P2 real GPUI host input/event bridge.
- P9 Android backend convergence to Zed v1.30.2 before production Android TV integration.
- UI Kit controls exposing consistent focusable and focused states.
- TV0 toolchain and device availability for each platform.

Android TV should be the first production target because the inspected Android backend already has a basic D-pad key-event path. Apple TV remains feasible, but its native Focus Engine integration is the larger architectural uncertainty.

## 7. Current decision record

| Item | Decision |
|---|---|
| Shared Solid/Hermes/Mutation/Scene runtime | Reuse |
| Shared Cavetto GPUI Host Renderer | Reuse |
| Focus state and directional navigation | Host-level shared behavior; contract still to be designed |
| Android TV native input | Android-specific adapter; preserve D-pad and KeyEvent details |
| Android TV production backend | Wait for official-shaped gpui_android on Zed v1.30.2 |
| tvOS rendering | Reuse eligible UIKit/Metal code after SDK/API audit |
| tvOS focus | Proof required; do not assume the single Metal surface is automatically traversable by UIKit Focus Engine |
| Public JS/TS TV API | Not proposed |
| Current six-platform matrix | Unchanged |
| Product support status | Not supported yet; candidate plan only |

## 8. Evidence and reference sources

- Project baseline: [ARCHITECTURE_DECISION.md](../archive/ARCHITECTURE_DECISION.md)
- Android backend boundary: [ANDROID_GPUI_PORTING.md](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md)
- Current support matrix: [tools/matrix_spec.json](../../tools/matrix_spec.json)
- Android TV app requirements: [Android Developers — Create and run a TV app](https://developer.android.com/training/tv/get-started/create)
- Android TV hardware requirements: [Android Developers — Handle TV hardware](https://developer.android.com/training/tv/get-started/hardware)
- tvOS focus model: [Apple Developer — About focus interactions for Apple TV](https://developer.apple.com/documentation/uikit/about-focus-interactions-for-apple-tv)
- tvOS focusable elements: [Apple Developer — Adding user-focusable elements to a tvOS app](https://developer.apple.com/documentation/uikit/adding-user-focusable-elements-to-a-tvos-app)
- Rust Apple tvOS targets and SDK requirements: [The Rustc Book — Apple tvOS targets](https://doc.rust-lang.org/rustc/platform-support/apple-tvos.html)
