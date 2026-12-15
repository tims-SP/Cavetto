# Remote Debugging for Agent-Controlled GPUI Runtime

> Implementation ordering is consolidated in [DEVTOOLS_IMPLEMENTATION_PLAN.md](DEVTOOLS_IMPLEMENTATION_PLAN.md). Local phase tables describe subsystem prerequisites and acceptance, not an independent active schedule. Current status belongs to the product catalog.

- **Status:** Accepted remote debugging contract; current implementation and verification are tracked by the Product Catalog (FTR-DEV-005, FTR-IFC-003). Existing RD0–RD5 gates are specialized references under R1–R7.
- **Version:** 0.1
- **Parent architecture:** [Agent-Native GPUI Runtime](./DEVTOOLS_ARCHITECTURE.md)
- **Development Runtime:** [Design](./DEV_RUNTIME_DESIGN.md)
- **Iteration workflow:** [Testing and Debugging Guide](./ITERATIVE_TESTING_AND_DEBUGGING.md)
- **Hermes feasibility gate:** [D0 feasibility](./D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md) · [D0 execution plan](./D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)

## 1. Goal

Allow an external Agent to debug a live GPUI application running on another process or machine, through the same project-owned Development Runtime used for local debugging.

The Agent must be able to:

- discover and attach to an explicitly selected application session;
- inspect runtime capabilities, build identity and debug readiness;
- request a pause and know whether it is pending or actually paused;
- inspect the call stack, active frame, lexical scopes, locals and captured closure values;
- set/remove supported breakpoints and step into, over, out or continue;
- correlate debugger stops with logs, runtime events, Scene revisions, GPUI frames and application state;
- detach, reconnect and recover a session without reusing stale VM references.

The product is remote **application debugging**, not remote desktop streaming, remote shell access or a generic process-memory tool. The same UI, state and debugging operations must work locally and remotely. Only the transport changes.

## 2. Current state and missing capability

The current repository already defines:

- one Rust-owned Development Runtime;
- CLI, MCP and Test SDK as adapters over one versioned operation protocol;
- a native loopback-only authenticated control endpoint;
- a thread-affine Hermes Runtime;
- a pinned Hermes build whose source exposes native `DebuggerAPI` and `AsyncDebuggerAPI`;
- a D0 experiment for deterministic pause, frame/scope inspection and immutable C++ snapshot capture.

The current D0 plan proves a synchronous source `debugger;` pause and resumes execution from the observer. It deliberately does not keep a VM suspended for an external controller. It therefore proves scope-inspection feasibility, **not an interactive or remote debugger**.

The pinned Hermes source audit confirms that `AsyncDebuggerAPI` supports thread-safe interrupt posting through `triggerInterrupt_TS`, while pause callbacks and methods such as `resumeFromPaused` / `evalWhilePaused` run on the Hermes runtime thread. DebuggerAPI exposes pause, step and resume primitives. These capabilities still require an executable integration test against the exact debugger-enabled lean archive and paired HBC compiler.

## 3. Architecture

Use MCP itself as the remote Agent transport. The Agent connects to a target-side MCP Server over **Streamable HTTP**. That server runs on the same machine as the GPUI application (either in the app process or as a small colocated adapter) and forwards typed operations to the existing Rust Development Runtime.

```text
Remote Agent / ChatGPT MCP Client
          |
          | HTTPS + MCP Streamable HTTP
          v
Target-side GPUI MCP Server / Adapter
          |
          | in-process call or local IPC / loopback
          v
Rust Development Runtime
          |
   Debug Session / Pause Controller
          |
   C++ Hermes Debug Adapter
          |
   AsyncDebuggerAPI / DebuggerAPI
          |
   Hermes VM on its owner thread
```

The MCP adapter is a transport and tool-schema layer only. It does not own a second debugger, VM, Session Lease, locator engine or Scenario runner. It maps MCP tool calls to the same versioned Rust operations used by the local CLI and Test SDK.

### 3.1 First remote topology: Streamable HTTP MCP

The first remote topology exposes a dedicated MCP endpoint on the target host, for example `https://<target-host>/mcp`, using the MCP Streamable HTTP transport. The target-side MCP adapter calls the Rust Development Runtime locally. The application’s internal runtime endpoint remains loopback-only when a process boundary is used.

The Agent configures the remote MCP endpoint in its MCP client and uses the same tools as local debugging.

Rules:

- Use Streamable HTTP for the remote MCP server; use stdio only when a client launches a local MCP server as a subprocess.
- Terminate TLS at the MCP endpoint or a trusted reverse proxy.
- Authenticate remote clients using the deployment's approved OAuth/bearer-token mechanism or an equivalent strong credential system.
- Map the authenticated principal to a target, app generation and explicit Observer / Debug Controller / Session Owner permission.
- In the local HTTP adapter, a supplied Origin must match the configured scheme and host exactly, allowing a numeric port for the ephemeral development server. Bearer authentication also applies to native requests without Origin.
- Validate the HTTP `Origin` header, host/forwarded-host values and allowed origins; apply request-size limits, rate limits and audit logging.
- Do not expose the internal Rust Runtime endpoint, Hermes DebuggerAPI or a raw debugger socket as the remote network interface.
- Do not put credentials in MCP tool arguments, logs, Trace payloads or source-controlled configuration.
- The MCP adapter forwards typed Development Runtime requests, including authorized development JavaScript source/expression payloads. It does not expose general-purpose arbitrary RPC method names.



### 3.2 MCP connection versus Debug Session

Do not confuse three independent lifetimes:

1. **MCP transport connection/session:** authenticates and carries MCP JSON-RPC requests between the Agent client and the MCP adapter.
2. **Development Runtime Session:** identifies the target application generation and its Observer / Controller / Owner leases.
3. **Hermes pause session:** identifies one actual VM stop using an opaque `pause_id`, with frame/scope selectors valid only for that pause.

Closing an MCP HTTP stream or cancelling a `debug.wait_event` request does not itself resume Hermes. The independent target-side pause lease/watchdog controls how long the VM may remain paused. Reconnect must query current target/session/pause state and must not replay a previous step or resume command automatically.

The base debugging workflow must not depend on every MCP client supporting server-initiated notifications. Provide a bounded `debug.wait_event` operation that returns a pause/resume/breakpoint/exit event or a timeout. Where the negotiated MCP transport and client support streaming notifications, the adapter may additionally push events; this is an optimization, not a different debugger API.

### 3.3 Initial platform scope

The first remote proof targets a **Linux x86_64 native GPUI process**. This aligns with the D0 debugger-enabled Hermes build and keeps the first test focused on VM/thread/transport behavior.

Do not assume that a remote MCP endpoint on the host can automatically discover or control an application inside an Android/iOS device or simulator. Those targets need a verified host-to-target Runtime binding. Add that later as a transport adapter over the same protocol; do not create platform-specific debugger semantics or expose a device-side public debugger port.

## 4. Debugger control plane

The remote protocol exposes typed debugger operations, including authorized paused-frame JavaScript evaluation and variable editing where the engine supports them. It does not expose Hermes C++ objects, JSI pointers, raw `ProgramState` or OS shell commands.

### 4.1 Target and session operations

| Operation | Purpose |
|---|---|
| `debug.targets.list` | List reachable GPUI application sessions and declared capabilities |
| `debug.attach` | Attach to one selected app generation with an explicit role |
| `debug.status` | Read attached target, VM state, pause state and capability set |
| `debug.detach` | Detach without destroying the application |
| `debug.reconnect` | Reattach to a still-valid session after transport interruption |

A target descriptor reports application/session ID, app generation, process identity, framework, Hermes source/build identity, selected archive digest, HBC version, bundle identity, build profile and available debug capabilities.

A client must select a target explicitly. Do not silently attach to the first reachable process.

### 4.2 Interactive pause operations

| Operation | Purpose |
|---|---|
| `debug.pause` | Request an asynchronous pause at a safe VM point |
| `debug.breakpoints.set` | Set a supported source/bytecode breakpoint |
| `debug.breakpoints.remove` | Remove a breakpoint |
| `debug.continue` | Resume current paused execution |
| `debug.step_into` | Step into the next call |
| `debug.step_over` | Step over the current call |
| `debug.step_out` | Resume until the current frame exits |
| `debug.stack` | Read the current pause's stack snapshot |
| `debug.scopes` | Read lexical scopes for a frame |
| `debug.variables` | Read bounded variable metadata and supported values |
| `debug.wait_event` | Wait for a bounded interval for paused, resumed, breakpoint, exception and target-exit events; returns timeout if none arrives |
| `debug.events` | Optional event stream/notification subscription when supported by the negotiated MCP transport and client |

These are the target operation semantics, not a claim that every operation has already been proven in the current integration. Each must be backed by the pinned Hermes API and its executable acceptance test. Unsupported operations are reported through capabilities, not implemented as silent no-ops.

The first interactive vertical slice should support explicit pause, paused notification, stack/scopes/locals, continue and step operations. Source breakpoint support follows after bundle/source identity and source-location mapping are verified.

### 4.3 Pause request versus paused state

A pause request is asynchronous. It must return one of:

- `accepted_pending`: request queued; VM has not stopped yet;
- `paused`: a real paused event and pause ID have been observed;
- `unsupported`: current runtime/profile cannot pause;
- `rejected`: caller lacks permission or another controller owns the session;
- `timed_out`: no pause was observed within the declared deadline.

Do not tell the Agent that the program is paused merely because an interrupt was queued. Hermes may reach a safe interrupt point only when it next executes VM work; this behavior and its latency must be tested for the pinned integration.

A pause event contains a new `pause_id`, stop reason, source location when available, app generation, VM identity and initial bounded snapshot.

## 5. Hermes thread and pause lifecycle

Hermes is thread-affine. Remote requests must never call runtime-thread-only APIs directly from the MCP HTTP handler, CLI, GPUI or network thread.

### 5.1 Thread ownership

- Transport thread parses and validates remote messages.
- Rust Development Runtime authorizes requests and queues typed debugger commands.
- Only explicitly thread-safe AsyncDebuggerAPI methods, such as the pinned `triggerInterrupt_TS`, may be called from a foreign thread.
- Hermes pause callbacks run on the VM owner thread.
- Breakpoint, stack, scope, step and resume operations are executed through the owner-thread pause dispatcher using only APIs verified for the paused state.
- The C++ adapter owns Hermes pause objects and copies values into bounded snapshots. No Rust callback or mutable `SceneRuntime` re-entry occurs from inside HBC evaluation.

The exact paused-command pump must be validated against the pinned AsyncDebuggerAPI behavior. Do not assume a condition-variable loop, callback lifetime or re-entry pattern without a focused prototype. Network I/O must never happen in the Hermes callback.

### 5.2 Keep the VM paused without exposing VM objects

While paused, the C++ adapter may retain the pause context only for the lifetime and scope permitted by the Hermes API. The Rust/remote layers hold only opaque IDs and copied, bounded data.

- `pause_id` identifies one stop and is not a VM pointer.
- Frame and scope selectors are valid only for that pause.
- Variable values returned over the protocol are copied typed values.
- Object/function values are initially opaque summaries. Object expansion is a separate bounded owner-thread operation and must not run getters, proxies, functions or user code implicitly.
- Resume, step, detach, target exit or app-generation change invalidates pause-scoped selectors.
- Requests using a stale `pause_id` fail with an explicit stale-pause error.

### 5.3 Pause lease and safe disconnect

A remote Agent must not be able to freeze a developer's application indefinitely.

Each pause has a lease with a maximum duration and renewal policy. The target runtime owns an independent watchdog; it must not rely on the remote Agent remaining connected to resume the VM.

Initial policy:

- pause requests carry a deadline;
- an attached controller renews the pause lease while actively inspecting;
- controller disconnect starts a short, configurable grace period;
- lease expiry, owner revocation or app shutdown queues a safe continue command at the VM owner thread;
- automatic resume is recorded in the Trace with the reason;
- an operator may explicitly configure a longer diagnostic pause for a controlled development target.

The initial maximum and grace durations must be chosen from real tests of responsiveness and debugging usability, not hard-coded from an arbitrary assumption. A reconnect during the grace period may reclaim the same pause only if the pause ID, session lease and authorization remain valid.

A timeout or network loss must never cause an automatic step or replay of a non-idempotent application action.

## 6. Source and build identity

A remote debugger must not apply a breakpoint or display source against the wrong bundle.

Every debug session identifies:

- app generation and process instance;
- Hermes upstream source commit and wrapper/build receipt;
- selected lean archive digest and debugger-enabled build flag;
- paired `hermesc` digest and HBC bytecode version;
- HBC bundle digest and source URL/module identity;
- build profile and compiler flags;
- source map identity, if source-level mapping is supported.

Breakpoints are supported only when the target reports the required code/debug metadata and source mapping capability. If source maps are missing or stale, report bytecode/source-location-only mode or unsupported. Never resolve a breakpoint against a different app generation or silently reuse it after reload.

Normal Release benchmark HBC remains on its existing `-O` path. Scope debugging requires a compatible debugger-enabled VM and HBC with lexical-scope metadata, currently planned as a dedicated `-Og -Xg3` profile. Debug capability must be negotiated from the actual receipt and bundle metadata, not guessed from a build label.

## 7. Agent-facing debug data

Debugging combines several evidence domains without conflating their ownership:

| Data | Source | Consistency key |
|---|---|---|
| Call stack and locals | Hermes paused snapshot | `pause_id` + VM identity |
| Framework component/reactive state | Framework Inspection Adapter | App generation + provider revision |
| Application objects | Registered Debug Providers | App generation + provider handle |
| UI semantics and geometry | Scene + GPUI Host Renderer | Scene revision + frame ID |
| Runtime events and logs | Rust Runtime Trace | Session + event sequence |
| Screenshot/frame | GPUI capture capability | Scene revision + frame/render generation |

The Agent should be able to ask one focused diagnostic question, such as “why did this click not update the counter?”, and correlate:

1. input receipt and actual input source;
2. GPUI host dispatch and target node;
3. Hermes callback and current call stack;
4. framework state before/after;
5. mutation batches and Scene revision;
6. GPUI layout/frame completion;
7. diagnostics and relevant image artifact.

A missing stage remains `pending`, `unsupported` or `unavailable`. The debugger must not infer that a callback ran from a nearby log or infer a successful render from a Scene commit.

## 8. Permissions and security

Remote debugging grants powerful access to live application state. The remote permission model must be narrower than ordinary local development.

### 8.1 Roles

| Role | Permissions |
|---|---|
| `observer` | Read status, logs, copied snapshots and permitted inspection data |
| `controller` | Exclusive control: UI, Test Control, interactive Hermes debugging and authorized target JavaScript and variable edits |
| `owner` | Grant/revoke controller leases, manage target lifecycle and terminate the debug session |

Only one `controller` owns a target at a time across local CLI/Test SDK and remote MCP clients; "Debug Controller" in earlier drafts refers to the `controller` role exercising debugger operations, not a parallel or competing lock. Multiple `observer`s may inspect permitted snapshots. Controller transfer is explicit and revokes the previous controller's ability to mutate UI, Test Control, or debugger state (and if the VM is paused when revoked, immediately enforces the pause-watchdog safe-continue policy).

### 8.2 Development execution authorization and excluded operations

An explicitly enabled development target grants authenticated Controllers/Owners JavaScript evaluation, including paused-frame evaluation and supported local-variable mutation. The ordinary Observer and Release control surfaces do not grant this access. The remote debugger does not expose:


- arbitrary JSI or Rust function invocation;

- shell, filesystem or process-spawn operations;
- implicit unbounded heap serialization during ordinary inspection; explicit authorized on-demand heap diagnostics/export are permitted where supported;
- implicit fixture/mock/hook side effects from read-only inspection; the authorized Controller may explicitly install dynamic interventions through shared Runtime operations;
- raw Hermes pointers, frame pointers or pause-state objects;
- production Release remote pause by default.

Local-variable writes and expression evaluation can execute user code, trigger getters/proxies or mutate application state. This is intentionally permitted for authorized development; record intent before execution, bind paused-frame operations to the real pause/generation/revision, refresh observations afterward, and report unsupported engine semantics or unknown outcomes honestly.

Pause and command budgets are configurable, with explicit renewal/hold and safe disconnect recovery. Command timeout does not establish cancellation.

### 8.3 Authentication, authorization and audit

- HTTPS protects the remote MCP transport; a trusted deployment may terminate TLS at its reverse proxy, and single-host/CI verification of `RD3` uses loopback HTTPS (self-signed dev TLS + test Bearer token) without weakening auth/Origin enforcement.
- MCP authentication uses the deployment's approved OAuth/bearer-token mechanism or an equivalent strong credential system.
- The MCP adapter maps the authenticated principal to a short-lived Development Runtime session capability.
- Authorization is scoped to target, app generation, role and individual operation family.
- `observer` is the default role for remote connections; pause/step/breakpoint (`controller`) permissions require explicit `owner` grant. (Local loopback/stdio development launches may issue a local `owner`/`controller` token explicitly.)
- Every command and state transition records principal, Agent/client identity, target, operation ID, pause ID, origin and result.
- Tokens and sensitive local values are redacted from logs and Trace.
- Remote access is opt-in, disabled for Release builds and revocable by the target owner.
- Never put long-lived passwords or reusable secrets into MCP arguments or application logs.

## 9. Disconnect, reconnect and failure semantics

| Failure | Required behavior |
|---|---|
| MCP transport lost | Target app follows pause-lease policy; active pause enters disconnect grace/watchdog |
| Agent client process exits | Release its controller lease; invalidate its transport subscriptions |
| Target app exits | Emit target-exited event; invalidate all VM, frame, scope and object handles |
| App hot reload (same process) | Increment app generation; preserve logical Session and active `controller` lease while invalidating stale `pause_id`, frame/scope, and element handles |
| Full process restart | Create new Runtime Process Instance and app generation; require fresh attach and lease reacquisition |
| Hermes lacks debugger support | Report scope/debugger capability unavailable; ordinary UI observe may remain available |
| HBC lacks lexical metadata | Stack/source location may remain available; locals report unavailable/not-captured |
| Pause request cannot reach a safe point | Stay pending until deadline, then return timed_out; do not fabricate a pause |
| Stale step/resume command | Reject by pause ID and sequence; do not apply to the next pause |
| Observer requests control | Reject with permission error; never silently upgrade role |
| Controller lease expires | Stop accepting controller commands and apply pause watchdog policy |

Commands that alter execution state carry a request ID and monotonically increasing command sequence. A completed step/resume must not be replayed automatically after reconnect. Reconnect retrieves current status and the latest event sequence before issuing a new command.

## 10. Implementation phases and acceptance gates

The RD0–RD5 gates below specify specialized acceptance, not a parallel schedule. Current implementation follows [DEVTOOLS_IMPLEMENTATION_PLAN.md](./DEVTOOLS_IMPLEMENTATION_PLAN.md) R1/R2/R3/R5/R7. Reuse existing verified paths; prove actual scope and missing capabilities. Benchmark-only evidence is not interactive E2E.

| Phase | Work | Acceptance |
|---|---|---|
| RD0 — Complete D0 synchronous proof | Build/receipt verification, deterministic pause, locals/closure snapshot and resume | Existing D0 executable gate passes on the exact pinned lean VM |
| RD1 — Interactive local pause controller | Integrate AsyncDebuggerAPI, owner-thread command dispatch, pause event, stack/scopes, continue and step | A local client pauses a live VM, inspects real locals, steps and resumes without Rust re-entry, deadlock or stale data |
| RD2 — Local protocol and permission model | Add typed debug operations, roles, pause IDs, leases and Trace provenance over the existing local endpoint | CLI client can attach, inspect, step/continue; unauthorized and stale commands are rejected |
| RD3 — Remote MCP transport | Expose the existing Development Runtime operations through a target-side Streamable HTTP MCP endpoint with TLS/auth and permission mapping | Agent MCP client controls a GPUI app on another host; only the authenticated MCP endpoint is remotely reachable, while the app Runtime endpoint stays local |
| RD4 — Failure and lifecycle hardening | Test disconnect, lease expiry, reconnect, app reload, target exit and multiple observers | VM cannot remain indefinitely paused; stale commands cannot affect new app generations |
| RD5 — Source breakpoints and richer inspection | Validate source mapping, breakpoints and bounded paused object expansion | Breakpoints bind to exact bundle identity and all unsupported mappings are explicit |

RD1 must first run with an in-process/local controller. Do not debug the network and VM-thread semantics at the same time.

RD2 should reuse the existing versioned Development Runtime protocol and Session Lease. Do not build a second debugger-specific server.

RD3 is the first actual remote milestone. MCP Streamable HTTP is the standard Agent-facing transport, not the debugger implementation. The target-side MCP adapter must reuse the existing Rust Runtime operations. A custom cloud relay/broker is not required for this milestone; a trusted reverse proxy may provide TLS termination and authentication.

## 11. Explicit non-goals

- Replacing native Cavetto debugging with mandatory external-tool control. Independent tools and justified optional integrations follow AGENTS.md.
- Opening a raw Hermes debugger socket to a network.
- Replacing the Rust Development Runtime with a separate debugger daemon.
- Remote desktop streaming or screenshot-only control.
- Remote OS shell or arbitrary native code execution; this does not exclude authorized target-application JavaScript evaluation.
- Production hot patching or live local-variable editing.
- A cloud relay, multi-tenant broker or public gateway in the first remote milestone.
- Claiming that the current synchronous D0 probe is an interactive remote debugger.

## 12. Relation to existing plans

- D0 remains the prerequisite engine-feasibility experiment; do not expand D0 itself to include transport.
- RD1/RD2 extend the Scope Debugger and shared Development Runtime control model.
- RD3 exposes the existing P6 Rust Runtime operations through a target-side remote MCP Streamable HTTP adapter.
- R3.2 verifies RD4 lifecycle semantics: configurable hold/renewal, actual pause identity, controller transfer/revocation and watchdog/reconnect. R2.2 verifies RD5 source breakpoints and stale source-map/generation rejection.
- P0/P1/P2 remain prerequisites for claims about debugging actual GPUI user interactions. Scope debugging of Hermes execution can be developed independently, but it cannot claim a complete UI E2E trace until the real GPUI input and rendering path exists.


## 13. MCP transport references

The remote design uses the official MCP Streamable HTTP transport, not a project-specific socket protocol:

- MCP transport specification: https://modelcontextprotocol.io/specification/2025-11-25/basic/transports
- MCP server guide: https://ts.sdk.modelcontextprotocol.io/server

The specification defines both stdio and Streamable HTTP transports. Streamable HTTP is the network transport; stdio is the local spawned-process transport. The official TypeScript SDK guide recommends Streamable HTTP for remote servers and stdio for local process-spawned integrations.

The MCP transport does not replace application authorization. The Cavetto Dev Runtime still owns target selection, app-generation binding, Session Lease, Debug Controller permission, pause lease and audit records. MCP connection/session identity and debugger pause identity remain separate.
