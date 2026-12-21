# FTR-CAP-005 — Cross-Platform Domain Providers & Multi-Platform Verification

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-CAP-005`)
- **Domain:** [`Platform Capabilities`](../domains/platform-capabilities.md)

> Do not duplicate status, dependency lists, component paths, or CI evidence tables in this file; [`catalog.json`](../catalog.json) is the sole source of truth for metadata.

## 1. Purpose

Decompose macOS, Windows, iOS, Android, Web, and Linux capability hosts into typed [`DomainCapabilityProvider`](../../../crates/cavetto-capability-gateway/src/providers.rs::DomainCapabilityProvider::invoke) units, [`EnvironmentService`](../../../crates/cavetto-platform-core/src/environment.rs::EnvironmentService) atomic snapshots, and platform [`OsPermissionProvider`](../../../crates/cavetto-platform-core/src/permission.rs::OsPermissionProvider::query_os_authorization) integrations backed by `cavetto-platform-core` and `DynamicPermissionEngine`.

## 2. Behavior & Contracts

1. **Host-First Semantics (No Flattening)**:
   - Each target profile (`LinuxHostBackend`, `MacosHostBackend`, `WindowsHostBackend`, `TargetProfileHostBackend::for_target("ios" | "android" | "web")`) preserves native capability semantics, [`ProviderRegistry`](../../../crates/cavetto-platform-core/src/provider.rs::ProviderRegistry::register_provider) resolution policies, and four-dimensional state reporting (`Support`, `Availability`, `Authorization`, `Observation`).
2. **Default-Deny Authorization & Honest `Unsupported`**:
   - Capabilities requiring user consent deny access by default and transition immediately on grant, revocation, or lifecycle phase change.
   - Absent hardware or platform-excluded capabilities (e.g. `device.nfc` or `media.camera` on Web/headless CI VMs) report `[CapabilitySupport](../../../crates/cavetto-capability-gateway/src/permission.rs::CapabilitySupport)::Unsupported` honestly rather than fabricating placeholder values.

3. **File selection**
   - Read `file_dialog` on `platform.providers` or `capability.list` to check whether the selected host has an interactive adapter. The [platform contract](../../specs/capability-and-platform.md) distinguishes its two current routes, select file and open folder, from the ability to accept an existing host selection. Neither host support nor application permission proves that a user chose a file.
   - Use an active controller lease for `capability.invoke`. A caller cannot supply picker consent through RPC. The browser negotiates user activation and the selected file independently of the machine serving Web Preview.

## 3. Automated Runner vs Physical Device Boundary

- Cross-platform domain provider contracts, default-deny permissions, `ProviderRegistry`, `EnvironmentService`, HTTP/SSRF [Network Gateway](../../specs/capability-and-platform.md) rules, and live capability RPCs (`cap list`, `cap grant`, `cap revoke`, `cap invoke`) execute across all six automated CI platforms (`Linux`, `Web Chrome`, `macOS`, `iOS Simulator`, `Windows`, `Android AVD`).
- Physical hardware sensors and interactive OS modal consent sheets (iOS TCC dialogs on physical hardware, physical NFC/biometric prompts) require real physical devices and are outside automated VM/simulator CI scope; simulated/VM environments honestly report `Unsupported` or `PromptRequired` without spoofing OS dialogs.
