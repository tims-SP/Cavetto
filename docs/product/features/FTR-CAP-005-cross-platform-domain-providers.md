# FTR-CAP-005 — Cross-Platform Domain Providers & Multi-Platform Verification

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-CAP-005`)
- **Domain:** [`Platform Capabilities`](../domains/platform-capabilities.md)

> Do not duplicate status, dependency lists, component paths, or CI evidence tables in this file; [`catalog.json`](../catalog.json) is the sole source of truth for metadata.

## 1. Purpose

Decompose macOS, Windows, iOS, Android, Web, and Linux capability hosts into typed `DomainCapabilityProvider` units, `EnvironmentService` atomic snapshots, and platform `OsPermissionProvider` integrations backed by `cavetto-platform-core` and `DynamicPermissionEngine`.

## 2. Behavior & Contracts

1. **Host-First Semantics (No Flattening)**:
   - Each target profile (`LinuxHostBackend`, `MacosHostBackend`, `WindowsHostBackend`, `TargetProfileHostBackend::for_target("ios" | "android" | "web")`) preserves native capability semantics, `ProviderRegistry` resolution policies, and four-dimensional state reporting (`Support`, `Availability`, `Authorization`, `Observation`).
2. **Default-Deny Authorization & Honest `Unsupported`**:
   - Capabilities requiring user consent deny access by default and transition immediately on grant, revocation, or lifecycle phase change.
   - Absent hardware or platform-excluded capabilities (e.g. `device.nfc` or `media.camera` on Web/headless CI VMs) report `CapabilitySupport::Unsupported` honestly rather than fabricating placeholder values.

## 3. Automated Runner vs Physical Device Boundary

- Cross-platform domain provider contracts, default-deny permissions, `ProviderRegistry`, `EnvironmentService`, HTTP/SSRF Network Gateway rules, and live capability RPCs (`cap list`, `cap grant`, `cap revoke`, `cap invoke`) execute across all six automated CI platforms (`Linux`, `Web Chrome`, `macOS`, `iOS Simulator`, `Windows`, `Android AVD`).
- Physical hardware sensors and interactive OS modal consent sheets (iOS TCC dialogs on physical hardware, physical NFC/biometric prompts) require real physical devices and are outside automated VM/simulator CI scope; simulated/VM environments honestly report `Unsupported` or `PromptRequired` without spoofing OS dialogs.
