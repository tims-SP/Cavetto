# Cavetto application shell and Skin

**Status** — Design proposal under [DOM-ECO](../product/domains/application-ecosystem.md). The examples and acceptance cases below describe intended behavior. No Shell API, multi-application isolation guarantee or device support is claimed.

A Skin is a Cavetto Application eligible to serve as the user's home interface. The user can replace whole pages, navigation, launch behavior, widget layout and input conventions. A TV home screen might open a focused row of media cards. A desktop might restore a workspace with several panels. Both can use the same installed music application.

## 1. Application role and product boundary

Use the [application identity, package and Feature contracts](APPLICATION_ECOSYSTEM_ARCHITECTURE.md). An application may declare a shell entry alongside ordinary entries. Declaration makes it a candidate. Only a user selection recorded by the Runtime activates the role. Installing, updating or previewing a candidate cannot select it. Start with one selected home per local user and device. Keep per-display selection optional until a multi-display use case requires it.

| Owner | Responsibility |
|---|---|
| Runtime and Host | Resolve installed identities and compatible entries, persist selection, route Home, manage application instances and windows, enforce admission, render roots, dispatch input and provide trusted recovery and consent |
| Active Skin | Organize the visible application list, search, pages, navigation, transitions, shortcuts, settings presentation and placement of embedded views |
| Provider App | Publish stable entries, own private UI, state, validation, tasks and business decisions, declare public inputs, events and results |

The official home uses the same public App APIs as other Skins. It should exercise discovery, launch, return and composition without a privileged private UI path. Discovery returns only entries visible to the caller. Launch requests identify a published target and declared input. The Runtime resolves and activates the target under its own identity. Returning Home restores the selected Skin and its last valid focus. Changing home does not replace the platform shell outside Cavetto.

## 2. Selection and recovery

1. Resolve the candidate and check entry compatibility with the current Host and available input methods. Explain incompatibility and keep the existing selection when activation is impossible.
2. Start the candidate provisionally. Keep the previous selection recoverable until the candidate presents its first usable frame and responds to an input probe. Discard stale activation results after another switch.
3. Commit the selection only after successful activation. Detach the old shell roots, release their captures and subscriptions, and retain each Skin's own configuration. Other Apps and ongoing provider Tasks follow their own lifetime rules.
4. If startup fails, the selected package disappears or repeated failures create a restart loop, restore a known working selection or the bundled default. Provide a Host-owned path to disable a broken Skin and reset selection even if its UI never runs. If the default also fails, keep a minimal recovery view available.

Consent and recovery have trusted Host entry points outside the replaceable Scene. Validate access with the target device's actual controls. A timeout on a blocked UI thread cannot establish recovery. Test a non-returning handler separately from an ordinary startup exception.

## 3. Three ways to compose a page

Use [provider-owned Surfaces and Components](APPLICATION_ECOSYSTEM_ARCHITECTURE.md#7-provider-owned-surfaces-and-components). A widget is a user-facing name for a suitable exported entry. It needs no separate registry, runtime or package type.

| User goal | Provider publishes | Skin controls |
|---|---|---|
| Pin a working player | A panel or inline Surface with its own controls | Placement, available bounds, surrounding layout and allowed presentation options |
| Rearrange the player for a narrow screen | Independently embeddable cover, progress and control Components | Composition order, size and navigation between units |
| Draw a custom dashboard | A permitted track projection, change subscription and playback Operation | Custom UI, animation and invocation through the Application API Broker |

Mix these approaches on one page. A provider can offer only the first. Embedding gives no access to private nodes, callbacks or application stores. Exporting a Component need not expose its raw data. An application can use private handlers for its own buttons without publishing them as Actions.

For each placement, resolve provider, public entry, compatible contract version, presentation mode, size constraints and declared configuration. Persist a stable placement identity and allowed configuration in the Skin. Recreate live instances on restore. Never persist live handles or grants in a layout. If the entry is missing, incompatible, denied or too large, offer a supported variant, open the provider, or show a removable placeholder. Keep unrelated placements working.

## 4. Authority follows the caller

Reuse the [Host permission engine](../specs/capability-and-platform.md) and [application authorization rules](APPLICATION_ECOSYSTEM_ARCHITECTURE.md#112-application-permissions). Role assignment, mount admission and direct business access have different effects. No Skin-specific permission engine is needed.

| Event | Decision and execution |
|---|---|
| User adds the music panel | Runtime checks provider visibility, embedding policy, context and declared inputs. The explicit add gesture can satisfy ordinary placement consent. No duplicate playback or library grant goes to the Skin. |
| User presses Play inside the panel | Host routes the real input to the owning instance. The provider checks its business rules and uses its own Host grants. A sensitive operation may still require provider confirmation. |
| Skin draws its own Play button or subscribes to track changes | Broker checks the Skin as caller against the provider's published Operation or projection. Apply its scope, consent, expiry and revocation policy. Mounting alone supplies none of these rights. |
| Skin reads a file, uses location or makes a network request itself | Apply ordinary App capabilities to the Skin's identity, including applicable OS checks. |
| Skin removes a panel | Invalidate that mount and its event delivery. Independent grants and provider-owned Tasks retain their own lifetimes. |

Derive the caller from the Runtime context. A caller-supplied identifier, synthetic input or reference to a placement cannot impersonate the provider or establish user intent. Validate declared outputs as well as inputs. Keep private view contents out of Skin inspection, snapshots and event streams. Authorized debugger inspection remains a separate path.

The permission implementation at main revision caa65ac stores grants by capability within an engine. The development Host opens a grants file within its data directory. Before sharing an engine or directory between Apps, demonstrate subject isolation using separate stores or subject-aware keys. Bind prompts, outstanding handles, audit events and revocation to the correct owner and live generation. Reject stale replies. Never silently assign an ambiguous legacy grant to all Apps.

## 5. Root composition and lifetime

An installed App, a running App instance, an embedded Surface instance, a window and a background Task have independent lifetimes. Two placements from one provider can share business state while retaining distinct focus, scroll and view state. A placement does not imply a new process, VM, window or offscreen texture.

- Start by testing independent Scene roots with local node IDs and per-root Host state. Across roots, route by live Surface instance and local node, with generation validation on asynchronous work. The Host owns the mapping to provider instance and window.
- The Skin supplies bounds and presentation. The Host applies clipping, transforms, hit testing and stacking consistently. A pointer captured inside a root stays with its owner until release or cancellation. Removing the root cancels capture and restores focus to a valid neighbor or the surrounding shell.
- Let the provider navigate within its root. At a boundary, return unhandled navigation to the enclosing focus scope. Honor modal focus and Back before leaving the page. Avoid exposing raw provider input to the Skin.
- Commit changes independently. Measure whether updating one root rebuilds unrelated roots. Prefer direct subtree composition where supported. Use offscreen passes when required by effects or backend constraints.
- On hide, reduce work according to visibility and provider needs. A retained snapshot is optional and must respect current access. On detach, release view resources, listeners and placement leases. Discard late updates. On provider failure, isolate the affected placement and allow retry.

Keep the contract independent of the JS engine and UI backend. Test the current implementation against [Host state](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/host_state.rs) and [Scene rendering](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-host-renderer/src/renderer.rs). Logical ownership alone does not sandbox hostile code. Validate isolation, resource limits and recovery before claiming support for untrusted executable packages.

## 6. Device adaptation and authoring

Consume the [platform environment](../specs/capability-and-platform.md) for dimensions, safe areas, display changes, input and supported features. The Host normalizes available input and enforces platform restrictions. The Skin chooses density, page hierarchy, navigation relationships and alternatives for missing features. A desktop can use a pointer, a TV can use focus and Back, and a motorcycle display can use a simplified layout with hardware controls. A layout preview does not verify TV packaging, remote support or suitability for use while driving.

A Skin may offer drag-and-drop editing, configuration, source customization or an optional Composition Blueprint. A separate editor can itself be an App. Cavetto need not ship a universal Skin Studio or require a common editable layout format. Agents can use normal App development, preview, inspection and regression tools. Generated code has the same production authority as other App code. Previewing a layout does not transfer developer privileges or change the active home.

## 7. Delivery and acceptance

Use first-party Apps for the initial experiment. Exercise the composition risk early with fixed installed entries, without waiting for a distribution service or the full Model system. This narrow experiment does not establish the broader ecosystem milestones.

| Step | Observable acceptance |
|---|---|
| P0 — Ownership and composition | Mount two providers with overlapping local node IDs and a second placement from one provider. Verify correct input after transforms, capture cancellation on removal, focus restoration, independent commits and rejection of late events after remount. Grant file access to only one App, restart, revoke and verify the others never inherit it. |
| P1 — Replaceable home | Switch between two Apps, launch a third, return Home and restart. Inject failed activation, removal and a hung handler. Verify recovery without relying on the failed Skin. |
| P2 — Published widgets | Discover and configure a recent-files panel and RSS list. Resize, hide, duplicate and remove placements. Keep provider work alive where required. Test missing versions and failed providers. |
| P3 — Custom rendering | Permit the provider panel to work while denying direct data access. Then authorize only a summary projection and one Operation. Revoke access during a subscription and verify delivery stops. |
| P4 — Device interaction | Complete launch, focus entry, navigation, Back, switching and recovery without a pointer. Track [TV validation](TV_PLATFORM_SUPPORT_PLAN.md) separately. |
| P5 — Authoring and distribution | Edit and preview a Skin, reject an incompatible update, restore the previous version and verify that imported layouts carry no grants. Report untrusted-code isolation separately. |

For cost decisions compare one panel with twenty placements from eight Apps, including repeated, hidden and actively updating views. Record running instances, memory, frame times, commit counts, input latency and resource release after removal. Use measured costs to decide on suspension or caching. Keep simulation, real Host input and physical-device results distinct.
