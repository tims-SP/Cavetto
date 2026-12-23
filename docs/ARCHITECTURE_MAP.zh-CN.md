# Cavetto 架构总览（全局入口）

> 本文是现行全局架构入口。机器可读的单元状态见 [架构策略](architecture-policy.json) 和[产品目录](product/catalog.json)。

> 依据 [AGENTS.md](../AGENTS.md) 检查分层、依赖与执行模型。历史运行记录只能支持对应版本的结论。各端安装、交互和正式交付需要独立证据。

---

## 1. 由方向推导的架构不变式

以下不变式直接派生自 [AGENTS.md](../AGENTS.md)，机器可执行部分沉淀在 [architecture-policy.json](architecture-policy.json) 并由 `python3 tools/docs_catalog.py --check` 强制校验：

| 编号 | 不变式 | 方向出处（AGENTS.md） |
|---|---|---|
| **I1** | **应用和 [Core](../crates/cavetto-core/src/lib.rs::Core) 通过自有契约交互**。保留 Host、Scene、SDK 与能力接口，禁止向应用暴露 [SpiderMonkey](specs/runtime-and-core.md) 或 Rune 的内部类型。 | 应用和核心不依赖第三方引擎 |
| **I2** | **第三方引擎只走官方公开 API**。工作区使用[固定的 Rune 依赖](specs/rune-backend.md)，核验提交、实际来源和传递依赖。禁止分叉、私有接口或侵入式补丁。 | 第三方集成边界 |
| **I3** | **宿主能力与应用行为分离**。应用只能经 Capability Gateway 与动态权限获得平台能力；Core 负责协调，不持有业务状态。 | Application ecosystem：宿主能力与应用自有行为分开 |
| **I4** | **每个宿主实例持有一个 [CavettoRuntime](specs/dev-runtime-control-plane.md)，工具连接不改变应用生命周期**。 | Agent-first |
| **I5** | **每种能力只保留一条现行实现路径**。上层界面使用 SolidJS。旧实现仅保留必要的历史证据。 | 单一现行实现 |
| **I6** | **依赖单向且实现细节在组装入口接线**。依赖只能从上层指向下层；引擎、UI 后端与平台适配只在 `L6` 组装入口接线。 | Architectural evolvability：开闭原则与可替换边界 |
| **I7** | **只维护一份全局架构总览**，显式区分「现行实现 / 已接受方向 / 探索研究」，不累积竞争叙事。 | Architecture documentation |
| **I8** | Rust 库通用性与应用业务分离；机械检查不替代语义审查 | 核心执行流与边界不变式 · 依赖与组装 |

---


## 2. 分层架构与物理依赖边界

图中 `A --> B` 表示 A 层有单元依赖 B 层。各单元的实际依赖见 §3.2，允许范围见[架构策略](architecture-policy.json)。

```mermaid
%%{init: {"flowchart": {"htmlLabels": false, "curve": "linear"}}}%%
flowchart BT
  L1("`**L1 契约与原语**
control · platform-core · evidence-store · install · motion · scene-mutation`")
  L2("`**L2 宿主服务**
capability-gateway · host-files/books/images/video/feeds/home`")
  L3("`**L3 应用协调、运行时与 JS 共享层**
core · runtime · shared(scene/workload) · renderers/solid · packages/ui-kit`")
  L4("`**L4 可替换适配器**
JS 引擎 spidermonkey ｜ UI 后端 rune-host-renderer`")
  L5("`**L5 工具接入**
dev-mcp · test-sdk · dev-cli · JS SDK/DevTools`")
  L6("L6 组装入口")
  APP("`**App 应用层**
apps/foundation(Rust + TSX) · SolidJS(TSX) 应用`")

  L2 --> L1
  L3 --> L2
  L4 --> L3
  L5 --> L1
  L6 --> L3
  L6 --> L4
  L6 --> L5
  APP --> L3
```

**强约束规则**（由 `docs_catalog.py --check` 检查所有 `Cargo.toml` 与 `package.json` 对应的真实依赖/导入关系）：

- **第三方引擎隔离（I1 / I2）**。`L1`、`L2`、`L3`、`L5` 与 `App` 禁止直接依赖 Rune 或 `mozjs`。执行 [verify_rune_dependencies.py](../tools/verify_rune_dependencies.py::verify_graph) 核对锁定依赖图和渲染器的直接依赖。
- **依赖解析口径（G01）**：从每个 Cargo 清单解析 normal/dev/build 依赖、重命名（`package =`）、`workspace = true` 继承、`[target.'cfg(...)']` 条件与 optional/feature 门控；按六个目标配置（Linux、Windows、macOS、Android、iOS、Web/WASM）与 `default` / `all-features` 两种 feature 模式分别校验，并区分“清单声明的依赖图”与“按目标/特性解析后的活动边”。本仓库校验器不执行 Cargo，真实验证以 CI 的 `cargo metadata` 输出为补充。
- **JS/TS 真实导入（G03）**：每个 JS/TS 单元通过自身的 `package.json` `cavetto` 元数据登记层级；检查真实 `import`/`require` 边（相对路径与内部包名/子路径解析到文件）、循环依赖、跨层导入以及绕过 `js_public_entries` 公共入口的深层导入。
- **待清理违规必须显式登记（G06）**：任何历史遗留越界必须在 [architecture-policy.json](architecture-policy.json) 的 `known_violations` 中登记并关联清理 Issue、到期日与违反的不变式；新增未登记越界、已修复未删除的过期登记、或已过期的登记都会触发 CI 失败。待清理项的合并顺序与退出条件见 [ARCHITECTURE_CLEANUP_PLAN.zh-CN.md](ARCHITECTURE_CLEANUP_PLAN.zh-CN.md)。

### Rust 库通用性防回归（I8）

`docs_catalog.py --check` 与 `--generate` 复用 [Rust 边界检查](../tools/rust_boundary_check.py)，不新增并行流水线。原依赖规则不变；额外检查归一化的 normal/dev/build 声明路径是否到达 app，包括改名、workspace 继承、可选边和转接。不以 dev-only 名义豁免上层业务依赖。只读追踪继续可用，不能因已有违规而丢失定位入口。

源码检查遍历 Rust 单元内的 `.rs`（不扫描构建产物），忽略注释并区分普通/raw 字符串：只拒绝同一结构含 `subscriptions/saved/read/last_read/folders` 的已确认阅读状态组合，不禁单词，也不凭结构名定性；另拒绝成员 `.attrs` 字面键查取/修改和 `flag` 消费未登记的 `data-*` 键。日志、无解释透传及局部 map 不因此被拒。当前共享键分别对应 UI Kit 的 [Command](../packages/ui-kit/solid/collections.tsx::Command)、[Drawer](../packages/ui-kit/solid/overlays.tsx::Drawer)、[MessageScroller](../packages/ui-kit/solid/data_content.tsx::MessageScroller) 与 Rune 适配，不豁免所在文件或库；新增键须连同跨端契约审查。

[正反例专项](../tools/tests/test_rust_boundaries.py)用临时项目调用同一门禁。既有违规也会报出，不设存量或整库豁免。字段改名、动态键、别名数据流、宏展开、外部路径包隐藏依赖等未被完整分析；通过只证明这些机械规则未命中，不能证明所有语义通用，仍须读接口、生命周期与实际调用链。规则归工具层，业务迁移归所属 TS/TSX 应用；本专项不在检测器内实现业务，也不修改原业务库。

### 2.1 六端组装映射（按 Cargo 清单整理）

| 目标 | 组装单元 | 引擎 / UI 后端 / 平台分支 |
|---|---|---|
| Linux | `cavetto`、`cavetto-dev-host`、`cavetto-foundation-host` | [RuneUiBackend](../crates/cavetto-rune-host-renderer/src/backend.rs::RuneUiBackend) 负责桌面窗口。分别核对正式启动、开发控制、本地存储、输入与绘制。 |
| Windows | `cavetto-dev-host`、`cavetto-foundation-host` | 复用原生宿主。单独检查平台输入、路径、窗口事件与安装包。 |
| macOS | `cavetto-dev-host`、`cavetto-foundation-host` | 复用原生宿主。独立核对应用包、缩放、输入法和真机呈现。 |
| Android | [cavetto-dev-host-android](../crates/cavetto-dev-host-android/src/lib.rs)、`cavetto-foundation-host` | 核对 Activity、Surface、暂停和恢复、软键盘、APK 与 ABI。保留模拟器与真机区别。 |
| iOS | [cavetto-dev-host-ios](../crates/cavetto-dev-host/src/bin/cavetto-dev-host-ios.rs)、`cavetto-foundation-host` | 独立核对应用包、触摸、生命周期及系统权限。区分模拟器与设备构建。 |
| Web / WASM | `cavetto-rune-web-host`、`cavetto-web-bridge`、`cavetto-spidermonkey` | 应用在 WASI Worker 中运行，浏览器[主线程](../crates/cavetto-rune-web-host/src/page.rs::cavetto_web_start)负责 Rune 绘制与输入。开发桥和正式 Web 发布分别验收。 |

> 组装和验收范围见[平台矩阵](../tools/matrix_spec.json)，当前验证状态见[产品目录](product/catalog.json)。矩阵中的构建或运行目标不能作为通过证明。`cavetto-bench-core` 与各端基准入口独立采样，其结果仅适用于对应工作负载。

---

## 3. 系统组成、归属与合规状态

以下表格直接从各 crate 的 `[package.metadata.cavetto]`、各 npm 包的 `"cavetto"` 字段、[Cargo 工作区](../Cargo.toml) 及 [architecture-policy.json](architecture-policy.json) 生成。若要调整层级或依赖，请修改对应清单后运行 `python3 tools/docs_catalog.py --generate`。

<!-- BEGIN GENERATED: ARCH_MODEL -->

### 3.1 逻辑领域、Component 与物理单元映射（自动生成）

逻辑领域（Domain）与 Component 取自 [catalog.json](product/catalog.json)；物理单元取自各 `Cargo.toml` / `package.json` 的 cavetto 元数据。同一 Component 可对应多个物理单元。

| 逻辑领域 | Component | 物理单元（层级） |
|---|---|---|
| `DOM-FRM` Framework Runtime | `CMP-SHARED-SCENE` Shared JS Scene & Workload | `@cavetto/shared-scene` (L3-core) |
| `DOM-FRM` Framework Runtime | `CMP-SOLID-ADAPTER` SolidJS 2.0 Universal Renderer & App | `@cavetto/sdk` (L3-core)、`@cavetto/renderer-solid` (L3-core)、`@cavetto/app-solid` (app) |
| `DOM-FRM` Framework Runtime | `CMP-CAVETTO-SPIDERMONKEY` SpiderMonkey embedding and Host integration | `cavetto-spidermonkey` (L4-adapter) |
| `DOM-SCN` Scene & Rendering | `CMP-UI-MUTATION` cavetto-scene-mutation crate | `cavetto-scene-mutation` (L1-primitives) |
| `DOM-SCN` Scene & Rendering | `CMP-HOST-RENDERER` Cavetto Rune Host Renderer | `cavetto-rune-host-renderer` (L4-adapter)、`cavetto-dev-host` (L6) |
| `DOM-SCN` Scene & Rendering | `CMP-MOTION-ENGINE` cavetto-motion Engine crate (M1) | `cavetto-motion` (L1-primitives) |
| `DOM-INP` Input & Event | `CMP-EVENT-BRIDGE` Bidirectional Rune-to-SpiderMonkey Event Bridge | —（文档/契约型 Component） |
| `DOM-DEV` Development Runtime | `CMP-AGENT-RUNTIME` cavetto-runtime Core Library | `cavetto-runtime` (L3-core) |
| `DOM-DEV` Development Runtime | `CMP-REDUX-DEVTOOLS-ADAPTER` Cavetto First-Party Redux Toolkit DevTools Adapter | `@cavetto/devtools-redux` (L5)、`@cavetto/app-settings-redux` (L6) |
| `DOM-DEV` Development Runtime | `CMP-APP-UPDATE-MANAGER` Cavetto Application Update Manager | —（文档/契约型 Component） |
| `DOM-OBS` Observability & Evidence | `CMP-EVIDENCE-STORE` SQLite Persistent Evidence Store | `cavetto-evidence-store` (L1-primitives) |
| `DOM-IFC` Developer Interface | `CMP-CLI-MCP-SDK` cavetto-dev CLI, MCP Server & Test SDK | `cavetto-control` (L1-primitives)、`cavetto-dev-cli` (L5)、`cavetto-dev-mcp` (L5)、`cavetto-test-sdk` (L5)、`@cavetto/test-sdk` (L5) |
| `DOM-PLT` Platform & Benchmark | `CMP-PLATFORM-NATIVE` Native Cavetto Benchmark Runner | `cavetto-bench-core` (L6)、`cavetto-bench-runner` (L6) |
| `DOM-PLT` Platform & Benchmark | `CMP-PLATFORM-WEB` Web Preview with SpiderMonkey WASI Workers and Rune | `cavetto-bench-web` (L6)、`cavetto-rune-web-host` (L6) |
| `DOM-PLT` Platform & Benchmark | `CMP-PLATFORM-MOBILE` iOS and Android Host entry points | `cavetto-bench-android` (L6)、`cavetto-dev-host-android` (L6) |
| `DOM-PLT` Platform & Benchmark | `CMP-CI-TOOLS` Build, Packaging, Matrix & Docs Tools | —（文档/契约型 Component） |
| `DOM-UIK` Cavetto UI Kit & Components | `CMP-UIK-UPSTREAM` shadcn/ui Upstream Reference | —（文档/契约型 Component） |
| `DOM-UIK` Cavetto UI Kit & Components | `CMP-UIK-DESIGN` Cavetto UI Kit Design System | `@cavetto/ui-kit` (L3-core) |
| `DOM-UIK` Cavetto UI Kit & Components | `CMP-UIK-PRIMITIVES` Shared UI primitive contracts | —（文档/契约型 Component） |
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
| `DOM-ECO` In-Program Application Ecosystem | `CMP-CAVETTO-CORE` cavetto-core | `cavetto-core` (L3-core)、`cavetto-registry-client` (L3-core) |
| `DOM-ECO` In-Program Application Ecosystem | `CMP-FOUNDATION` Cavetto Reading desk applications | `cavetto-foundation` (app) |
| `DOM-ECO` In-Program Application Ecosystem | `CMP-FOUNDATION-APPS` Bundled Foundation Shell and workspace applications | `cavetto-foundation-host` (L6)、`@cavetto/app-foundation` (app) |
| `DOM-ECO` In-Program Application Ecosystem | `CMP-CAVETTO-INSTALL` Package trust and signed Foundation installation | `cavetto-install` (L1-primitives) |

### 3.2 分层单元清单（自动生成，请勿手改）

| 层级 | 类型 | 单元路径 | 包名 | 归属域 | Component | 规范文档 | 内部依赖（normal） | 合规状态 |
|---|---|---|---|---|---|---|---|---|
| `L1-primitives` | Rust | [`crates/cavetto-control`](../crates/cavetto-control) | `cavetto-control` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | [`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md) | — | 合规 |
| `L1-primitives` | Rust | [`crates/cavetto-evidence-store`](../crates/cavetto-evidence-store) | `cavetto-evidence-store` | `DOM-OBS` | `CMP-EVIDENCE-STORE` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md)、[`FTR-TST-009-visual-regression-testing.md`](../docs/product/features/FTR-TST-009-visual-regression-testing.md) | — | 合规 |
| `L1-primitives` | Rust | [`crates/cavetto-install`](../crates/cavetto-install) | `cavetto-install` | `DOM-ECO` | `CMP-CAVETTO-INSTALL` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | — | 合规 |
| `L1-primitives` | Rust | [`crates/cavetto-motion`](../crates/cavetto-motion) | `cavetto-motion` | `DOM-SCN` | `CMP-MOTION-ENGINE` | [`motion.md`](../docs/specs/motion.md) | `cavetto-platform-core` | 合规 |
| `L1-primitives` | Rust | [`crates/cavetto-platform-core`](../crates/cavetto-platform-core) | `cavetto-platform-core` | `DOM-CAP` | `CMP-PLATFORM-CORE` | [`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L1-primitives` | Rust | [`crates/cavetto-scene-mutation`](../crates/cavetto-scene-mutation) | `cavetto-scene-mutation` | `DOM-SCN` | `CMP-UI-MUTATION` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md)、[`scene-and-host.md`](../docs/specs/scene-and-host.md)、[`rune-backend.md`](../docs/specs/rune-backend.md) | `cavetto-motion` | 合规 |
| `L2-services` | Rust | [`crates/cavetto-capability-gateway`](../crates/cavetto-capability-gateway) | `cavetto-capability-gateway` | `DOM-CAP` | `CMP-CAPABILITY-GATEWAY` | [`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | `cavetto-evidence-store`, `cavetto-platform-core` | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-books`](../crates/cavetto-host-books) | `cavetto-host-books` | `DOM-CAP` | `CMP-HOST-BOOKS` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-feeds`](../crates/cavetto-host-feeds) | `cavetto-host-feeds` | `DOM-CAP` | `CMP-HOST-FEEDS` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-files`](../crates/cavetto-host-files) | `cavetto-host-files` | `DOM-CAP` | `CMP-HOST-FILES` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-home`](../crates/cavetto-host-home) | `cavetto-host-home` | `DOM-CAP` | `CMP-HOST-HOME` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-images`](../crates/cavetto-host-images) | `cavetto-host-images` | `DOM-CAP` | `CMP-HOST-IMAGES` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L2-services` | Rust | [`crates/cavetto-host-video`](../crates/cavetto-host-video) | `cavetto-host-video` | `DOM-CAP` | `CMP-HOST-VIDEO` | [`FTR-ECO-002-foundation-workspace.md`](../docs/product/features/FTR-ECO-002-foundation-workspace.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md) | — | 合规 |
| `L3-core` | Rust | [`crates/cavetto-core`](../crates/cavetto-core) | `cavetto-core` | `DOM-ECO` | `CMP-CAVETTO-CORE` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | `cavetto-capability-gateway`, `cavetto-install`, `cavetto-scene-mutation` | 合规 |
| `L3-core` | Rust | [`crates/cavetto-registry-client`](../crates/cavetto-registry-client) | `cavetto-registry-client` | `DOM-ECO` | `CMP-CAVETTO-CORE` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | `cavetto-core` | 合规 |
| `L3-core` | Rust | [`crates/cavetto-runtime`](../crates/cavetto-runtime) | `cavetto-runtime` | `DOM-DEV` | `CMP-AGENT-RUNTIME` | [`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md)、[`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md) | `cavetto-capability-gateway`, `cavetto-control`, `cavetto-evidence-store`, `cavetto-host-files`, `cavetto-motion`, `cavetto-platform-core`, `cavetto-scene-mutation` | 合规 |
| `L3-core` | JS/TS | [`packages/cavetto-sdk`](../packages/cavetto-sdk) | `@cavetto/sdk` | `DOM-FRM` | `CMP-SOLID-ADAPTER` | [`scene-and-host.md`](../docs/specs/scene-and-host.md)、[`runtime-and-core.md`](../docs/specs/runtime-and-core.md)、[`capability-and-platform.md`](../docs/specs/capability-and-platform.md)、[`README.md`](../docs/ui-kit/README.md) | `@cavetto/renderer-solid`, `@cavetto/shared-scene` | 合规 |
| `L3-core` | JS/TS | [`packages/ui-kit`](../packages/ui-kit) | `@cavetto/ui-kit` | `DOM-UIK` | `CMP-UIK-DESIGN` | [`README.md`](../docs/ui-kit/README.md)、[`TOKENS.md`](../docs/design-system/TOKENS.md) | `@cavetto/shared-scene` | 合规 |
| `L3-core` | JS/TS | [`renderers`](../renderers) | `@cavetto/renderer-solid` | `DOM-FRM` | `CMP-SOLID-ADAPTER` | [`scene-and-host.md`](../docs/specs/scene-and-host.md) | `@cavetto/shared-scene` | 合规 |
| `L3-core` | JS/TS | [`shared`](../shared) | `@cavetto/shared-scene` | `DOM-FRM` | `CMP-SHARED-SCENE` | [`scene-and-host.md`](../docs/specs/scene-and-host.md)、[`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md) | — | 合规 |
| `L4-adapter` | Rust | [`crates/cavetto-rune-host-renderer`](../crates/cavetto-rune-host-renderer) | `cavetto-rune-host-renderer` | `DOM-SCN` | `CMP-HOST-RENDERER` | [`scene-and-host.md`](../docs/specs/scene-and-host.md)、[`rune-backend.md`](../docs/specs/rune-backend.md)、[`FTR-TST-009-visual-regression-testing.md`](../docs/product/features/FTR-TST-009-visual-regression-testing.md) | `cavetto-motion`, `cavetto-platform-core`, `cavetto-scene-mutation` | 合规 |
| `L4-adapter` | Rust | [`crates/cavetto-spidermonkey`](../crates/cavetto-spidermonkey) | `cavetto-spidermonkey` | `DOM-FRM` | `CMP-CAVETTO-SPIDERMONKEY` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md)、[`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md)、[`node-compat.md`](../docs/specs/node-compat.md) | `cavetto-capability-gateway`, `cavetto-core`, `cavetto-evidence-store`, `cavetto-scene-mutation` | 合规 |
| `L5` | Rust | [`crates/cavetto-dev-cli`](../crates/cavetto-dev-cli) | `cavetto-dev-cli` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | [`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md) | `cavetto-control`, `cavetto-core`, `cavetto-evidence-store`, `cavetto-install`, `cavetto-registry-client` | 合规 |
| `L5` | Rust | [`crates/cavetto-dev-mcp`](../crates/cavetto-dev-mcp) | `cavetto-dev-mcp` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | [`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md) | `cavetto-control` | 合规 |
| `L5` | Rust | [`crates/cavetto-test-sdk`](../crates/cavetto-test-sdk) | `cavetto-test-sdk` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md)、[`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md) | `cavetto-control` | 合规 |
| `L5` | JS/TS | [`packages/cavetto-devtools-redux`](../packages/cavetto-devtools-redux) | `@cavetto/devtools-redux` | `DOM-DEV` | `CMP-REDUX-DEVTOOLS-ADAPTER` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md) | `@cavetto/shared-scene` | 合规 |
| `L5` | JS/TS | [`packages/cavetto-test-sdk`](../packages/cavetto-test-sdk) | `@cavetto/test-sdk` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md)、[`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md) | — | 合规 |
| `L6` | JS/TS | [`apps/settings-redux`](../apps/settings-redux) | `@cavetto/app-settings-redux` | `DOM-DEV` | `CMP-REDUX-DEVTOOLS-ADAPTER` | [`evidence-replay-and-testing.md`](../docs/specs/evidence-replay-and-testing.md) | `@cavetto/devtools-redux`, `@cavetto/renderer-solid`, `@cavetto/shared-scene`, `@cavetto/ui-kit` | 合规 |
| `L6` | Rust | [`crates/cavetto-bench-android`](../crates/cavetto-bench-android) | `cavetto-bench-android` | `DOM-PLT` | `CMP-PLATFORM-MOBILE` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md)、[`rune-backend.md`](../docs/specs/rune-backend.md) | `cavetto-bench-core` | 合规 |
| `L6` | Rust | [`crates/cavetto-bench-core`](../crates/cavetto-bench-core) | `cavetto-bench-core` | `DOM-PLT` | `CMP-PLATFORM-NATIVE` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md)、[`rune-backend.md`](../docs/specs/rune-backend.md) | `cavetto-rune-host-renderer`, `cavetto-scene-mutation`, `cavetto-spidermonkey` | 合规 |
| `L6` | Rust | [`crates/cavetto-bench-runner`](../crates/cavetto-bench-runner) | `cavetto-bench-runner` | `DOM-PLT` | `CMP-PLATFORM-NATIVE` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md)、[`rune-backend.md`](../docs/specs/rune-backend.md) | `cavetto-bench-core` | 合规 |
| `L6` | Rust | [`crates/cavetto-bench-web`](../crates/cavetto-bench-web) | `cavetto-bench-web` | `DOM-PLT` | `CMP-PLATFORM-WEB` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md)、[`rune-backend.md`](../docs/specs/rune-backend.md) | `cavetto-rune-host-renderer`, `cavetto-scene-mutation` | 合规 |
| `L6` | Rust | [`crates/cavetto-dev-host`](../crates/cavetto-dev-host) | `cavetto-dev-host` | `DOM-SCN` | `CMP-HOST-RENDERER` | [`dev-runtime-control-plane.md`](../docs/specs/dev-runtime-control-plane.md)、[`scene-and-host.md`](../docs/specs/scene-and-host.md) | `cavetto-capability-gateway`, `cavetto-core`, `cavetto-dev-mcp`, `cavetto-evidence-store`, `cavetto-foundation-host`, `cavetto-host-feeds`, `cavetto-install`, `cavetto-motion`, `cavetto-registry-client`, `cavetto-rune-host-renderer`, `cavetto-runtime`, `cavetto-scene-mutation`, `cavetto-spidermonkey` | 合规 |
| `L6` | Rust | [`crates/cavetto-dev-host-android`](../crates/cavetto-dev-host-android) | `cavetto-dev-host-android` | `DOM-PLT` | `CMP-PLATFORM-MOBILE` | [`devtools-and-ci-runbook.md`](../docs/specs/devtools-and-ci-runbook.md)、[`rune-backend.md`](../docs/specs/rune-backend.md) | `cavetto-dev-host`, `cavetto-rune-host-renderer`, `cavetto-scene-mutation` | 合规 |
| `L6` | Rust | [`crates/cavetto-foundation-host`](../crates/cavetto-foundation-host) | `cavetto-foundation-host` | `DOM-ECO` | `CMP-FOUNDATION-APPS` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md)、[`FTR-ECO-003-article-save.md`](../docs/product/features/FTR-ECO-003-article-save.md) | `cavetto-capability-gateway`, `cavetto-core`, `cavetto-host-books`, `cavetto-host-feeds`, `cavetto-host-home`, `cavetto-host-images`, `cavetto-host-video`, `cavetto-scene-mutation`, `cavetto-spidermonkey` | 合规 |
| `L6` | Rust | [`crates/cavetto-rune-web-host`](../crates/cavetto-rune-web-host) | `cavetto-rune-web-host` | `DOM-PLT` | `CMP-PLATFORM-WEB` | [`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | `cavetto-host-feeds`, `cavetto-host-video`, `cavetto-motion`, `cavetto-rune-host-renderer`, `cavetto-scene-mutation` | 合规 |
| `app` | Rust | [`apps/foundation`](../apps/foundation) | `cavetto-foundation` | `DOM-ECO` | `CMP-FOUNDATION` | [`FTR-ECO-003-article-save.md`](../docs/product/features/FTR-ECO-003-article-save.md)、[`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | `cavetto-core`, `cavetto-host-feeds` | 合规 |
| `app` | JS/TS | [`apps/foundation`](../apps/foundation) | `@cavetto/app-foundation` | `DOM-ECO` | `CMP-FOUNDATION-APPS` | [`FTR-ECO-003-article-save.md`](../docs/product/features/FTR-ECO-003-article-save.md)、[`runtime-and-core.md`](../docs/specs/runtime-and-core.md) | `@cavetto/renderer-solid`, `@cavetto/shared-scene`, `@cavetto/ui-kit` | 合规 |
| `app` | JS/TS | [`apps/settings-solid`](../apps/settings-solid) | `@cavetto/app-settings-solid` | `DOM-UIK` | `CMP-UIK-COMPONENTS` | [`README.md`](../docs/ui-kit/README.md) | `@cavetto/renderer-solid`, `@cavetto/shared-scene`, `@cavetto/ui-kit` | 合规 |
| `app` | JS/TS | [`apps/solid`](../apps/solid) | `@cavetto/app-solid` | `DOM-FRM` | `CMP-SOLID-ADAPTER` | [`scene-and-host.md`](../docs/specs/scene-and-host.md) | `@cavetto/renderer-solid`, `@cavetto/shared-scene` | 合规 |
| `app` | JS/TS | [`apps/uikit-showcase`](../apps/uikit-showcase) | `@cavetto/app-uikit-showcase` | `DOM-UIK` | `CMP-UIK-COMPONENTS` | [`README.md`](../docs/ui-kit/README.md) | `@cavetto/renderer-solid`, `@cavetto/shared-scene`, `@cavetto/ui-kit` | 合规 |

### 3.3 已登记的待清理违规（自动生成）

| ID | 来源 | 依赖类型 | 目标 | 违反不变式 | 裁决 | 清理 Issue | 到期 | 原因 |
|---|---|---|---|---|---|---|---|---|

### 3.4 UI 引擎来源（I2 / A13，自动生成）

- 通过 [工作区依赖](../Cargo.toml) 绑定 [Rune 上游提交](https://github.com/anomalyco/rune/commit/dbc123fea7ed079d32b496bfdcfea5623bf8735a)。
- 在干净检出上运行 `python3 tools/verify_rune_dependencies.py`，核验锁定后的完整依赖图和渲染器接线。

<!-- END GENERATED: ARCH_MODEL -->

> **文件架构补充（非 Rust/npm 单元）**：[shared/](../shared/)（`scene.js` 协议 JS 端）与 [renderers/](../renderers/)（[Solid 2](specs/scene-and-host.md) universal renderer）构成 JSX 应用的 JS 侧运行时；[packages/ui-kit/](../packages/ui-kit/) 提供基于 Host 原语的组件与设计 tokens；[platforms/](../platforms/) 承载 Android Gradle 壳与 Web 运行时胶水代码；[tools/](../tools/) 承载构建、验证、E2E 与尚待收拢边界的 Node.js 兼容实现（[node-compat.md](specs/node-compat.md)）；[schemas/](../schemas/) 存放版本化 JSON Schema；[benchmarks/](../benchmarks/) 与 [docs/evidence/](evidence/) 仅保存测量与历史证据。

---

## 4. 核心运行时执行流（现行实现）

### 4.1 宿主、应用与开发控制全景

**应用决定业务状态，Rust [Scene](../crates/cavetto-scene-mutation/src/lib.rs::Scene) 保存已提交的界面结构，Rune Host 负责实际交互与呈现，CavettoRuntime 负责观察、控制和调试。宿主先启动本体，工具按需连接。**

```mermaid
%%{init: {"flowchart": {"htmlLabels": false, "curve": "linear"}}}%%
flowchart TB
  App("`**应用与 UI Kit**
组件、状态、监听器`") --> Solid("`**Solid 2 · JavaScript**
通用渲染器与 JS 节点`")
  Solid -->|Mutation 批次| Scene("`**Rust Scene**
原子提交 revision`")
  Scene -->|结构与属性| Host("`**Rune Host**
布局、命中、绘制`")
  Scene -->|动画指令| Motion("`**Motion**
时钟与轨道`")
  Motion -->|本帧有效值| Host
  Host -->|HostEvent| Solid
  Instance("`**Cavetto 宿主实例**`") --> Runtime("`**CavettoRuntime**
会话、权限、观察、输入、调试`")
  Instance --> Host
  Clients("`**CLI · MCP · Test SDK**`") -.->|按需接入 ControlTarget| Runtime
  Runtime -.->|HostDriver 观察与控制| Host
  Runtime -.->|调试与检查| Solid
  Runtime -->|受控请求| Gateway("`**能力与网络网关**
授权、平台服务`")
  Runtime -->|记录与查询| Evidence[("`**Evidence Store**
SQLite 与制品`")]
  Gateway -.->|审计| Evidence
  classDef app fill:#e2ebf5,stroke:#607e9d,color:#192f48
  classDef host fill:#e1eee5,stroke:#5f826a,color:#193727
  classDef dev fill:#f9ead9,stroke:#b27e50,color:#49311d
  class App,Solid app
  class Scene,Host,Motion,Gateway host
  class Instance,Runtime,Evidence host
  class Clients dev
```

- [Solid 渲染器](../renderers/solid.ts::render) 与 `shared/scene.js` 生成变更批次，SpiderMonkey 交给 Rust Scene 校验和提交。L4 [Rune 适配器](../crates/cavetto-rune-host-renderer/src/lib.rs::RuneView) 将快照转换为可交互元素。L6 [Foundation Host](../crates/cavetto-foundation-host/src/lib.rs) 组装 Shell、Feed Reader、Staging Board、File Manager、Home、Images、Books 和 Video 八个应用，复用 L2 存储、图片、图书、视频、Feed 与 Home 服务。上层产品界面统一使用 SolidJS，独立的 [Rust Reading desk 示例](product/features/FTR-ECO-001-reading-desk.md) 在 L6 验证可信 Provider 组合。L4 无需依赖应用。

### 4.2 一次点击到一帧的线程、事务与动画边界

[Rune 输入](../crates/cavetto-rune-host-renderer/src/input.rs)在 UI 线程处理命中、焦点和文本编辑。[UiEventSink](../crates/cavetto-scene-mutation/src/ui_backend.rs::UiEventSink) 向执行所有者发送事件。宿主在调用 JS 监听器前核对代次和节点归属，避免持锁重入。[SpiderMonkey](specs/runtime-and-core.md) 处理监听器、Promise jobs 和 checkpoint。[Mutation](../crates/cavetto-scene-mutation/src/lib.rs::Mutation) 批次失败时保留之前的已提交版本。JS 副作用不会被自动撤销。动画时钟和轨道由 [Motion](specs/motion.md) 管理。

```mermaid
sequenceDiagram
  participant Window as Rune 窗口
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

- [publish_ui_host_state](../crates/cavetto-scene-mutation/src/ui_backend.rs::publish_ui_host_state) 发布快照，[view](../crates/cavetto-rune-host-renderer/src/lib.rs::view) 构造元素，[frame_drawn](../crates/cavetto-rune-host-renderer/src/lib.rs::frame_drawn) 回报已绘制的快照、帧序号、几何、焦点和缩放。应区分分发、提交、绘制与实际呈现，详见 [Scene 和 Host](specs/scene-and-host.md)。后一提交可能先于前一帧完成。查询已绘制的内容时必须使用同代次、同版本、同帧的几何。显示器呈现时间只能来自单独的硬件测量。

### 4.3 六平台执行分叉

原生宿主将已提交的 Scene 发布到 [UiHostState](../crates/cavetto-scene-mutation/src/ui_backend.rs::UiHostState)。Web Preview 在 [SpiderMonkey WASI Worker](../crates/cavetto-spidermonkey/src/lib.rs::run_worker) 中运行应用，浏览器主线程接收并[提交批次](../crates/cavetto-rune-web-host/src/page.rs::cavetto_web_commit_batch)。两者共用 Rune 视图和事件契约，分别验证输入、文件系统及生命周期。Windows ARM64 与 Android armeabi-v7a 仍由平台矩阵标为不支持。

```mermaid
%%{init: {"flowchart": {"htmlLabels": false, "curve": "linear"}}}%%
flowchart TB
  Build("`**JSX → JS Bundle**`") --> NativeVM("`**原生 · JS 工作线程**
SpiderMonkey`")
  Build --> WebWorker("`**Web · 应用 Worker**
SpiderMonkey WASI`")
  NativeVM -->|进程内回调| NativeScene("`**Rust Scene 提交**
UiHostState`")
  WebWorker -->|批次消息| WebScene("`**浏览器主线程 · Rust WASM**
cavetto_web_commit_batch`")
  NativeScene --> RuneView("`**原生 Rune 窗口**
view / frame_drawn`")
  WebScene --> WebHost("`**Web Rune 视图**
view / frame_drawn`")
  RuneView --> Desktop("`**桌面**
Windows / Linux / macOS`")
  RuneView --> iOS("`**iOS**
cavetto-dev-host-ios`")
  RuneView --> Android("`**Android**
cavetto-dev-host-android`")
  WebHost --> Browser("`**Web**
cavetto-rune-web-host`")
  classDef native fill:#e1eee5,stroke:#5f826a,color:#193727
  classDef web fill:#e2ebf5,stroke:#607e9d,color:#192f48
  class NativeVM,NativeScene,RuneView,Desktop,iOS,Android native
  class WebWorker,WebScene,WebHost,Browser web
```

### 4.4 平台能力与权限网关

`capability.invoke` 与 `capability.network.request` 均经 [Capability Gateway](../crates/cavetto-capability-gateway/src/lib.rs) 核验主体的动态权限、资源范围、[代次](specs/runtime-and-core.md)与平台可用性（OS 许可不自动授予应用权限；网络请求逐跳检查目标）；[AppGateway](../crates/cavetto-capability-gateway/src/app_gateway.rs::AppGateway) 为各安装维护独立授权与撤销边界。**普通 App 与基础 App（内置 [Shell/Skin](specs/runtime-and-core.md)、文件、阅读器、看板等）权限模型完全平权**——基础 App 不享有特殊的 Core 私有权限或免授权通道，仅在当前产品与生态设计中承担更多默认工作流与可复用职责。详细契约见 [capability-and-platform.md](specs/capability-and-platform.md)。

### 4.5 多应用协调、交互与三空间存储

- **身份与生命周期（[`cavetto-core`](specs/runtime-and-core.md)）**：将稳定应用身份（Application）、本地安装（Installation/Release）、执行代次（[Generation](specs/runtime-and-core.md)）、挂载呈现（[Presentation](../crates/cavetto-core/src/presentation.rs::Presentation)）与提供方任务（Task）解耦；切换 Shell/Skin 或重载时只废弃旧代次与挂载捕获，不连带破坏上游数据。
- **[三空间存储](specs/runtime-and-core.md)容器（`System` / [`App Sandbox`](specs/runtime-and-core.md) / [`Cavetto Home`](specs/runtime-and-core.md)）**：[storage.rs](../crates/cavetto-core/src/storage.rs::StorageSpaces) 隔离系统控制数据、按应用摘要隔离的私有沙箱与独立于应用安装周期的用户个人文件区；分级卸载（`RetainAppData` / `DeleteAppData` / `CleanupScope`）永不删除 `Cavetto Home`，宿主机目录同步（[`storage.sync`](specs/runtime-and-core.md)）明确延后并在全平台返回 [`UNSUPPORTED_CAPABILITY`](specs/dev-runtime-control-plane.md)。 Provider 业务数据必须位于 App Sandbox `business/`、可再生缓存位于 `cache/`，小型 KV 走 `storage.app`，用户文件位于 `Cavetto Home`，开发证据位于独立 `cavetto-evidence-store`；不得在应用或宿主适配器另造数据库/缓存层。
- [Rune 集成边界](specs/rune-backend.md)将应用语义、共享计算和平台渲染分开。处理合成、缩放或输入差异时核对 [Scene 契约](specs/scene-and-host.md)、逆变换命中和平台能力。依赖来源见 §3.4。

### 4.6 跨子系统耦合矩阵（全局决策大局观）

做跨模块决策时，禁止只看当前 1 份规范，必须按本表核对联动不变量：

| 变更焦点 | 必须联动的邻居子系统 | 跨系统核心不变量 |
|---|---|---|
| `Generation` / 热重载 / 卸载 | `Capability Gateway` + `Scene` + `DevTools` | 代次切换使旧租约、旧句柄、旧暂停栈帧与旧挂载定位器同时失效；未准备完的 Candidate 保留旧代次 |
| `Scene` Mutation / 节点 / 几何 | `Solid Renderer` + `Motion` + `Rune Host` + `DevTools` | `revision` 原子递增；内部数字 ID 不跨代次；2D 变换同步更新逆变换命中与语义边界 |
| `Motion` 轨道 / 时钟 / 过渡 | `Scene` + `Rune Host` + `Evidence/Replay` | Host 逐帧采样不每帧往返 JS；[`MotionSpec`](specs/motion.md) 预期与 [`PresentationSnapshot`](../crates/cavetto-motion/src/inspector.rs::PresentationSnapshot) 实测严格分离 |
| `Capability` / [`NetworkGateway`](../crates/cavetto-capability-gateway/src/network.rs::NetworkGateway::redact_url) | `Core` + `Platform Core` + [`Evidence Store`](specs/evidence-replay-and-testing.md) | 应用授权 ≠ OS 权限；重定向逐跳复验防 SSRF；撤销立即停采集并释放句柄；脱敏写审计库 |
| `DevTools` 干预 / 暂停 / 录制 | `SpiderMonkey` + `Scene` + `Evidence Store` | 单一目标控制面；干预必写溯源否则拒执行；WASI 暂停调试 fail-closed `UNSUPPORTED_CAPABILITY`；真实 GUI 必须走 Host 输入 |

---

## 5. 递归导航与变更校验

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
