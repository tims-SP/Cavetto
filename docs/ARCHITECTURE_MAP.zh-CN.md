# Cavetto 架构总览（全局入口）

> **Status:** 现行唯一全局架构入口；机器可读单元状态以 architecture-policy.json 与产品目录为准。

> 本文是 Cavetto 的唯一全局架构入口：负责把 [AGENTS.md](../AGENTS.md) 中的项目方向收束为可检验的不变式、分层边界与运行时执行模型，而不是按 PR 累积的流水账。具体行为与状态分别以所属[有效契约](README.md)和[产品目录](product/catalog.json)为准；历史 PR 核查记录见 [ARCHITECTURE_PR_REVIEW.zh-CN.md](evidence/ARCHITECTURE_PR_REVIEW.zh-CN.md)。

---

## 1. 由方向推导的架构不变式

以下不变式直接派生自 [AGENTS.md](../AGENTS.md)，机器可执行部分沉淀在 [architecture-policy.json](architecture-policy.json) 并由 `python3 tools/docs_catalog.py --check` 强制校验：

| 编号 | 不变式 | 方向出处（AGENTS.md） |
|---|---|---|
| **I1** | **应用与 [Core](../crates/cavetto-core/src/lib.rs::Core) 只依赖 Cavetto 自有契约**（Host/Scene 契约、SDK、Capability），不得直接引入 JS 引擎（[`mozjs`](specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎)）或 UI 后端（`gpui*`）类型。 | 当前技术栈是手段而非目标；实现假设限制在所属边界内 |
| **I2** | **第三方引擎只走官方公开 API**。除 [GPUI](specs/gpui-backend.md) UI 后端这一唯一获批例外外，严禁 fork、依赖私有 API 或新增侵入式补丁；GPUI 例外仅限 L4 UI 后端适配器，基于固定上游 [Zed GPUI](specs/gpui-backend.md) [v1.30.2](specs/gpui-backend.md) 与受控下游补丁集，扩展须经架构评审并具备退出条件。 | Graphics 与 UI backend evolution（规则 A13）；GPUI 例外见 `architecture-policy.json` 的 `gpui_exception` |
| **I3** | **宿主能力与应用行为分离**。应用只能经 Capability Gateway 与动态权限获得平台能力；Core 负责协调，不持有业务状态。 | Application ecosystem：宿主能力与应用自有行为分开 |
| **I4** | **全仓只有一套 [Dev Runtime](specs/dev-runtime-control-plane.md) 观察真实宿主**。`L5` 开发工具与可信开发权限不得进入生产或基准组装。 | Agent-first；可信开发权限与普通生产权限不同 |
| **I5** | **每项能力只保留单一现行实现**。过时路径（例如已退役的 Hermes）清理并归入证据/存档，不保留双轨或推测性兼容。 | Engineering intent：只保留一个正确现行实现 |
| **I6** | **依赖单向且实现细节在组装入口接线**。依赖只能从上层指向下层；引擎、UI 后端与平台适配只在 `L6` 组装入口接线。 | Architectural evolvability：开闭原则与可替换边界 |
| **I7** | **只维护一份全局架构总览**，显式区分「现行实现 / 已接受方向 / 探索研究」，不累积竞争叙事。 | Architecture documentation |

---

## 2. 分层架构与物理依赖边界

本节图表达的是**物理依赖（Cargo.toml / package.json 中声明的依赖，经 target cfg 与 features 解析后的实际边）**，不表达逻辑领域划分：逻辑领域、Component 与物理单元的对应见 §3.1（复用 catalog Domain/Component），运行时行为见 §4，六端组装映射见 §2.1，合规状态见 §3.2–§3.4。箭头 `A --> B` 表示 **A 依赖 B**（上层指向下层）。

```mermaid
%%{init: {"flowchart": {"htmlLabels": false, "curve": "linear"}}}%%
flowchart BT
  L1("`**L1 契约与原语**
platform-core · evidence-store · install · motion · scene-mutation`")
  L2("`**L2 宿主服务**
capability-gateway · host-files/books/images/video/feeds/home`")
  L3("`**L3 应用协调与 JS 共享层**
core · shared(scene/workload) · renderers/solid · packages/ui-kit`")
  L4("`**L4 可替换适配器**
引擎：spidermonkey ｜ UI 后端：gpui-host-renderer · gpui-android-backend`")
  L5("`**L5 开发工具（仅限开发组装）**
dev-runtime · dev-mcp · test-sdk · dev-cli · JS SDK/DevTools`")
  L6P("`**L6 生产组装**
foundation-host · gpui-web-host`")
  L6D("`**L6 开发组装**
dev-host · dev-host-android`")
  L6B("`**L6 基准组装**
bench-core · bench-runner · bench-android · bench-web`")
  APP("`**App 应用层**
apps/foundation(Rust + TSX) · SolidJS(TSX) 应用`")

  L2 --> L1
  L3 --> L2
  L4 --> L3
  L5 --> L2
  L6P --> L4
  L6D --> L4
  L6D --> L5
  L6B --> L4
  APP --> L3
```

**强约束规则**（由 `docs_catalog.py --check` 检查所有 `Cargo.toml` 与 `package.json` 对应的真实依赖/导入关系）：

- **自底向上单向依赖**：`L1 → L1`、`L2 → L1..L2`、`L3 → L1..L3`、`L4 → L1..L3`（适配器彼此独立）、`L5 → L1..L3,L5`、`L6-prod → L1..L4,L6-prod`、`L6-dev → L1..L5,L6-*`、`L6-bench → L1..L4,L6-bench`、`App → L1..L3`。
- **生产与基准隔离（I4 / G02）**：对每个目标配置按 normal 依赖计算传递闭包，`L6-prod` 与 `L6-bench` 的组装闭包不得到达任何 `L5-devtools` 单元；dev/build 依赖单独检查，不混入生产闭包。
- **第三方引擎隔离（I1）**：`L1`、`L2`、`L3`、`L5` 与 `App` 禁止直接依赖 `gpui*` 或 `mozjs`（按通配规则匹配）。
- **依赖解析口径（G01）**：从每个 Cargo 清单解析 normal/dev/build 依赖、重命名（`package =`）、`workspace = true` 继承、`[target.'cfg(...)']` 条件与 optional/feature 门控；按六个目标配置（Linux、Windows、macOS、Android、iOS、Web/WASM）与 `default` / `all-features` 两种 feature 模式分别校验，并区分“清单声明的依赖图”与“按目标/特性解析后的活动边”。本仓库校验器不执行 Cargo，真实验证以 CI 的 `cargo metadata` 输出为补充。
- **JS/TS 真实导入（G03）**：每个 JS/TS 单元通过自身的 `package.json` `cavetto` 元数据登记层级；检查真实 `import`/`require` 边（相对路径与内部包名/子路径解析到文件）、循环依赖、跨层导入、生产单元导入 L5 开发工具以及绕过 `js_public_entries` 公共入口的深层导入。
- **待清理违规必须显式登记（G06）**：任何历史遗留越界必须在 [architecture-policy.json](architecture-policy.json) 的 `known_violations` 中登记并关联清理 Issue、到期日与违反的不变式；新增未登记越界、已修复未删除的过期登记、或已过期的登记都会触发 CI 失败。「例外」一词仅用于 §3.4 的 GPUI 上游补丁集。待清理项的合并顺序与退出条件见 [ARCHITECTURE_CLEANUP_PLAN.zh-CN.md](ARCHITECTURE_CLEANUP_PLAN.zh-CN.md)。

### 2.1 六端组装映射（按 Cargo 清单整理）

| 目标 | 生产组装（L6-prod / 跨目标） | 开发组装（L6-dev） | 基准组装（L6-bench） | 引擎 / UI 后端 / 平台分支 |
|---|---|---|---|---|
| Linux | `cavetto-foundation-host`、`cavetto-gpui-web-host`（非本目标） | `cavetto-dev-host` | `cavetto-bench-core` + `cavetto-bench-runner` | `cavetto-spidermonkey`、`cavetto-gpui-host-renderer`（`cfg(target_os = "linux")` 引入 `gpui` / `gpui_platform`） |
| Windows | `cavetto-foundation-host` | `cavetto-dev-host` | `cavetto-bench-core` + `cavetto-bench-runner` | `cavetto-gpui-host-renderer`（`cfg(target_os = "windows")` 引入 `gpui`，dev 目标 `gpui_windows`） |
| macOS | `cavetto-foundation-host` | `cavetto-dev-host` | `cavetto-bench-core` + `cavetto-bench-runner` | `cavetto-gpui-host-renderer`（`cfg(target_os = "macos")` 引入 `gpui_platform`，dev 目标 `gpui_apple`） |
| Android | `cavetto-foundation-host`（跨目标库） | `cavetto-dev-host-android` | `cavetto-bench-android` | [`cavetto-gpui-android-backend`](specs/gpui-backend.md)（由 `cavetto-dev-host-android` 在 L6 组装入口直接接线） |
| iOS | `cavetto-foundation-host`（跨目标库） | `cavetto-dev-host`（`cavetto-dev-host-ios` 二进制） | `cavetto-bench-runner`（`cfg(target_os = "ios")` 引入 `gpui_ios`） | `cavetto-gpui-host-renderer`（`cfg(target_os = "ios")` 引入 `gpui_ios`）、`cavetto-spidermonkey`（iOS `mozjs` 分支） |
| Web / WASM | `cavetto-gpui-web-host` | `cavetto-dev-host`（web bridge 二进制） | `cavetto-bench-web` | `cavetto-spidermonkey`（wasm/WASI 分支）、[`gpui_web`](specs/runtime-and-core.md#11-wasi-worker-调试边界ctr-spidermonkey-runtime)、`cavetto-gpui-host-renderer`（`target_family = "wasm"`） |

> 本表只描述“哪个组装单元接到哪个目标”，不代表六端真机验收已完成；各能力验证状态以 [catalog.json](product/catalog.json) 的 `verification` 字段为准。

---

## 3. 系统组成、归属与合规状态

以下表格直接从各 crate 的 `[package.metadata.cavetto]`、各 npm 包的 `"cavetto"` 字段、[Cargo 工作区](../Cargo.toml) 及 [architecture-policy.json](architecture-policy.json) 生成。若要调整层级或依赖，请修改对应清单后运行 `python3 tools/docs_catalog.py --generate`。

<!-- BEGIN GENERATED: ARCH_MODEL -->

### 3.1 逻辑领域、Component 与物理单元映射（自动生成）

逻辑领域（Domain）与 Component 取自 [catalog.json](product/catalog.json)；物理单元取自各 `Cargo.toml` / `package.json` 的 cavetto 元数据。同一 Component 可对应多个物理单元。

| 逻辑领域 | Component | 物理单元（层级） |
|---|---|---|
| `DOM-FRM` Framework Runtime | `CMP-SHARED-SCENE` Shared JS Scene & Workload | `@cavetto/shared-scene` (L3-core) |
| `DOM-FRM` Framework Runtime | `CMP-SOLID-ADAPTER` SolidJS 2.0 Universal Renderer & App | `@cavetto/renderer-solid` (L3-core)、`@cavetto/app-solid` (app) |
| `DOM-FRM` Framework Runtime | `CMP-CAVETTO-SPIDERMONKEY` SpiderMonkey embedding and Host integration | `cavetto-spidermonkey` (L4-adapter) |
| `DOM-SCN` Scene & Rendering | `CMP-UI-MUTATION` cavetto-scene-mutation crate | `cavetto-scene-mutation` (L1-primitives) |
| `DOM-SCN` Scene & Rendering | `CMP-HOST-RENDERER` cavetto-gpui-host-renderer Renderer Crate | `cavetto-gpui-host-renderer` (L4-adapter)、`cavetto-dev-host` (L6-dev-composition) |
| `DOM-SCN` Scene & Rendering | `CMP-MOTION-ENGINE` cavetto-motion Engine crate (M1) | `cavetto-motion` (L1-primitives) |
| `DOM-INP` Input & Event | `CMP-EVENT-BRIDGE` Bidirectional GPUI-to-SpiderMonkey Event Bridge | —（文档/契约型 Component） |
| `DOM-DEV` Development Runtime | `CMP-AGENT-RUNTIME` cavetto-dev-runtime Core Library | `cavetto-dev-runtime` (L5-devtools) |
| `DOM-DEV` Development Runtime | `CMP-REDUX-DEVTOOLS-ADAPTER` Cavetto First-Party Redux Toolkit DevTools Adapter | `@cavetto/devtools-redux` (L5-devtools)、`@cavetto/app-settings-redux` (L6-dev-composition) |
| `DOM-DEV` Development Runtime | `CMP-APP-UPDATE-MANAGER` Cavetto Application Update Manager | —（文档/契约型 Component） |
| `DOM-OBS` Observability & Evidence | `CMP-EVIDENCE-STORE` SQLite Persistent Evidence Store | `cavetto-evidence-store` (L1-primitives) |
| `DOM-IFC` Developer Interface | `CMP-CLI-MCP-SDK` cavetto-dev CLI, MCP Server & Test SDK | `cavetto-dev-cli` (L5-devtools)、`cavetto-dev-mcp` (L5-devtools)、`cavetto-test-sdk` (L5-devtools)、`@cavetto/test-sdk` (L5-devtools) |
| `DOM-PLT` Platform & Benchmark | `CMP-PLATFORM-NATIVE` Native Cavetto Benchmark Runner | `cavetto-bench-core` (L6-bench-composition)、`cavetto-bench-runner` (L6-bench-composition) |
| `DOM-PLT` Platform & Benchmark | `CMP-PLATFORM-WEB` Web/WASM SpiderMonkey & gpui_web Runner | `cavetto-bench-web` (L6-bench-composition)、`cavetto-gpui-web-host` (L6-prod-composition) |
| `DOM-PLT` Platform & Benchmark | `CMP-PLATFORM-MOBILE` iOS gpui_ios and Cavetto Android GPUI Runners | `cavetto-gpui-android-backend` (L4-adapter)、`cavetto-bench-android` (L6-bench-composition)、`cavetto-dev-host-android` (L6-dev-composition) |
| `DOM-PLT` Platform & Benchmark | `CMP-CI-TOOLS` Build, Packaging, Matrix & Docs Tools | —（文档/契约型 Component） |
| `DOM-UIK` Cavetto UI Kit & Components | `CMP-UIK-UPSTREAM` shadcn/ui Upstream Reference | —（文档/契约型 Component） |
| `DOM-UIK` Cavetto UI Kit & Components | `CMP-UIK-DESIGN` Cavetto UI Kit Design System | `@cavetto/ui-kit` (L3-core) |
| `DOM-UIK` Cavetto UI Kit & Components | `CMP-UIK-PRIMITIVES` GPUI Native UI Primitive Contracts | —（文档/契约型 Component） |
| `DOM-UIK` Cavetto UI Kit & Components | `CMP-UIK-COMPONENTS` Cavetto UI Kit Components | `@cavetto/app-settings-solid` (app)、`@cavetto/app-uikit-showcase` (app) |
| `DOM-UIK` Cavetto UI Kit & Components | `CMP-UIK-REGISTRY` Cavetto UI Kit Registry | —（文档/契约型 Component） |
| `DOM-UIK` Cavetto UI Kit & Components | `CMP-UIK-CONFORMANCE` Cavetto UI Kit Conformance Suite | —（文档/契约型 Component） |
| `DOM-CAP` Platform Capabilities, Permissions & Network Gateway | `CMP-CAPABILITY-GATEWAY` cavetto-capability-gateway crate | `cavetto-capability-gateway` (L2-services) |
| `DOM-CAP` Platform Capabilities, Permissions & Network Gateway | `CMP-HOST-FILES` Host File & WebDAV Provider | `cavetto-host-files` (L2-services) |
| `DOM-CAP` Platform Capabilities, Permissions & Network Gateway | `CMP-HOST-BOOKS` Host E-book Parser Provider | `cavetto-host-books` (L2-services) |
| `DOM-CAP` Platform Capabilities, Permissions & Network Gateway | `CMP-HOST-IMAGES` Host Image Processing Provider | `cavetto-host-images` (L2-services) |
| `DOM-CAP` Platform Capabilities, Permissions & Network Gateway | `CMP-HOST-VIDEO` Host Video & Remote Media Provider | `cavetto-host-video` (L2-services) |
| `DOM-CAP` Platform Capabilities, Permissions & Network Gateway | `CMP-HOST-FEEDS` Host Feed & Subscription Provider | `cavetto-host-feeds` (L2-services) |
| `DOM-CAP` Platform Capabilities, Permissions & Network Gateway | `CMP-HOST-HOME` Host Home Layout Provider | `cavetto-host-home` (L2-services) |
| `DOM-CAP` Platform Capabilities, Permissions & Network Gateway | `CMP-PLATFORM-CORE` cavetto-platform-core crate | `cavetto-platform-core` (L1-primitives) |
| `DOM-ECO` In-Program Application Ecosystem | `CMP-CAVETTO-CORE` cavetto-core | `cavetto-core` (L3-core) |
| `DOM-ECO` In-Program Application Ecosystem | `CMP-FOUNDATION` Cavetto Reading desk applications | `cavetto-foundation` (app) |
| `DOM-ECO` In-Program Application Ecosystem | `CMP-FOUNDATION-APPS` Bundled Foundation Shell and workspace applications | `cavetto-foundation-host` (L6-prod-composition)、`@cavetto/app-foundation` (app) |
| `DOM-ECO` In-Program Application Ecosystem | `CMP-CAVETTO-INSTALL` Package trust and signed Foundation installation | `cavetto-install` (L1-primitives) |

### 3.2 分层单元清单（自动生成，请勿手改）

| 层级 | 类型 | 单元路径 | 包名 | 归属域 | Component | 规范文档 | 内部依赖（normal） | 合规状态 |
|---|---|---|---|---|---|---|---|---|
| `L1-primitives` | Rust | [`crates/cavetto-evidence-store`](../crates/cavetto-evidence-store) | `cavetto-evidence-store` | `DOM-OBS` | `CMP-EVIDENCE-STORE` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md)、[`FTR-TST-009-visual-regression-testing.md`](../docs/product/features/FTR-TST-009-visual-regression-testing.md) | — | 合规 |
| `L1-primitives` | Rust | [`crates/cavetto-install`](../crates/cavetto-install) | `cavetto-install` | `DOM-ECO` | `CMP-CAVETTO-INSTALL` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | — | 合规 |
| `L1-primitives` | Rust | [`crates/cavetto-motion`](../crates/cavetto-motion) | `cavetto-motion` | `DOM-SCN` | `CMP-MOTION-ENGINE` | [`motion.md`](../docs/specs/motion.md) | `cavetto-platform-core` | 合规 |
| `L1-primitives` | Rust | [`crates/cavetto-platform-core`](../crates/cavetto-platform-core) | `cavetto-platform-core` | `DOM-CAP` | `CMP-PLATFORM-CORE` | [`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L1-primitives` | Rust | [`crates/cavetto-scene-mutation`](../crates/cavetto-scene-mutation) | `cavetto-scene-mutation` | `DOM-SCN` | `CMP-UI-MUTATION` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md)、[`scene-and-host.md`](../docs/specs/scene-and-host.md)、[`gpui-backend.md`](../docs/specs/gpui-backend.md) | `cavetto-motion` | 合规 |
| `L2-services` | Rust | [`crates/cavetto-capability-gateway`](../crates/cavetto-capability-gateway) | `cavetto-capability-gateway` | `DOM-CAP` | `CMP-CAPABILITY-GATEWAY` | [`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | `cavetto-evidence-store`, `cavetto-platform-core` | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-books`](../crates/cavetto-host-books) | `cavetto-host-books` | `DOM-CAP` | `CMP-HOST-BOOKS` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-feeds`](../crates/cavetto-host-feeds) | `cavetto-host-feeds` | `DOM-CAP` | `CMP-HOST-FEEDS` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-files`](../crates/cavetto-host-files) | `cavetto-host-files` | `DOM-CAP` | `CMP-HOST-FILES` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-home`](../crates/cavetto-host-home) | `cavetto-host-home` | `DOM-CAP` | `CMP-HOST-HOME` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-images`](../crates/cavetto-host-images) | `cavetto-host-images` | `DOM-CAP` | `CMP-HOST-IMAGES` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-video`](../crates/cavetto-host-video) | `cavetto-host-video` | `DOM-CAP` | `CMP-HOST-VIDEO` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L3-core` | Rust | [`crates/cavetto-core`](../crates/cavetto-core) | `cavetto-core` | `DOM-ECO` | `CMP-CAVETTO-CORE` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | `cavetto-capability-gateway`, `cavetto-install`, `cavetto-scene-mutation` | 合规 |
| `L3-core` | JS/TS | [`packages/ui-kit`](../packages/ui-kit) | `@cavetto/ui-kit` | `DOM-UIK` | `CMP-UIK-DESIGN` | [`README.md`](../docs/ui-kit/README.md)、[`TOKENS.md`](../docs/design-system/TOKENS.md) | `@cavetto/shared-scene` | 合规 |
| `L3-core` | JS/TS | [`renderers`](../renderers) | `@cavetto/renderer-solid` | `DOM-FRM` | `CMP-SOLID-ADAPTER` | [`scene-and-host.md`](../docs/specs/scene-and-host.md) | `@cavetto/shared-scene` | 合规 |
| `L3-core` | JS/TS | [`shared`](../shared) | `@cavetto/shared-scene` | `DOM-FRM` | `CMP-SHARED-SCENE` | [`scene-and-host.md`](../docs/specs/scene-and-host.md)、[`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md) | — | 合规 |
| `L4-adapter` | Rust | [`crates/cavetto-gpui-android-backend`](../crates/cavetto-gpui-android-backend) | `cavetto-gpui-android-backend` | `DOM-PLT` | `CMP-PLATFORM-MOBILE` | [`gpui-backend.md`](../docs/specs/gpui-backend.md) | — | 合规 |
| `L4-adapter` | Rust | [`crates/cavetto-gpui-host-renderer`](../crates/cavetto-gpui-host-renderer) | `cavetto-gpui-host-renderer` | `DOM-SCN` | `CMP-HOST-RENDERER` | [`scene-and-host.md`](../docs/specs/scene-and-host.md)、[`gpui-backend.md`](../docs/specs/gpui-backend.md)、[`FTR-TST-009-visual-regression-testing.md`](../docs/product/features/FTR-TST-009-visual-regression-testing.md) | `cavetto-motion`, `cavetto-platform-core`, `cavetto-scene-mutation` | 合规 |
| `L4-adapter` | Rust | [`crates/cavetto-spidermonkey`](../crates/cavetto-spidermonkey) | `cavetto-spidermonkey` | `DOM-FRM` | `CMP-CAVETTO-SPIDERMONKEY` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md)、[`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md)、[`node-compat.md`](../docs/specs/node-compat.md) | `cavetto-capability-gateway`, `cavetto-core`, `cavetto-evidence-store`, `cavetto-scene-mutation` | 合规 |
| `L5-devtools` | Rust | [`crates/cavetto-dev-cli`](../crates/cavetto-dev-cli) | `cavetto-dev-cli` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | [`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md)、[`FTR-ECO-004-signed-install.md`](../docs/product/features/FTR-ECO-004-signed-install.md) | `cavetto-install` | 合规 |
| `L5-devtools` | Rust | [`crates/cavetto-dev-mcp`](../crates/cavetto-dev-mcp) | `cavetto-dev-mcp` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | [`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md) | `cavetto-dev-runtime` | 合规 |
| `L5-devtools` | Rust | [`crates/cavetto-dev-runtime`](../crates/cavetto-dev-runtime) | `cavetto-dev-runtime` | `DOM-DEV` | `CMP-AGENT-RUNTIME` | [`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md)、[`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md) | `cavetto-capability-gateway`, `cavetto-evidence-store`, `cavetto-motion`, `cavetto-platform-core`, `cavetto-scene-mutation` | 合规 |
| `L5-devtools` | Rust | [`crates/cavetto-test-sdk`](../crates/cavetto-test-sdk) | `cavetto-test-sdk` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md)、[`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md) | `cavetto-dev-runtime` | 合规 |
| `L5-devtools` | JS/TS | [`packages/cavetto-devtools-redux`](../packages/cavetto-devtools-redux) | `@cavetto/devtools-redux` | `DOM-DEV` | `CMP-REDUX-DEVTOOLS-ADAPTER` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md) | `@cavetto/shared-scene` | 合规 |
| `L5-devtools` | JS/TS | [`packages/cavetto-test-sdk`](../packages/cavetto-test-sdk) | `@cavetto/test-sdk` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md)、[`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md) | — | 合规 |
| `L6-bench-composition` | Rust | [`crates/cavetto-bench-android`](../crates/cavetto-bench-android) | `cavetto-bench-android` | `DOM-PLT` | `CMP-PLATFORM-MOBILE` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md)、[`gpui-backend.md`](../docs/specs/gpui-backend.md) | `cavetto-bench-core`, `cavetto-gpui-android-backend` | 合规 |
| `L6-bench-composition` | Rust | [`crates/cavetto-bench-core`](../crates/cavetto-bench-core) | `cavetto-bench-core` | `DOM-PLT` | `CMP-PLATFORM-NATIVE` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md) | `cavetto-gpui-host-renderer`, `cavetto-scene-mutation`, `cavetto-spidermonkey` | 合规 |
| `L6-bench-composition` | Rust | [`crates/cavetto-bench-runner`](../crates/cavetto-bench-runner) | `cavetto-bench-runner` | `DOM-PLT` | `CMP-PLATFORM-NATIVE` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md) | `cavetto-bench-core` | 合规 |
| `L6-bench-composition` | Rust | [`crates/cavetto-bench-web`](../crates/cavetto-bench-web) | `cavetto-bench-web` | `DOM-PLT` | `CMP-PLATFORM-WEB` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md) | `cavetto-gpui-host-renderer`, `cavetto-scene-mutation` | 合规 |
| `L6-dev-composition` | JS/TS | [`apps/settings-redux`](../apps/settings-redux) | `@cavetto/app-settings-redux` | `DOM-DEV` | `CMP-REDUX-DEVTOOLS-ADAPTER` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md) | `@cavetto/devtools-redux`, `@cavetto/renderer-solid`, `@cavetto/shared-scene`, `@cavetto/ui-kit` | 合规 |
| `L6-dev-composition` | Rust | [`crates/cavetto-dev-host`](../crates/cavetto-dev-host) | `cavetto-dev-host` | `DOM-SCN` | `CMP-HOST-RENDERER` | [`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md)、[`scene-and-host.md`](../docs/specs/scene-and-host.md) | `cavetto-capability-gateway`, `cavetto-dev-mcp`, `cavetto-dev-runtime`, `cavetto-evidence-store`, `cavetto-foundation-host`, `cavetto-gpui-host-renderer`, `cavetto-install`, `cavetto-motion`, `cavetto-scene-mutation`, `cavetto-spidermonkey` | 合规 |
| `L6-dev-composition` | Rust | [`crates/cavetto-dev-host-android`](../crates/cavetto-dev-host-android) | `cavetto-dev-host-android` | `DOM-PLT` | `CMP-PLATFORM-MOBILE` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md)、[`gpui-backend.md`](../docs/specs/gpui-backend.md) | `cavetto-dev-host`, `cavetto-gpui-android-backend`, `cavetto-gpui-host-renderer`, `cavetto-scene-mutation` | 合规 |
| `L6-prod-composition` | Rust | [`crates/cavetto-foundation-host`](../crates/cavetto-foundation-host) | `cavetto-foundation-host` | `DOM-ECO` | `CMP-FOUNDATION-APPS` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`runtime-and-core.md`](../docs/specs/runtime-and-core.md)、[`FTR-ECO-003-article-save.md`](../docs/product/features/FTR-ECO-003-article-save.md) | `cavetto-core`, `cavetto-host-books`, `cavetto-host-feeds`, `cavetto-host-home`, `cavetto-host-images`, `cavetto-host-video`, `cavetto-scene-mutation`, `cavetto-spidermonkey` | 合规 |
| `L6-prod-composition` | Rust | [`crates/cavetto-gpui-web-host`](../crates/cavetto-gpui-web-host) | `cavetto-gpui-web-host` | `DOM-PLT` | `CMP-PLATFORM-WEB` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | `cavetto-gpui-host-renderer`, `cavetto-motion`, `cavetto-scene-mutation` | 合规 |
| `app` | Rust | [`apps/foundation`](../apps/foundation) | `cavetto-foundation` | `DOM-ECO` | `CMP-FOUNDATION` | [`FTR-ECO-003-article-save.md`](../docs/product/features/FTR-ECO-003-article-save.md)、[`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | `cavetto-core`, `cavetto-host-feeds` | 合规 |
| `app` | JS/TS | [`apps/foundation`](../apps/foundation) | `@cavetto/app-foundation` | `DOM-ECO` | `CMP-FOUNDATION-APPS` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`FTR-ECO-003-article-save.md`](../docs/product/features/FTR-ECO-003-article-save.md)、[`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | `@cavetto/renderer-solid`, `@cavetto/shared-scene`, `@cavetto/ui-kit` | 合规 |
| `app` | JS/TS | [`apps/settings-solid`](../apps/settings-solid) | `@cavetto/app-settings-solid` | `DOM-UIK` | `CMP-UIK-COMPONENTS` | [`README.md`](../docs/ui-kit/README.md) | `@cavetto/renderer-solid`, `@cavetto/shared-scene`, `@cavetto/ui-kit` | 合规 |
| `app` | JS/TS | [`apps/solid`](../apps/solid) | `@cavetto/app-solid` | `DOM-FRM` | `CMP-SOLID-ADAPTER` | [`scene-and-host.md`](../docs/specs/scene-and-host.md) | `@cavetto/renderer-solid`, `@cavetto/shared-scene` | 合规 |
| `app` | JS/TS | [`apps/uikit-showcase`](../apps/uikit-showcase) | `@cavetto/app-uikit-showcase` | `DOM-UIK` | `CMP-UIK-COMPONENTS` | [`README.md`](../docs/ui-kit/README.md) | `@cavetto/renderer-solid`, `@cavetto/shared-scene`, `@cavetto/ui-kit` | 合规 |

### 3.3 已登记的待清理违规（自动生成）

| ID | 来源 | 依赖类型 | 目标 | 违反不变式 | 裁决 | 清理 Issue | 到期 | 原因 |
|---|---|---|---|---|---|---|---|---|

### 3.4 唯一获批的 GPUI 上游补丁例外（I2 / A13，自动生成）

- 例外 ID：`EX-GPUI-UPSTREAM`；范围：仅限 L4-adapter 的 UI 后端适配器
- 上游基线：Zed GPUI v1.30.2；维护方式：Cavetto 维护的固定下游补丁集
- 受控清单：[`tools/upstream/gpui.toml`](../tools/upstream/gpui.toml) (`sha256:a2315697eace…`)
- 受控补丁脚本（内容哈希已锁定，禁止静默变更）：[`patch_zed_android.py`](../tools/patch_zed_android.py)、[`patch_zed_apple_present.py`](../tools/patch_zed_apple_present.py)、[`patch_zed_compositor.py`](../tools/patch_zed_compositor.py)、[`patch_zed_macos.py`](../tools/patch_zed_macos.py)、[`patch_zed_segmenter.py`](../tools/patch_zed_segmenter.py)
- 评审规则：任何补丁脚本内容或脚本集合的变更都必须同步更新本记录与哈希，并经显式架构评审；CI 阻止静默变更。
- 退出条件：当上游公开能力或替代 UI 后端覆盖合成层、2D 变换与滤镜后，评估缩减或退出该例外。

<!-- END GENERATED: ARCH_MODEL -->

> **文件架构补充（非 Rust/npm 单元）**：[shared/](../shared/)（`scene.js` 协议 JS 端）与 [renderers/](../renderers/)（[Solid 2](specs/scene-and-host.md) universal renderer）构成 JSX 应用的 JS 侧运行时；[packages/ui-kit/](../packages/ui-kit/) 提供基于 Host 原语的组件与设计 tokens；[platforms/](../platforms/) 承载 Android Gradle 壳与 Web 运行时胶水代码；[tools/](../tools/) 承载构建、验证、E2E 与尚待收拢边界的 Node.js 兼容实现（[node-compat.md](specs/node-compat.md)）；[schemas/](../schemas/) 存放版本化 JSON Schema；[benchmarks/](../benchmarks/) 与 [docs/evidence/](evidence/) 仅保存测量与历史证据。

---

## 4. 核心运行时执行流（现行实现）

### 4.1 宿主、应用与开发控制全景

**应用决定业务状态，Rust [Scene](../crates/cavetto-scene-mutation/src/lib.rs::Scene) 保存已提交的界面结构，GPUI Host 负责实际交互与呈现，Dev Runtime 观察并控制同一个运行目标。**

```mermaid
%%{init: {"flowchart": {"htmlLabels": false, "curve": "linear"}}}%%
flowchart TB
  App("`**应用与 UI Kit**
组件、状态、监听器`") --> Solid("`**Solid 2 · JavaScript**
通用渲染器与 JS 节点`")
  Solid -->|Mutation 批次| Scene("`**Rust Scene**
原子提交 revision`")
  Scene -->|结构与属性| Host("`**GPUI Host**
布局、命中、绘制`")
  Scene -->|动画指令| Motion("`**Motion**
时钟与轨道`")
  Motion -->|本帧有效值| Host
  Host -->|HostEvent| Solid
  Clients("`**CLI · MCP · Test SDK**`") --> DevRuntime("`**Dev Runtime**
会话、操作、测试控制`")
  DevRuntime -.->|HostDriver 观察与控制| Host
  DevRuntime -.->|调试与检查| Solid
  DevRuntime -->|受控请求| Gateway("`**能力与网络网关**
授权、平台服务`")
  DevRuntime -->|记录与查询| Evidence[("`**Evidence Store**
SQLite 与制品`")]
  Gateway -.->|审计| Evidence
  classDef app fill:#e2ebf5,stroke:#607e9d,color:#192f48
  classDef host fill:#e1eee5,stroke:#5f826a,color:#193727
  classDef dev fill:#f9ead9,stroke:#b27e50,color:#49311d
  class App,Solid app
  class Scene,Host,Motion,Gateway host
  class Clients,DevRuntime,Evidence dev
```

- **现行与待收敛边界**：上层 JS 应用经 SolidJS（TSX）→ `shared/scene.js` → `cavetto-spidermonkey` → `cavetto-scene-mutation` → `cavetto-gpui-host-renderer` 渲染。生产工作区由 L6 `cavetto-foundation-host` 组装 Shell、Feed Reader、Staging Board、File Manager、Home、Images、Books 与 Video 八个 SolidJS 应用；L2/Host crates 复用存储、WebDAV、图片、电子书、视频、Feed 与 Home 状态能力。过渡性 `cavetto-desktop-host` 与 `apps/desktop/tests` 已删除，`retiring_ui` 冻结记录已清空；所有上层 UI 只使用 SolidJS 编写，架构校验器禁止新增 Rust/GPUI 上层应用视图。[Reading desk](../crates/cavetto-dev-host/examples/core_desktop.rs) 与渲染器响应性集成测试已迁入 L6 开发宿主 `cavetto-dev-host`，L4 不再反向依赖上层 app（EX-004 已清理）。

### 4.2 一次点击到一帧的线程、事务与动画边界

GPUI UI 线程负责命中与绘制，Host 工作线程协调事件与快照发布，[SpiderMonkey](specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) 实例在各自执行所有者内运行 JS 监听器、Promise jobs 与 `__cavettoCheckpoint`，一次性提交 [Mutation](../crates/cavetto-scene-mutation/src/lib.rs::Mutation::Create) 批次（失败时整体保留旧 revision，JS 副作用不自动回滚）。实时动画由 Host 逐帧采样 [Motion](../crates/cavetto-motion/src/lib.rs) 轨道，不每帧往返 JS。

```mermaid
sequenceDiagram
  participant Window as GPUI 窗口
  participant Worker as Host 工作线程
  participant App as SpiderMonkey 实例
  participant Scene as Rust Scene
  participant Shared as 共享状态
  Window->>Worker: 命中 → DispatchEvents
  Worker->>App: Core / Workspace 分发至 JS 监听器
  App->>App: Promise jobs 与 checkpoint
  App->>Scene: 刷新 Solid 并提交 Mutation 批次
  alt 非空批次全部成功
    Scene-->>Worker: 返回已提交的新 revision
  else 空批次或解码失败
    Scene-->>Worker: 保持或回退至上次已提交 revision
  end
  opt 分发成功
    Worker->>Shared: 发布已提交的 Scene 快照
    Worker-->>Window: 唤醒 UI
    Shared-->>Window: 提供最新已提交的 Scene
    Window->>Window: 采样 Motion、布局与绘制
    Window->>Shared: 记录帧、几何、焦点与版本
  end
```

- 证据读取必须区分「已分发」「已提交」与「已绘制」，跨重载与动画帧断言需核对 generation、revision 与帧标识（详见 [scene-and-host.md](specs/scene-and-host.md)）。

### 4.3 六平台执行分叉

**原生路径**在进程内通过 SpiderMonkey 工作线程提交 [`SharedHostState`](specs/gpui-backend.md) 并经 [`RootHostView`](../crates/cavetto-gpui-host-renderer/src/backend.rs::RootHostView::render) 渲染；**Web 路径**在浏览器 Worker 中运行 SpiderMonkey WASI，将批次消息发回浏览器主线程上的 `gpui_web` WASM 执行提交与绘制（Windows ARM64 与 Android armeabi-v7a 仍标记为 unsupported，真机 iOS/Android 与独立 Safari 仍属待实测范围）。

```mermaid
%%{init: {"flowchart": {"htmlLabels": false, "curve": "linear"}}}%%
flowchart TB
  Build("`**JSX → JS Bundle**`") --> NativeVM("`**原生 · JS 工作线程**
SpiderMonkey`")
  Build --> WebWorker("`**Web · 应用 Worker**
SpiderMonkey WASI`")
  NativeVM -->|进程内回调| NativeScene("`**Rust Scene 提交**
SharedHostState`")
  WebWorker -->|批次消息| WebScene("`**浏览器主线程 · Rust WASM**
cavetto_web_commit_batch`")
  NativeScene --> RootHostView("`**RootHostView**
render_scene_tree`")
  WebScene --> WebHost("`**Web Host**
render_scene_tree`")
  RootHostView --> Desktop("`**桌面 GPUI**
Windows / Linux / macOS`")
  RootHostView --> iOS("`**iOS**
gpui_ios`")
  RootHostView --> Android("`**Android**
cavetto-gpui-android-backend`")
  WebHost --> Browser("`**Web**
gpui_web`")
  classDef native fill:#e1eee5,stroke:#5f826a,color:#193727
  classDef web fill:#e2ebf5,stroke:#607e9d,color:#192f48
  class NativeVM,NativeScene,RootHostView,Desktop,iOS,Android native
  class WebWorker,WebScene,WebHost,Browser web
```

### 4.4 平台能力与权限网关

`capability.invoke` 与 `capability.network.request` 均经 [Capability Gateway](../crates/cavetto-capability-gateway/src/lib.rs) 核验主体的动态权限、资源范围、[代次](specs/runtime-and-core.md)与平台可用性（OS 许可不自动授予应用权限；网络请求逐跳检查目标）；[AppGateway](../crates/cavetto-capability-gateway/src/app_gateway.rs::AppGateway) 为各安装维护独立授权与撤销边界。**普通 App 与基础 App（内置 [Shell/Skin](specs/runtime-and-core.md)、文件、阅读器、看板等）权限模型完全平权**——基础 App 不享有特殊的 Core 私有权限或免授权通道，仅在当前产品与生态设计中承担更多默认工作流与可复用职责。详细契约见 [capability-and-platform.md](specs/capability-and-platform.md)。

### 4.5 多应用协调、交互与三空间存储

- **身份与生命周期（[`cavetto-core`](specs/runtime-and-core.md)）**：将稳定应用身份（Application）、本地安装（Installation/Release）、执行代次（[Generation](specs/runtime-and-core.md)）、挂载呈现（[Presentation](../crates/cavetto-core/src/presentation.rs::Presentation)）与提供方任务（Task）解耦；切换 Shell/Skin 或重载时只废弃旧代次与挂载捕获，不连带破坏上游数据。
- **[三空间存储](specs/runtime-and-core.md)容器（`System` / [`App Sandbox`](specs/runtime-and-core.md) / [`Cavetto Home`](specs/runtime-and-core.md)）**：[storage.rs](../crates/cavetto-core/src/storage.rs::StorageSpaces) 隔离系统控制数据、按应用摘要隔离的私有沙箱与独立于应用安装周期的用户个人文件区；分级卸载（`RetainAppData` / `DeleteAppData` / `CleanupScope`）永不删除 `Cavetto Home`，宿主机目录同步（[`storage.sync`](specs/runtime-and-core.md)）明确延后并在全平台返回 [`UNSUPPORTED_CAPABILITY`](specs/dev-runtime-control-plane.md)。 Provider 业务数据必须位于 App Sandbox `business/`、可再生缓存位于 `cache/`，小型 KV 走 `storage.app`，用户文件位于 `Cavetto Home`，开发证据位于独立 `cavetto-evidence-store`；不得在应用或宿主适配器另造数据库/缓存层。
- **可替换 UI 后端边界（已接受长期方向）**：详见 [gpui-backend.md](specs/gpui-backend.md)，遵循统一绘制语义、共享计算、原生渲染、后端自治原则；第三方引擎只走官方公开 API，唯一获批例外是 §3.4 的 GPUI 下游补丁集。

### 4.6 跨子系统耦合矩阵（全局决策大局观）

做跨模块决策时，禁止只看当前 1 份规范，必须按本表核对联动不变量：

| 变更焦点 | 必须联动的邻居子系统 | 跨系统核心不变量 |
|---|---|---|
| `Generation` / 热重载 / 卸载 | `Capability Gateway` + `Scene` + `DevTools` | 代次切换使旧租约、旧句柄、旧暂停栈帧与旧挂载定位器同时失效；未准备完的 Candidate 保留旧代次 |
| `Scene` Mutation / 节点 / 几何 | `Solid Renderer` + `Motion` + `GPUI Host` + `DevTools` | `revision` 原子递增；内部数字 ID 不跨代次；2D 变换同步更新逆变换命中与语义边界 |
| `Motion` 轨道 / 时钟 / 过渡 | `Scene` + `GPUI Host` + `Evidence/Replay` | Host 逐帧采样不每帧往返 JS；[`MotionSpec`](specs/motion.md) 预期与 [`PresentationSnapshot`](../crates/cavetto-motion/src/inspector.rs::PresentationSnapshot) 实测严格分离 |
| `Capability` / [`NetworkGateway`](../crates/cavetto-capability-gateway/src/network.rs::NetworkGateway::redact_url) | `Core` + `Platform Core` + [`Evidence Store`](specs/evidence-replay-and-testing.md) | 应用授权 ≠ OS 权限；重定向逐跳复验防 SSRF；撤销立即停采集并释放句柄；脱敏写审计库 |
| `DevTools` 干预 / 暂停 / 录制 | `SpiderMonkey` + `Scene` + `Evidence Store` | 单一目标控制面；干预必写溯源否则拒执行；WASI 暂停调试 fail-closed `UNSUPPORTED_CAPABILITY`；真实 GUI 必须走 Host 输入 |

---

## 5. 递归导航与变更校验

从[全局功能地图](FEATURE_MAP.zh-CN.md)按操作定位功能 ID，再按本页 §3 的模块清单反查分层与契约。地图和架构清单共用产品目录和模块元数据，均由 `tools/docs_catalog.py --generate` 更新。

从全局到局部定位任意模块、契约或改动影响时，按以下四层递归下钻：

1. **L0 方向与大局观**：读 [AGENTS.md](../AGENTS.md) 与本文第 1、2、4.6 节，确认不越过不变式与跨系统耦合边界。
2. **L1 全链路追溯**：运行 [`docs_catalog.py`](../tools/docs_catalog.py::query_trace)（`python3 tools/docs_catalog.py --trace <名字、ID、文件、符号或 PR#/Commit>`，或 `--context <ID>` / `--impact <ID>`），一次性拉出「名字/别名 → Feature → Contract/耦合 → Component → 代码符号 → 测试 → PR/Commit 历史」（覆盖 [UI Kit](ui-kit/README.md) 与 [Reading desk](product/features/FTR-ECO-001-reading-desk.md) 等全部领域）。
3. **L2 架构单元**：查看目标 crate/包清单（`Cargo.toml [package.metadata.cavetto]` 或 `package.json`）与对应 [docs/specs/](specs) 顶部耦合块。
4. **L3 验证与证据**：按变更边界选择对应检查；所有架构、目录、契约、代码引用与链接改动均须通过：

```sh
python3 tools/docs_catalog.py --check
python3 -m unittest discover -s tools/tests -v
```

> 历史 PR 演进核查归档于 [ARCHITECTURE_PR_REVIEW.zh-CN.md](evidence/ARCHITECTURE_PR_REVIEW.zh-CN.md)；已退役引擎（Hermes）设计与旧评测仅保留在 [benchmarks/results/](../benchmarks/results/README.md) 与 [docs/archive/](archive/) 作历史对照，不参与现行架构判断。
