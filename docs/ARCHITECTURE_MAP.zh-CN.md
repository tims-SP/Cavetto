# Cavetto 架构总览（全局入口）

> 本文是 Cavetto 的唯一全局架构入口：负责把 [AGENTS.md](../AGENTS.md) 中的项目方向收束为可检验的不变式、分层边界与运行时执行模型，而不是按 PR 累积的流水账。具体行为与状态分别以所属[有效契约](README.md)和[产品目录](product/catalog.json)为准；历史 PR 核查记录见 [ARCHITECTURE_PR_REVIEW.zh-CN.md](ARCHITECTURE_PR_REVIEW.zh-CN.md)。

---

## 1. 由方向推导的架构不变式

以下不变式直接派生自 [AGENTS.md](../AGENTS.md)，机器可执行部分沉淀在 [architecture-policy.json](architecture-policy.json) 并由 `python3 tools/docs_catalog.py --check` 强制校验：

| 编号 | 不变式 | 方向出处（AGENTS.md） |
|---|---|---|
| **I1** | **应用与 Core 只依赖 Cavetto 自有契约**（Host/Scene 契约、SDK、Capability），不得直接引入 JS 引擎（`mozjs`）或 UI 后端（`gpui*`）类型。 | 当前技术栈是手段而非目标；实现假设限制在所属边界内 |
| **I2** | **第三方引擎只走官方公开 API**。除 GPUI UI 后端这一唯一获批例外外，严禁 fork、依赖私有 API 或新增侵入式补丁；GPUI 例外仅限 L4 UI 后端适配器，基于固定上游 Zed GPUI v1.30.2 与受控下游补丁集，扩展须经架构评审并具备退出条件。 | Graphics 与 UI backend evolution（规则 A13）；GPUI 例外见 `architecture-policy.json` 的 `gpui_exception` |
| **I3** | **宿主能力与应用行为分离**。应用只能经 Capability Gateway 与动态权限获得平台能力；Core 负责协调，不持有业务状态。 | Application ecosystem：宿主能力与应用自有行为分开 |
| **I4** | **全仓只有一套 Dev Runtime 观察真实宿主**。`L5` 开发工具与可信开发权限不得进入生产或基准组装。 | Agent-first；可信开发权限与普通生产权限不同 |
| **I5** | **每项能力只保留单一现行实现**。过时路径（例如已退役的 Hermes）清理并归入证据/存档，不保留双轨或推测性兼容。 | Engineering intent：只保留一个正确现行实现 |
| **I6** | **依赖单向且实现细节在组装入口接线**。依赖只能从上层指向下层；引擎、UI 后端与平台适配只在 `L6` 组装入口接线。 | Architectural evolvability：开闭原则与可替换边界 |
| **I7** | **只维护一份全局架构总览**，显式区分「现行实现 / 已接受方向 / 探索研究」，不累积竞争叙事。 | Architecture documentation |

---

## 2. 分层架构与依赖边界

```mermaid
flowchart BT
  L1["L1 契约与原语<br/>platform-core · evidence-store · install · motion · scene-mutation"]
  L2["L2 宿主服务<br/>capability-gateway"]
  L3["L3 应用协调<br/>core"]
  L4["L4 可替换适配器<br/>引擎：spidermonkey ｜ UI 后端：gpui-host-renderer · gpui-android-backend"]
  L5["L5 开发工具（仅限开发组装）<br/>dev-runtime · dev-mcp · test-sdk · dev-cli · JS SDK/DevTools"]
  L6P["L6 生产组装<br/>foundation-host · gpui-web-host"]
  L6D["L6 开发组装<br/>dev-host · dev-host-android"]
  L6B["L6 基准组装<br/>bench-core · bench-runner · bench-android · bench-web"]
  APP["App 应用层<br/>apps/foundation · apps/desktop · JSX 应用"]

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

**强约束规则**（由 `docs_catalog.py --check` 检查所有 `Cargo.toml` 与 `package.json`）：

- **自底向上单向依赖**：`L1 → L1`、`L2 → L1..L2`、`L3 → L1..L3`、`L4 → L1..L3`（适配器彼此独立）、`L5 → L1..L3,L5`、`App → L1..L3`。
- **生产与基准隔离（I4）**：`L6-prod-composition` 与 `L6-bench-composition` 禁止依赖 `L5-devtools`。
- **第三方引擎隔离（I1）**：`L1`、`L2`、`L3`、`L5` 与 `App` 禁止直接依赖 `gpui*` 或 `mozjs`。
- **待清理违规必须显式登记**：任何历史遗留越界必须在 [architecture-policy.json](architecture-policy.json) 的 `known_violations` 中登记并在下节公开展示；新增未登记越界或未清理已修复的登记都会触发 CI 失败。「例外」一词仅用于 §3.3 的 GPUI 上游补丁集。

---

## 3. 系统组成、归属与合规状态

以下表格直接从各 crate 的 `[package.metadata.cavetto]`、各 npm 包的 `"cavetto"` 字段、[Cargo 工作区](../Cargo.toml) 及 [architecture-policy.json](architecture-policy.json) 生成。若要调整层级或依赖，请修改对应清单后运行 `python3 tools/docs_catalog.py --generate`。

<!-- BEGIN GENERATED: ARCH_MODEL -->

### 3.1 分层单元清单（自动生成，请勿手改）

| 层级 | 单元路径 | 包名 | 归属域 | Component | 内部正常依赖 | 合规状态 |
|---|---|---|---|---|---|---|
| `L1-primitives` | [`crates/cavetto-evidence-store`](../crates/cavetto-evidence-store) | `cavetto-evidence-store` | `DOM-OBS` | `CMP-EVIDENCE-STORE` | — | 合规 |
| `L1-primitives` | [`crates/cavetto-install`](../crates/cavetto-install) | `cavetto-install` | `DOM-ECO` | `CMP-CAVETTO-INSTALL` | — | 合规 |
| `L1-primitives` | [`crates/cavetto-motion`](../crates/cavetto-motion) | `cavetto-motion` | `DOM-SCN` | `CMP-MOTION-ENGINE` | `cavetto-platform-core` | 合规 |
| `L1-primitives` | [`crates/cavetto-platform-core`](../crates/cavetto-platform-core) | `cavetto-platform-core` | `DOM-CAP` | `CMP-PLATFORM-CORE` | — | 合规 |
| `L1-primitives` | [`crates/cavetto-scene-mutation`](../crates/cavetto-scene-mutation) | `cavetto-scene-mutation` | `DOM-SCN` | `CMP-UI-MUTATION` | `cavetto-motion` | 合规 |
| `L2-services` | [`crates/cavetto-capability-gateway`](../crates/cavetto-capability-gateway) | `cavetto-capability-gateway` | `DOM-CAP` | `CMP-CAPABILITY-GATEWAY` | `cavetto-evidence-store`, `cavetto-platform-core` | 合规 |
| `L3-core` | [`crates/cavetto-core`](../crates/cavetto-core) | `cavetto-core` | `DOM-ECO` | `CMP-CAVETTO-CORE` | `cavetto-capability-gateway`, `cavetto-install`, `cavetto-scene-mutation` | 合规 |
| `L4-adapter` | [`crates/cavetto-gpui-android-backend`](../crates/cavetto-gpui-android-backend) | `cavetto-gpui-android-backend` | `DOM-PLT` | `CMP-PLATFORM-MOBILE` | — | 合规 |
| `L4-adapter` | [`crates/cavetto-gpui-host-renderer`](../crates/cavetto-gpui-host-renderer) | `cavetto-gpui-host-renderer` | `DOM-SCN` | `CMP-HOST-RENDERER` | `cavetto-gpui-android-backend`, `cavetto-motion`, `cavetto-platform-core`, `cavetto-scene-mutation` | 待清理: `EX-003`(deviation), `EX-005`(violation), `EX-004`(violation) |
| `L4-adapter` | [`crates/cavetto-spidermonkey`](../crates/cavetto-spidermonkey) | `cavetto-spidermonkey` | `DOM-FRM` | `CMP-CAVETTO-SPIDERMONKEY` | `cavetto-capability-gateway`, `cavetto-core`, `cavetto-evidence-store`, `cavetto-scene-mutation` | 合规 |
| `L5-devtools` | [`crates/cavetto-dev-cli`](../crates/cavetto-dev-cli) | `cavetto-dev-cli` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | `cavetto-install` | 合规 |
| `L5-devtools` | [`crates/cavetto-dev-mcp`](../crates/cavetto-dev-mcp) | `cavetto-dev-mcp` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | `cavetto-dev-runtime` | 合规 |
| `L5-devtools` | [`crates/cavetto-dev-runtime`](../crates/cavetto-dev-runtime) | `cavetto-dev-runtime` | `DOM-DEV` | `CMP-AGENT-RUNTIME` | `cavetto-capability-gateway`, `cavetto-evidence-store`, `cavetto-motion`, `cavetto-platform-core`, `cavetto-scene-mutation` | 合规 |
| `L5-devtools` | [`crates/cavetto-test-sdk`](../crates/cavetto-test-sdk) | `cavetto-test-sdk` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | `cavetto-dev-runtime` | 合规 |
| `L5-devtools` | [`packages/cavetto-devtools-redux`](../packages/cavetto-devtools-redux) | `@cavetto/devtools-redux` | `DOM-DEV` | `CMP-REDUX-DEVTOOLS-ADAPTER` | — | 合规 |
| `L5-devtools` | [`packages/cavetto-test-sdk`](../packages/cavetto-test-sdk) | `@cavetto/test-sdk` | `DOM-IFC` | `CMP-CLI-MCP-SDK` | — | 合规 |
| `L6-bench-composition` | [`crates/cavetto-bench-android`](../crates/cavetto-bench-android) | `cavetto-bench-android` | `DOM-PLT` | `CMP-PLATFORM-MOBILE` | `cavetto-bench-core`, `cavetto-gpui-android-backend` | 合规 |
| `L6-bench-composition` | [`crates/cavetto-bench-core`](../crates/cavetto-bench-core) | `cavetto-bench-core` | `DOM-PLT` | `CMP-PLATFORM-NATIVE` | `cavetto-gpui-host-renderer`, `cavetto-scene-mutation`, `cavetto-spidermonkey` | 合规 |
| `L6-bench-composition` | [`crates/cavetto-bench-runner`](../crates/cavetto-bench-runner) | `cavetto-bench-runner` | `DOM-PLT` | `CMP-PLATFORM-NATIVE` | `cavetto-bench-core` | 合规 |
| `L6-bench-composition` | [`crates/cavetto-bench-web`](../crates/cavetto-bench-web) | `cavetto-bench-web` | `DOM-PLT` | `CMP-PLATFORM-WEB` | `cavetto-gpui-host-renderer`, `cavetto-scene-mutation` | 合规 |
| `L6-dev-composition` | [`crates/cavetto-dev-host`](../crates/cavetto-dev-host) | `cavetto-dev-host` | `DOM-SCN` | `CMP-HOST-RENDERER` | `cavetto-capability-gateway`, `cavetto-dev-mcp`, `cavetto-dev-runtime`, `cavetto-evidence-store`, `cavetto-foundation-host`, `cavetto-gpui-host-renderer`, `cavetto-install`, `cavetto-motion`, `cavetto-scene-mutation`, `cavetto-spidermonkey` | 合规 |
| `L6-dev-composition` | [`crates/cavetto-dev-host-android`](../crates/cavetto-dev-host-android) | `cavetto-dev-host-android` | `DOM-PLT` | `CMP-PLATFORM-MOBILE` | `cavetto-dev-host`, `cavetto-gpui-host-renderer`, `cavetto-scene-mutation` | 合规 |
| `L6-prod-composition` | [`crates/cavetto-foundation`](../crates/cavetto-foundation) | `cavetto-foundation-host` | `DOM-ECO` | `CMP-FOUNDATION-APPS` | `cavetto-core`, `cavetto-scene-mutation`, `cavetto-spidermonkey` | 合规 |
| `L6-prod-composition` | [`crates/cavetto-gpui-web-host`](../crates/cavetto-gpui-web-host) | `cavetto-gpui-web-host` | `DOM-PLT` | `CMP-PLATFORM-WEB` | `cavetto-gpui-host-renderer`, `cavetto-motion`, `cavetto-scene-mutation` | 合规 |
| `app` | [`apps/desktop`](../apps/desktop) | `cavetto-desktop` | `DOM-ECO` | `CMP-DESKTOP-WORKSPACE` | `cavetto-capability-gateway`, `cavetto-core` | 待清理: `EX-001`(violation), `EX-002`(violation) |
| `app` | [`apps/foundation`](../apps/foundation) | `cavetto-foundation` | `DOM-ECO` | `CMP-FOUNDATION` | `cavetto-core` | 合规 |

### 3.2 已登记的待清理违规（自动生成）

| ID | 来源 | 依赖类型 | 目标 | 违反不变式 | 裁决 | 原因 |
|---|---|---|---|---|---|---|
| `EX-001` | `cavetto-desktop` | `external_normal` | `gpui` | `I1,I5` | `violation` | apps/desktop 直接使用 GPUI 编写原生视图，未通过 Scene/Host 契约解耦。 |
| `EX-002` | `cavetto-desktop` | `external_normal` | `gpui_platform` | `I1,I5` | `violation` | apps/desktop 直接依赖 gpui_platform，应迁往 Host 契约与组装根。 |
| `EX-003` | `cavetto-gpui-host-renderer` | `internal_normal` | `cavetto-gpui-android-backend` | `I6` | `deviation` | Android 平台后端应在 L6 组装入口接线，而非写死在共享 L4 渲染器中。 |
| `EX-004` | `cavetto-gpui-host-renderer` | `internal_dev` | `cavetto-foundation` | `I6` | `violation` | Reading desk 入口 examples/core_desktop.rs 留在 L4 渲染器内，导致 L4 dev-deps 反向依赖上层 app。 |
| `EX-005` | `cavetto-gpui-host-renderer` | `internal_dev` | `cavetto-dev-runtime` | `I4,I6` | `violation` | L4 渲染器 dev-dependencies 引入了 L5 开发运行时，应拆出至开发宿主或独立集成测试 crate。 |

### 3.3 唯一获批的 GPUI 上游补丁例外（I2 / A13，自动生成）

- 例外 ID：`EX-GPUI-UPSTREAM`；范围：仅限 L4-adapter 的 UI 后端适配器
- 上游基线：Zed GPUI v1.30.2；维护方式：Cavetto 维护的固定下游补丁集
- 受控清单：[`tools/upstream/gpui.toml`](../tools/upstream/gpui.toml) (`sha256:a2315697eace…`)
- 受控补丁脚本（内容哈希已锁定）：[`patch_zed_android.py`](../tools/patch_zed_android.py)、[`patch_zed_apple_present.py`](../tools/patch_zed_apple_present.py)、[`patch_zed_compositor.py`](../tools/patch_zed_compositor.py)、[`patch_zed_macos.py`](../tools/patch_zed_macos.py)、[`patch_zed_segmenter.py`](../tools/patch_zed_segmenter.py)
- 评审规则：任何补丁脚本内容或脚本集合的变更都必须同步更新本记录与哈希，并经显式架构评审；CI 阻止静默变更。
- 退出条件：当上游公开能力或替代 UI 后端覆盖合成层、2D 变换与滤镜后，评估缩减或退出该例外。

<!-- END GENERATED: ARCH_MODEL -->

> **文件架构补充（非 Rust/npm 单元）**：[shared/](../shared/)（`scene.js` 协议 JS 端）与 [renderers/](../renderers/)（Solid 2 universal renderer）构成 JSX 应用的 JS 侧运行时；[packages/ui-kit/](../packages/ui-kit/) 提供基于 Host 原语的组件与设计 tokens；[platforms/](../platforms/) 承载 Android Gradle 壳与 Web 运行时胶水代码；[tools/](../tools/) 承载构建、验证、E2E 与尚待收拢边界的 Node.js 兼容研究（[NODE_API_COMPAT_LINUX_FIRST_PLAN.md](NODE_API_COMPAT_LINUX_FIRST_PLAN.md)）；[schemas/](../schemas/) 存放版本化 JSON Schema；[benchmarks/](../benchmarks/) 与 [docs/evidence/](evidence/) 仅保存测量与历史证据。

---

## 4. 核心运行时执行流（现行实现）

### 4.1 宿主、应用与开发控制全景

**应用决定业务状态，Rust Scene 保存已提交的界面结构，GPUI Host 负责实际交互与呈现，Dev Runtime 观察并控制同一个运行目标。**

```mermaid
flowchart TB
  App["应用与 UI Kit<br/>组件、状态、监听器"] --> Solid["Solid 2 · JavaScript<br/>通用渲染器与 JS 节点"]
  Solid -->|Mutation 批次| Scene["Rust Scene<br/>原子提交 revision"]
  Scene -->|结构与属性| Host["GPUI Host<br/>布局、命中、绘制"]
  Scene -->|动画指令| Motion["Motion<br/>时钟与轨道"]
  Motion -->|本帧有效值| Host
  Host -->|HostEvent| Solid
  Clients["CLI · MCP · Test SDK"] --> DevRuntime["Dev Runtime<br/>会话、操作、测试控制"]
  DevRuntime -.->|HostDriver 观察与控制| Host
  DevRuntime -.->|调试与检查| Solid
  DevRuntime -->|受控请求| Gateway["能力与网络网关<br/>授权、平台服务"]
  DevRuntime -->|记录与查询| Evidence[("Evidence Store<br/>SQLite 与制品")]
  Gateway -.->|审计| Evidence
  classDef app fill:#e2ebf5,stroke:#607e9d,color:#192f48
  classDef host fill:#e1eee5,stroke:#5f826a,color:#193727
  classDef dev fill:#f9ead9,stroke:#b27e50,color:#49311d
  class App,Solid app
  class Scene,Host,Motion,Gateway host
  class Clients,DevRuntime,Evidence dev
```

- **现行与待收敛边界**：JS 应用经 Solid → `shared/scene.js` → `cavetto-spidermonkey` → `cavetto-scene-mutation` → `cavetto-gpui-host-renderer` 渲染。可信 Rust 桌面入口 [apps/desktop](../apps/desktop/src/main.rs) 当前直接写 GPUI 视图（已登记为例外 `EX-001`/`EX-002`），[Reading desk](../crates/cavetto-gpui-host-renderer/examples/core_desktop.rs) 暂留在渲染器示例中（`EX-004`），二者均属后续按 I1/I5/I6 迁出的收拢项。

### 4.2 一次点击到一帧的线程、事务与动画边界

GPUI UI 线程负责命中与绘制，Host 工作线程协调事件与快照发布，SpiderMonkey 实例在各自执行所有者内运行 JS 监听器、Promise jobs 与 `__cavettoCheckpoint`，一次性提交 Mutation 批次（失败时整体保留旧 revision，JS 副作用不自动回滚）。实时动画由 Host 逐帧采样 [Motion](../crates/cavetto-motion/src/lib.rs) 轨道，不每帧往返 JS。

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

- 证据读取必须区分「已分发」「已提交」与「已绘制」，跨重载与动画帧断言需核对 generation、revision 与帧标识（详见 [FRAMEWORK_HOST_CONTRACT.md](FRAMEWORK_HOST_CONTRACT.md)）。

### 4.3 六平台执行分叉

**原生路径**在进程内通过 SpiderMonkey 工作线程提交 `SharedHostState` 并经 `RootHostView` 渲染；**Web 路径**在浏览器 Worker 中运行 SpiderMonkey WASI，将批次消息发回浏览器主线程上的 `gpui_web` WASM 执行提交与绘制（Windows ARM64 与 Android armeabi-v7a 仍标记为 unsupported，真机 iOS/Android 与独立 Safari 仍属待实测范围）。

```mermaid
flowchart TB
  Build["JSX → JS Bundle"] --> NativeVM["原生 · JS 工作线程<br/>SpiderMonkey"]
  Build --> WebWorker["Web · 应用 Worker<br/>SpiderMonkey WASI"]
  NativeVM -->|进程内回调| NativeScene["Rust Scene 提交<br/>SharedHostState"]
  WebWorker -->|批次消息| WebScene["浏览器主线程 · Rust WASM<br/>cavetto_web_commit_batch"]
  NativeScene --> RootHostView["RootHostView<br/>render_scene_tree"]
  WebScene --> WebHost["Web Host<br/>render_scene_tree"]
  RootHostView --> Desktop["桌面 GPUI · Windows / Linux / macOS"]
  RootHostView --> iOS["iOS · gpui_ios"]
  RootHostView --> Android["Android · cavetto-gpui-android-backend"]
  WebHost --> Browser["Web · gpui_web"]
  classDef native fill:#e1eee5,stroke:#5f826a,color:#193727
  classDef web fill:#e2ebf5,stroke:#607e9d,color:#192f48
  class NativeVM,NativeScene,RootHostView,Desktop,iOS,Android native
  class WebWorker,WebScene,WebHost,Browser web
```

### 4.4 平台能力与权限网关

`capability.invoke` 与 `capability.network.request` 均经 [Capability Gateway](../crates/cavetto-capability-gateway/src/lib.rs) 核验主体的动态权限、资源范围、代次与平台可用性（OS 许可不自动授予应用权限；网络请求逐跳检查目标）；[AppGateway](../crates/cavetto-capability-gateway/src/app_gateway.rs) 为各安装维护独立授权与撤销边界。详细契约见 [PLATFORM_NATIVE_API_DESIGN.md](PLATFORM_NATIVE_API_DESIGN.md) 与 [NETWORK_GATEWAY_DESIGN.md](NETWORK_GATEWAY_DESIGN.md)。

### 4.5 多应用协调、交互与三空间存储

- **身份与生命周期（`cavetto-core`）**：将稳定应用身份（Application）、本地安装（Installation/Release）、执行代次（Generation）、挂载呈现（Presentation）与提供方任务（Task）解耦；切换 Shell/Skin 或重载时只废弃旧代次与挂载捕获，不连带破坏上游数据。
- **三空间存储容器（`System` / `App Sandbox` / `Cavetto Home`）**：[storage.rs](../crates/cavetto-core/src/storage.rs) 隔离系统控制数据、按应用摘要隔离的私有沙箱与独立于应用安装周期的用户个人文件区；分级卸载（`RetainAppData` / `DeleteAppData` / `CleanupScope`）永不删除 `Cavetto Home`，宿主机目录同步（`storage.sync`）明确延后并在全平台返回 `UNSUPPORTED_CAPABILITY`。
- **可替换 UI 后端边界（已接受长期方向）**：详见 [UI_BACKEND_ARCHITECTURE.md](UI_BACKEND_ARCHITECTURE.md)，遵循统一绘制语义、共享计算、原生渲染、后端自治原则；第三方引擎只走官方公开 API，唯一获批例外是 §3.3 的 GPUI 下游补丁集。

---

## 5. 递归导航与变更校验

从全局到局部定位任意模块、契约或改动影响时，按以下四层递归下钻：

1. **L0 方向**：读 [AGENTS.md](../AGENTS.md) 与本文第 1–2 节，确认不越过不变式与层边界。
2. **L1 领域与契约**：查 [docs/README.md](README.md) 或运行 `python3 tools/docs_catalog.py --context <ID>` / `--impact <ID>`，以所属领域与有效契约为准。
3. **L2 架构单元**：查看目标 crate/包清单（`Cargo.toml [package.metadata.cavetto]` 或 `package.json`）确认其归属层、归属域与允许依赖。
4. **L3 验证与证据**：按变更边界选择对应检查；所有架构、目录、契约与链接改动均须通过：

```sh
python3 tools/docs_catalog.py --check
python3 -m unittest discover -s tools/tests -v
```

> 历史 PR 演进核查（#1–#48 与收敛前背景）归档于 [ARCHITECTURE_PR_REVIEW.zh-CN.md](ARCHITECTURE_PR_REVIEW.zh-CN.md)；已退役引擎（Hermes）的旧评测数据仅保留在 [benchmarks/results/](../benchmarks/results/README.md) 与 [docs/archive/](archive/) 作历史对照，不参与现行架构判断。
