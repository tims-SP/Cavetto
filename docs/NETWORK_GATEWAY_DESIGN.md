# GPUI Network Gateway Design

- **Status:** Accepted architecture direction; detailed API contract and executable implementation pending
- **Authority:** Application-layer HTTP/HTTPS egress boundary for TS/JS running in the GPUI Runtime
- **Scope:** Native GPUI targets and Web/WASM browser target
- **Related decision:** [Host-First Platform API Design](./PLATFORM_NATIVE_API_DESIGN.md)

## 1. Decision summary

Application-layer HTTP/HTTPS requests issued by TS/JS application code must pass through the GPUI Network Gateway. Application code must not bypass this boundary by calling an unrestricted native networking entry point or the browser's raw Fetch API directly.

The Gateway is a deliberately narrow host/security boundary, not a universal cross-platform networking abstraction and not a replacement for platform networking stacks.

Use different host implementations:

- **Native targets:** a Rust-owned Gateway backed by a reusable reqwest Client.
- **Web/WASM:** a browser-host Gateway backed by the browser Fetch API.

The JavaScript-facing request shape may be Fetch-oriented where that is useful, but the implementation must preserve native/browser differences, browser security enforcement, platform networking options and host-specific errors. No exact package name, global name, method signature or option schema is frozen by this document.

Reference Tauri's HTTP plugin for the general JS API → IPC → Rust command → reqwest structure, URL scope concept, cancellation mapping and body-resource lifecycle. This is an implementation reference only: GPUI must not depend on Tauri Runtime or copy its contracts without review.

## 2. Why a Gateway is required

The Gateway provides one controlled egress point for application HTTP/HTTPS traffic so that the runtime can enforce and audit policy before data leaves the application boundary.

Required responsibilities:

1. Apply application/target-scoped URL authorization before dispatch.
2. Re-check authorization for every redirect destination before following it.
3. Bound request and response resource ownership, streaming and cancellation.
4. Preserve host-specific networking behavior and failure details.
5. Reuse native connection pools instead of constructing a new HTTP client for every request.
6. Produce diagnostics that distinguish policy rejection, transport failure, timeout, cancellation and body/resource failure.

This shared boundary is justified by security and resource-lifecycle requirements. It does not justify flattening every networking feature or unrelated OS service into a universal API.

This decision covers application HTTP/HTTPS traffic. It does not silently authorize direct WebSocket, raw TCP/UDP, QUIC or other transport access. Those transports remain unsupported by this decision and require a separately reviewed host path and policy. Application code must not use an ungoverned raw transport as a way to bypass the HTTP/HTTPS Gateway; until a transport has an approved boundary, it is not part of the supported application network surface.

## 3. Execution paths

~~~text
TS/JS application
       |
       | authorized HTTP/HTTPS request
       v
GPUI Network Gateway
       |
       +--------------------------+
       |                          |
       v                          v
Native Gateway              Browser Gateway
Rust-owned                  Browser-host implementation
       |                          |
       v                          v
reqwest Client             Browser Fetch API
       |                          |
Native TLS / DNS /           Browser Fetch security,
proxy / sockets              CORS / CSP / browser policy
       |                          |
       +------------+-------------+
                    |
              bounded response
              stream / metadata
                    |
                 TS / JS
~~~

The transport implementation is target-specific. Native and browser execution do not promise identical TLS, CORS, proxy, cookie, certificate, DNS, socket or background behavior.

The Browser Gateway does not bypass the browser security model. CORS, Content Security Policy, mixed-content restrictions, Permissions Policy and browser-managed credentials remain browser decisions. A Gateway policy check is additional authorization, not a substitute for browser enforcement.

## 4. Native implementation

### 4.1 HTTP client ownership

Use reqwest Client as the initial native HTTP implementation.

- Reuse clients and their connection pools across requests that share compatible TLS, proxy, cookie and security configuration.
- Do not create one Client per request.
- Keep client configuration ownership in the native Gateway; application code must not receive an unrestricted client handle.
- If two requests require materially different trust, proxy or credential configuration, keep their clients/configuration contexts isolated.
- Do not introduce a custom HTTP protocol stack.

The exact TLS backend, system-root integration, proxy defaults, cookie behavior and per-target build features must be verified for Linux, Windows, macOS, Android and iOS before claiming support. A successful desktop build does not prove mobile networking integration.

### 4.2 Native host semantics

Native requests retain the capabilities and constraints of the selected native stack and OS. Do not claim parity with browser Fetch for:

- CORS and browser origin enforcement;
- browser-managed cookies and credential policy;
- proxy and certificate configuration;
- certificate trust, client certificates or pinning;
- HTTP protocol negotiation and connection behavior;
- DNS resolution, local-network access or captive portal behavior;
- background transfer and process suspension.

Where an application needs a platform-specific networking feature, expose the relevant host-specific path or documented extension without making it a mandatory cross-platform option.

## 5. Browser implementation

The Web/WASM Gateway uses browser Fetch as its transport.

- Keep the browser's same-origin and CORS enforcement intact.
- Do not proxy requests through a native service merely to imitate native networking.
- Do not claim that a URL passing Gateway scope is guaranteed to pass CORS, CSP, mixed-content or browser policy checks.
- Preserve browser response status, headers subject to browser exposure rules, body stream behavior and native Fetch failure semantics.
- Use browser-supported cancellation (such as AbortController) behind the Gateway's request lifecycle.

The Gateway must report browser policy failures as host/network failures with their available diagnostic detail. It must not convert an opaque browser rejection into a fabricated HTTP response.

## 6. URL scope and redirect authorization

URL Scope is a required security boundary for application requests.

Before dispatch, the Gateway must verify the request against the active application's granted scope. The exact configuration schema is intentionally not frozen here, but the authorization model must be capable of constraining at least:

- scheme;
- hostname, with strict label-boundary matching rather than unsafe substring matching;
- effective port;
- path boundary;
- HTTP method.

A wildcard or broader grant must be explicit, reviewable and auditable. Missing scope means deny, not unrestricted access.

### 6.1 Redirects

Every redirect hop is a new authorization decision.

1. Receive the redirect response without automatically following it blindly.
2. Resolve the next URL according to the selected host's redirect rules.
3. Re-check the new scheme, host, effective port, path and method against the active scope.
4. Reject the redirect if the destination is outside scope or violates a security rule.
5. Apply the host's documented redirect method/header rules only after authorization succeeds.

The Gateway must not treat authorization of the initial URL as authorization of all redirect destinations. HTTPS-to-HTTP downgrade policy must be explicit and secure by default.

Redirect handling must also avoid forwarding credentials or sensitive headers across an origin change unless the host's documented rules and the active authorization explicitly permit it. Redirect method/body rewriting must be specified and tested rather than inferred from a generic cross-platform assumption.

The exact implementation must also evaluate DNS rebinding and resolved-address policy, including loopback, private, link-local and reserved destinations where relevant. Hostname scope alone may be insufficient for applications that can reach privileged local services. This threat model and its allow/deny rules remain an implementation review item; do not claim SSRF protection until tested.

## 7. Request, response and body resources

Request/response bodies may be large or streaming. The Gateway must not require every body to be eagerly materialized as one unbounded byte array.

The bridge may represent a native stream with an opaque, runtime-owned resource handle. Such a handle is transport/lifetime plumbing, not an application-facing cross-platform resource API.

Required lifecycle properties:

- Resource handles are scoped to their owning request/runtime generation and cannot outlive the underlying host resource.
- The owner can explicitly consume, cancel and release a body.
- End-of-stream, cancellation, transport failure and release are distinct terminal states.
- Backpressure and bounded buffering are defined; a slow JS consumer must not cause unbounded native memory growth.
- A handle is invalidated after terminal release and stale access returns a defined error.
- Concurrent reads must have explicit semantics. The implementation must serialize, reject or safely coordinate concurrent consumers; it must never silently duplicate, reorder or lose body bytes.
- Request upload streams follow the same ownership, backpressure and cancellation discipline.
- A response that has no body must complete without allocating a body handle; HEAD and bodyless status responses must not leak resources.
- Redirect, request failure, cancellation, timeout and application-generation teardown must release all resources owned by the abandoned request.

Exact handle IDs and wire messages belong to the bridge implementation contract and must be versioned and tested.

## 8. Cancellation, timeout and completion

The TS/JS cancellation signal is mapped to cancellation of the underlying native or browser request.

For native requests, cancellation must reach the Rust task that owns the request/body stream. For Web, it must reach the browser Fetch operation through its supported abort mechanism.

Cancellation is not rollback: the server may already have received or processed some or all of a request. The Gateway must report the actual local lifecycle stage and must not claim that remote side effects were undone.

Timeouts must distinguish at least the configured request deadline from the host's lower-level connect/read/transport failures. More detailed timeout classes may be added when the selected host implementation exposes them.

A cancellation or timeout race must have one terminal local result. Late callbacks and body chunks must not resurrect a completed request or access a released resource.

## 9. Error and diagnostic contract

The bridge may use a small stable envelope to classify failures crossing the boundary, for example:

- scope/policy rejected;
- invalid request;
- unsupported host operation;
- transport/DNS/TLS failure;
- HTTP response received (not itself a transport error);
- timeout;
- cancellation;
- body stream/resource failure.

This envelope is for transport diagnostics and control flow only. It must preserve the underlying host error information where available, including platform-specific error codes and details. Do not map different native/browser errors into a misleading single business meaning.

HTTP status codes remain HTTP responses. A 4xx or 5xx response is not automatically a Gateway transport failure.

## 10. Security and privacy

- Default-deny network access until a request is covered by an explicit scope.
- Validate every redirect hop.
- Prevent untrusted application input from selecting privileged internal endpoints unless explicitly granted.
- Bound header count/size, body size where applicable, redirect count, concurrent requests and resource lifetime.
- Redact authorization headers, cookies, tokens and configured sensitive query parameters from logs/traces.
- Do not persist request/response bodies by default.
- Do not expose raw sockets or unrestricted native networking objects through the ordinary HTTP API.
- Keep Web security policy enforced by the browser.
- Do not permit the Agent debugging endpoint or other local control interfaces to become reachable through an application network grant by accident.

## 11. Explicitly not decided here

The following require concrete product requirements and per-target verification before they become part of the API:

- cookie jar ownership and isolation model;
- proxy discovery, proxy authentication and per-request proxy changes;
- custom CA roots, client certificates and certificate pinning;
- DNS resolver customization and resolved-IP policy details;
- HTTP/2, HTTP/3 and protocol negotiation guarantees;
- WebSocket, raw TCP/UDP, QUIC and other non-HTTP transports;
- upload/download background transfer that must survive application suspension;
- cache semantics and offline request replay;
- exact TypeScript names, overloads, option types and error class names.

These are not implicitly supported merely because reqwest or browser Fetch can support related functionality.

## 12. Implementation and verification gates

Before declaring the Gateway complete:

1. Prove that application HTTP/HTTPS requests cannot bypass the Gateway on each claimed target.
2. Verify URL scope matching, including host-label boundaries, ports, path boundaries, methods and denied schemes.
3. Verify each redirect hop is re-authorized, including cross-host redirects, downgrade attempts and redirect loops.
4. Exercise DNS/IP edge cases and the approved local/private destination policy.
5. Verify request and response body streaming, backpressure, release and concurrent-read behavior.
6. Verify AbortSignal-to-host cancellation, timeout races and late callback handling.
7. Verify client reuse and connection-pool isolation for different security configurations.
8. Verify native TLS/proxy/system-root behavior independently on Linux, Windows, macOS, Android and iOS.
9. Verify browser CORS/CSP/mixed-content behavior without bypassing browser enforcement.
10. Verify sensitive-data redaction and that diagnostic logging does not persist body contents by default.

Passing a shared TypeScript compile test is not sufficient. Each target needs evidence for its actual host implementation and security behavior.
