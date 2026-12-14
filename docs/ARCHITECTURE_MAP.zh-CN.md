# Cavetto 架构流程与迭代指南

本文是 Cavetto 的统一、持续维护的架构介绍，不是第二份架构契约。Cavetto 是面向 Windows、Linux、macOS、Android、iOS 和 Web 的轻量、可组合、可演进应用环境；运行时、GUI 库及平台服务是可替换的实现手段。架构方向见 [AGENTS.md](../AGENTS.md)，职责与行为以所属领域的有效契约为准。

本轮架构核对基线：[`b93fc8a`](https://github.com/tims-SP/Cavetto/commit/b93fc8a5c08fe661048ceb2587380683216c25c7)（#51 合并点）。以下区分默认开发路径、保留的分发基线、已接受方向和研究方案；具体实现与验收状态以[产品目录](product/catalog.json)和对应版本的证据为准。

用 `npm run dev` 启动 [SpiderMonkey 开发版](CORE_VERIFICATION.zh-CN.md)，可操作 Reader、Board 和 Files。Linux 上的 [Desktop](../apps/desktop/src/main.rs) 和 [Reading desk](product/features/FTR-ECO-001-reading-desk.md) 通过 [Core](../crates/cavetto-core/README.md) 组合可信 Rust 应用。原有分发基线保留 Hermes，切换条件见[迁移计划](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md)。原始 [09101cb 快照](ARCHITECTURE_PR_REVIEW.zh-CN.md) 保留当时的 PR 状态。

**本地验证入口**　[桌面操作和恢复](product/features/FTR-ECO-002-desktop-workspace.md) · [主页组件授权](../apps/desktop/HOME.md) · [IR01–IR20](RESPONSIVENESS_IMPLEMENTATION.md) · [单面板与 20 面板](../benchmarks/panel-cost/README.md) · [裁剪和合成](../benchmarks/surface-effects/README.md) · [B4 与 T5.6](../benchmarks/results/motion-host/README.md)。这些记录来自 Linux 软件渲染环境，T4 保持空值。

**使用方法**　改功能时先定位状态的所有者，再沿事件与数据流查直接调用方。改公开契约时从第 09 节开始。所有图都能直接编辑 Markdown 中的 `mermaid` 文本。

- **现有实现与验收**　[系统全景](#01-系统全景) · [点击到绘制](#02-一次点击如何变成一帧) · [动画与帧](#动画与帧的一致性) · [平台分叉](#03-六个平台在哪里分叉) · [能力与授权](#04-平台能力与授权) · [开发控制](#05-开发控制与证据) · [验收边界](#06-验收能证明到哪一步)
- **应用组合与研究**　[Core 与替换边界](#07-core-与架构替换边界) · [迁移判断](#引擎迁移的验证顺序) · [实例与挂载](#应用实例与挂载的关系) · [多应用调度](#多应用调度与迟到结果) · [跨应用保存](#08-跨应用保存与生命周期)
- **开发与评审建议**　[改动判断与测试选择](#09-迭代与评审清单) · [历史依据](#10-追溯与维护)

[核查记录与 PR #1–48 索引](ARCHITECTURE_PR_REVIEW.zh-CN.md) 保留了各分支的版本、证据与冲突分析。图中的连线表示交互或责任关系。查编译依赖时请看 [Cargo 工作区](../Cargo.toml) 和各模块清单。行为以归属域及其契约为准，状态查 [产品目录](product/catalog.json)。

## 01 系统全景

**应用决定业务状态，Rust Scene 保存已提交的界面结构，GPUI Host 负责实际交互与呈现。** DevTools 接入同一个运行目标。下图按职责展开，原生与 Web 的具体部署见图 03。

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

- **业务状态**归应用，通用组件行为归 [UI Kit](product/domains/ui-kit.md)。框架适配归 [DOM-FRM](product/domains/framework-runtime.md)。组件通过 Host 原语表达界面，Rust 无需知道 Solid 的响应式实现。
- **宿主与交互**由 [DOM-SCN](product/domains/scene-rendering.md) 和 [DOM-INP](product/domains/input-events.md) 分工。动画采样改变当前呈现，基础 Scene 不随每帧回写。
- **开发宿主**由 [start_dev_host](../crates/cavetto-dev-host/src/lib.rs) 装配一份 Bundle、JS 工作线程、共享 Scene 和开发服务。图 01–05 描述这条路径。
- **应用组合**见第 07–08 节。[Desktop](../apps/desktop/src/main.rs) 按需创建六个应用的原生 GPUI 视图，[Reading desk](../crates/cavetto-gpui-host-renderer/examples/core_desktop.rs) 则把三个应用的 Scene 挂在同一窗口。两者各有独立的状态目录和验收范围。

## 02 一次点击如何变成一帧

**默认 SpiderMonkey 原生开发路径，以能触发状态变更的 Solid 按钮为例。** GPUI UI 线程负责命中与呈现，Host 工作线程协调事件和发布，各 JS 实例在其执行所有者内处理事件。实线是调用或消息，虚线是结果或唤醒。

```mermaid
sequenceDiagram
  participant Window as GPUI 窗口
  participant Worker as Host 工作线程
  participant App as SpiderMonkey 应用实例
  participant Scene as Rust Scene
  participant Shared as 共享状态
  Window->>Worker: 命中 → DispatchEvents
  Worker->>App: Core / Workspace 分发至 JS 监听器
  App->>App: Promise jobs 与 checkpoint
  App->>Scene: 刷新 Solid 并提交 Mutation 批次
  alt 非空批次全部成功
    Scene-->>Worker: 返回已提交的新 revision
  else 空批次
    Scene-->>Worker: 保持当前 revision
  else 解码或应用失败
    Scene-->>Worker: 返回错误，保留上次提交
  end
  opt 分发成功
    Worker->>Shared: 发布已提交的 Scene 快照
    Worker-->>Window: 唤醒 UI
    Shared-->>Window: 提供最新已提交的 Scene
    Window->>Window: 布局与绘制
    Window->>Shared: 记录帧、几何、焦点与版本
  end
```

- **线程边界**见 [RootHostView 与 LiveBridge](../crates/cavetto-dev-host/src/lib.rs)、[SpiderMonkey Host](../crates/cavetto-dev-host/src/sm_host.rs) 和 [原生实例](../crates/cavetto-spidermonkey/src/native.rs)。Host 检查代次后经 Core 或 Workspace 分发；[引擎执行循环](../crates/cavetto-spidermonkey/src/spidermonkey.rs) 调用 `__cavettoDispatchEvent`、运行 Promise jobs 与 `__cavettoCheckpoint`。监听器闭包留在 JS。Foundation 的多应用协调见第 08 节。保留的 Hermes 路径通过 [JSI 分发](../crates/cavetto-hermes-bridge/src/hermes_shim.cc) 与 `__cavettoTick` 执行。
- **事务边界**见 [flush 与 dispatchHostEvent](../shared/scene.js)、[SpiderMonkey 执行循环](../crates/cavetto-spidermonkey/src/spidermonkey.rs) 和 [Scene::apply_mutations](../crates/cavetto-scene-mutation/src/lib.rs)。一次提交只覆盖当前批次。批次失败时保留原 Scene，已发生的 JS 业务副作用不会自动回滚。
- **取证边界**要区分已分发、已提交和已绘制。需要几何或截图时核对 generation、revision 和帧标识。直接调用 JS 监听器无法验证窗口命中、焦点或 IME。参见 [Host 契约](FRAMEWORK_HOST_CONTRACT.md)。

### 动画与帧的一致性

一次提交可驱动多帧。以弹簧动画为例，JS 发出轨道指令后，Host 在窗口可运行时逐帧采样。业务值、当前呈现值、最新提交和已经绘制的帧可能处于不同阶段。

```mermaid
flowchart TD
  Intent["应用通过 emitMotion 提交轨道"] --> Base["Scene 保存基础值与 Motion 指令"]
  Base --> Sync["Host 同步存活节点并读取新指令"]
  Sync --> Clock{"时钟模式"}
  Clock -->|实时| Tick["按单调时间推进轨道"]
  Clock -->|确定性测试| Manual["使用测试端显式推进的时间"]
  Tick --> Frame["采样有效值，GPUI 布局与绘制"]
  Manual --> Frame
  Frame --> Record["记录已绘制的版本、帧、焦点与几何"]
  Frame -->|实时动画尚未结束| Wake["申请下一帧"]
  Wake --> Sync
  Record --> Match{"已绘制版本和几何能用于本次断言吗？"}
  Match -->|能| Verify["核对同一目标与帧的命中和视觉结果"]
  Match -->|不能| Wait["等待目标帧或报告证据不足"]
```

- **实际路径**见 [HostStateTable](../crates/cavetto-gpui-host-renderer/src/host_state.rs) 的 `sync_with_scene`、`ingest_scene_motion_events` 和 [render_scene_tree](../crates/cavetto-gpui-host-renderer/src/renderer.rs)。实时动画无需每帧往返 JS，但仍依赖 GPUI 处理帧。
- **读取时机**见 [LiveBridge::coherent_observation](../crates/cavetto-dev-host/src/lib.rs)。原生 `bounds_consistent` 要求已有绘制、逻辑版本与绘制版本相同，且版本为零或已有边界。它没有单独证明代次匹配，也不能区分同一版本内的多个动画帧。跨重载验证要再核对目标代次和帧。
- **动画日志出现缺口时**，[Host](../crates/cavetto-gpui-host-renderer/src/host_state.rs) 记录缺失范围，取消无法连续恢复的动画，恢复当前运动偏好，再将游标移到最新序号。较旧的快照不会让游标倒退。参见[重同步测试](../crates/cavetto-gpui-host-renderer/tests/motion_resync.rs)。[浏览器批次回放](../tools/bench/run_motion_host.py) 单独测原生 Host，不能据此推断屏幕显示时间。

## 03 六个平台在哪里分叉

**原生把已提交的 Scene 交给 UI，Web 把批次送回浏览器再提交。** 两条路复用 Scene 语义及渲染器代码，各自持有运行时实例。箭头只画前向更新。

```mermaid
flowchart TB
  Build["JSX → JS Bundle"]
  Build --> NativeVM["原生 · JS 工作线程<br/>SpiderMonkey"]
  Build --> WebWorker["Web · 应用 Worker<br/>SpiderMonkey WASI"]
  Build --> HBC["Hermes 分发基线<br/>hermesc → HBC"]
  HBC --> NativeHermes["原生 · Hermes + JSI"]
  HBC --> WebHermes["Web · Hermes WASM"]
  NativeHermes --> NativeScene
  WebHermes --> WebScene
  NativeVM -->|进程内回调| NativeScene["Rust Scene 提交<br/>SharedHostState"]
  WebWorker -->|批次消息| WebScene["浏览器主线程 · Rust WASM<br/>cavetto_web_commit_batch"]
  NativeScene --> RootHostView["RootHostView<br/>render_scene_tree"]
  WebScene --> WebHost["Web Host<br/>render_scene_tree"]
  RootHostView --> Desktop["桌面 GPUI<br/>Windows / Linux / macOS"]
  RootHostView --> iOS["iOS<br/>gpui_ios"]
  RootHostView --> Android["Android<br/>Cavetto GPUI 后端"]
  WebHost --> Browser["Web<br/>gpui_web"]
  classDef native fill:#e1eee5,stroke:#5f826a,color:#193727
  classDef web fill:#e2ebf5,stroke:#607e9d,color:#192f48
  class NativeVM,NativeHermes,NativeScene,RootHostView,Desktop,iOS,Android native
  class WebWorker,WebHermes,WebScene,WebHost,Browser web
```

- **开发版**使用 [Babel 与 esbuild](../tools/build.mjs) 生成源码包。原生由 [SpiderMonkey 宿主](../crates/cavetto-dev-host/src/sm_host.rs) 加载，Web 由[应用协调器](../platforms/web/cavetto-foundation.js) 分别管理四个 [Worker](../platforms/web/cavetto-spidermonkey-worker.js)。
- **Hermes 分发基线**使用 [HBC 编译器](../crates/cavetto-hermes-bridge/src/bin/compile-hbc.rs) 和[引擎矩阵](../tools/matrix_spec.json)。原生 Full Hermes 默认使用项目托管的归档和分目标校验值。旧 `release_tag` 用于缓存。Windows ARM64 和 Android armeabi-v7a 仍缺已验证的 Full Hermes 目标。
- **原生**的 [Android](../crates/cavetto-dev-host-android/src/lib.rs) 和 [iOS](../crates/cavetto-dev-host/src/bin/cavetto-dev-host-ios.rs) 复用开发宿主。[Android 后端](../crates/cavetto-gpui-android-backend/) 适配平台，通用语义留在 [共享渲染器](../crates/cavetto-gpui-host-renderer/src/renderer.rs)。
- **Web** 的 [SpiderMonkey 协调器](../platforms/web/cavetto-spidermonkey.js) 或 [Hermes Worker](../platforms/web/cavetto-hermes-worker.js) 与[浏览器桥](../platforms/web/cavetto-web-runtime.js)交换批次和事件。[Web Host](../crates/cavetto-gpui-web-host/src/lib.rs) 执行提交及绘制。开发调试另经 [WebProxyHostDriver](../crates/cavetto-dev-host/src/bin/cavetto-web-bridge.rs)，它不承担浏览器绘制。

## 04 平台能力与授权

**以开发宿主中的 Rust 请求为例。** 先区分调用入口，再核对权限与平台事实。虚线表示依赖的判断或信息。一次探测成功无法证明调用已获授权。

```mermaid
flowchart TB
  Runtime["DevRuntimeCore<br/>按操作分派"] -->|平台能力| Backend["ComposedHostBackend"]
  Runtime -->|网络请求| Network["NetworkGateway"]
  Backend -->|获准| Provider["领域 Provider<br/>存储、剪贴板等"]
  Backend -.->|资源范围| Permissions["DynamicPermissionEngine<br/>授权范围、生命周期、撤销"]
  Network -.->|逐跳检查| Permissions
  Provider --> System["实际系统服务<br/>受 OS 权限与可用性约束"]
  Network -->|获准| HTTP["受限 HTTP 请求<br/>跳转与响应大小限制"]
  Permissions -->|未获准| Blocked["停止调用<br/>返回原因或等待授权"]
  PlatformCore["Platform Core<br/>注册、环境、OS 权限"] -.->|平台事实| Provider
  classDef host fill:#e1eee5,stroke:#5f826a,color:#193727
  classDef guard fill:#f9ead9,stroke:#b27e50,color:#49311d
  class Backend,Network,Provider,PlatformCore host
  class Permissions,Blocked guard
```

- **平台判断**要分别核对 [Provider 报告](../crates/cavetto-capability-gateway/src/providers.rs) 的支持度、当前可用性与部署条件，[平台状态](../crates/cavetto-platform-core/src/state.rs) 的 OS 授权和环境新鲜度，以及应用授权。OS 许可不自动授予 Cavetto 应用权限。
- **调用入口**分别为 `capability.invoke` 与 `capability.network.request`。[Provider 分派](../crates/cavetto-capability-gateway/src/providers.rs) 与 [网络请求](../crates/cavetto-capability-gateway/src/network.rs) 都调用 [权限引擎](../crates/cavetto-capability-gateway/src/permission.rs)。网络路径还要逐跳检查目标。对照 [平台 API](PLATFORM_NATIVE_API_DESIGN.md) 和 [网络契约](NETWORK_GATEWAY_DESIGN.md)。
- **Core 的安装级授权**由 [AppGateway](../crates/cavetto-capability-gateway/src/app_gateway.rs) 为各安装分别保存，调用还要核验当前代次。[生命周期测试](../crates/cavetto-core/tests/lifecycle.rs) 通过两个应用访问同一存储键、重装和实际文件锁检查隔离及资源释放。可信 Rust 应用仍共享进程，Desktop 的部分文件、网络和媒体操作由应用模块直接执行。

## 05 开发控制与证据

**同一操作可由多个客户端发起，真实状态仍由目标宿主持有。** 以界面操作为例，实线是请求和执行，虚线是观测、取证与结果。测试控制仅在相应操作中参与。

```mermaid
flowchart TB
  Clients["cavetto-dev · TS / Rust SDK"] -->|HTTP| RPC["/runtime/v1/rpc"]
  MCPClient["MCP 客户端"] --> Adapter["MCP 适配器"]
  RPC --> Runtime["DevRuntimeCore<br/>会话、角色、租约、generation"]
  Adapter --> Runtime
  RustSDK["Rust SDK · 进程内"] --> Runtime
  Runtime --> TestControl["Test Control<br/>夹具、干预、场景、回放"]
  Runtime --> Driver["HostDriver<br/>LiveBridge / WebProxyHostDriver"]
  Driver --> Target["实际 JS 与 GPUI 目标"]
  Target -.->|状态、帧、诊断| Runtime
  Runtime -.-> Evidence[("Evidence Store<br/>记录、索引与制品")]
  Runtime -.-> Result["Operation Result<br/>结果与错误"]
  classDef dev fill:#f9ead9,stroke:#b27e50,color:#49311d
  classDef host fill:#e1eee5,stroke:#5f826a,color:#193727
  class Runtime,Evidence,TestControl,Result dev
  class Driver,Target host
```

- **接口**由 [DOM-IFC](product/domains/developer-interface.md) 负责。[CLI](../crates/cavetto-dev-cli/src/main.rs)、[MCP 与 RPC](../crates/cavetto-dev-mcp/src/lib.rs)、[Rust SDK](../crates/cavetto-test-sdk/src/lib.rs) 共享 [开发运行时](../crates/cavetto-dev-runtime/src/lib.rs) 的操作语义。按操作核对目标与租约，开发权限不能传递给普通应用。
- **调试与测试**分属 [DOM-DEV](product/domains/development-runtime.md) 和 [DOM-TST](product/domains/test-control.md)。现场检查可独立进行。回放需保留初始条件、干预来源与首个失败步骤，区分真实输入和框架调用。
- **结果与证据**分别核对 [Operation Result](../schemas/dev-runtime/0.2/operation-result.schema.json) 和 [DOM-OBS](product/domains/observability-evidence.md)。证据写入失败不能改写业务结果，缺少必要证据也不能判场景通过。[证据库](../crates/cavetto-evidence-store/src/store.rs) 不承载应用业务数据。

## 06 验收能证明到哪一步

**从声明倒推证据。** 同一提交下，构建、包检查、实际运行、性能和后端一致性各有判据。下图是证据来源与汇总关系，CI 作业调度以工作流为准。

```mermaid
flowchart TB
  Matrix["同一提交与配置<br/>按目标矩阵构建"] --> Build["G1 · 分目标构建"]
  Build --> Package["G2 · 包与二进制检查"]
  Build --> Run["G3 · 运行与渲染证据"]
  Build --> Perf["G4 · 性能与压力数据"]
  Package --> Integrity["G5 · 校验版本、后端与矩阵完整性"]
  Run --> Integrity
  Perf --> Integrity
  Run -.->|交互声明另取证| HostTest["实际 Host 操作<br/>命中、语义、帧与截图"]
  Perf -.->|物理显示另取证| Display["T4 · 设备与呈现测量"]
  classDef host fill:#e1eee5,stroke:#5f826a,color:#193727
  classDef more fill:#f9ead9,stroke:#b27e50,color:#49311d
  class Package,Run,Perf,Integrity,Build host
  class HostTest,Display more
```

- **界面变更**需区分 [协议测试](../tools/test-protocol.mjs)、[离屏 Golden](../crates/cavetto-gpui-host-renderer/tests/visual_golden.rs) 和 [目标端 E2E](../tools/e2e/)。若改的是命中或焦点，补实际窗口输入和同帧断言。基准回调不能替代这条路径。
- **性能结论**按 [验收标准](ACCEPTANCE.md) 解释基准阶段。T0 为桥入口，T1 为 Scene 提交，T2/T3 为 Render 进入和完成。开发宿主的事件耗时有不同起点。标准矩阵未测的 GPU Present 与端到端显示延迟保留 `null`。
- **平台支持**：[#51 六端开发验收](CORE_ACTIONS.zh-CN.md) 在提交 `25a4d04` 上覆盖 Windows、Linux、macOS、Android 模拟器、iOS 模拟器及 Web（Chromium、Firefox、WebKit），共 772 次 CLI 输入与 209 张画面；这是 Foundation 开发版的版本限定证据，不代表正式分发、物理呈现或全部能力通过。旧 Hermes 标准矩阵仍独立保留。另需核对 [DOM-PLT](product/domains/platform-benchmark.md)、[运行工作流](../.github/workflows/cavetto-cross-platform-runtime.yml)、[性能工作流](../.github/workflows/cavetto-performance-suite.yml) 与 [包检查器](../tools/verify_package.py)。[标准基线](../benchmarks/results/standard-baseline.json) 记录的是 `c87e8fc`，不能替后续提交背书。

## 07 Core 与架构替换边界

**职责与实际入口。** 下图沿用 [PR #48](https://github.com/tims-SP/Cavetto/pull/48) 的六项职责。[Core](../crates/cavetto-core/src/lib.rs) 已接入可信应用的安装、激活、授权、资源租约、任务和呈现。该图为逻辑职责关系，不要求六个 crate 或每次调用穿过全部层级。可信 Rust 应用与 SpiderMonkey Foundation 是不同实现入口；通用 SDK、动态提供方及跨设备运行仍有设计工作。

```mermaid
flowchart TB
  Provider["App / Provider<br/>业务状态、数据、任务结果"] --> SDK["应用 SDK 与契约<br/>Solid、UI Kit、Feature、Host API"]
  Skin["Skin · 承担 Shell 角色<br/>首页、布局、导航策略"] --> SDK
  subgraph Core["Core · 协调职责"]
    direction LR
    AppCoord["Application · 激活与恢复<br/>Interoperability · 发现与调用"]
    Resources["Resource · 引用与租约<br/>Task/Event · 路由与订阅"]
    Access["Authorization · 主体与范围<br/>Presentation · 挂载与路由"]
  end
  SDK --> AppCoord
  SDK --> Resources
  SDK --> Access
  AppCoord --> Execution["执行宿主<br/>上下文、调度、代次"]
  Resources --> Services["Rust 服务与平台 Provider<br/>I/O、资源、OS 约束"]
  Access --> UIHost["UI Host · GPUI<br/>布局、输入、绘制、可信恢复"]
  Access --> Services
  classDef app fill:#e2ebf5,stroke:#607e9d,color:#192f48
  classDef proposal fill:#f9ead9,stroke:#b27e50,color:#49311d
  classDef host fill:#e1eee5,stroke:#5f826a,color:#193727
  class Provider,Skin,SDK app
  class AppCoord,Resources,Access proposal
  class Execution,Services,UIHost host
```

- [UI 后端设计](UI_BACKEND_ARCHITECTURE.md)（[#44](https://github.com/tims-SP/Cavetto/pull/44)）保留已接受的长期替换边界，当前仅使用 GPUI；不因此引入第二个后端、强制转换或重复布局。[Host 契约](FRAMEWORK_HOST_CONTRACT.md) 已获接受，能力的实现状态仍按功能记录。
- [#45 Shell](https://github.com/tims-SP/Cavetto/pull/45) 讨论用户可替换的首页。Desktop 支持侧栏、标签页和固定暂存板。它在下一帧回调检查视口尺寸和已加载的应用，再持久化选择。重启时可用 `--recover` 清除选择。Reading desk 支持并排与纵向布局。通用首页发布、可配置组件、真实输入探测和进程外自动恢复仍需单独验证。
- [包导入](../crates/cavetto-core/src/package.rs) 通过独立 SHA-256 或受信发布者的 Ed25519 签名校验包，再核对版本和依赖。安装和启动按阶段检查必需依赖，按需调用再解析具体提供方。匹配契约后仍需授权。[安装记录](../crates/cavetto-core/src/install.rs) 保留前一版本，更新首次激活失败或进程中断时恢复兼容选择。[数据迁移](../crates/cavetto-core/src/migration.rs) 仅支持停机转换有界的应用私有文件。外部操作和用户文件不会因此回滚。

### 引擎迁移的验证顺序

[#46](https://github.com/tims-SP/Cavetto/pull/46) 已确定 [SpiderMonkey 迁移计划](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md)。[引擎探针](SPIDERMONKEY_RUNTIME_PROBE.md) 验证了独立宿主中的部分执行与调试路径。[#50](https://github.com/tims-SP/Cavetto/pull/50) 的 [Linux CLI 验收](DEVTOOLS_CLI_ERGONOMICS_LOG.md#spidermonkey-and-linux-cli-acceptance) 使用 SpiderMonkey 128 无窗口目标，覆盖源码更新和目标身份检查。[Foundation 开发版](CORE_VERIFICATION.zh-CN.md) 使用 SpiderMonkey 153 实测 GPUI 输入、渲染、动画和文章保存。[#51 六端集成](CORE_ACTIONS.zh-CN.md) 已覆盖三桌面、两移动模拟器及三个浏览器。真机 iOS 与 Android、正式 Safari、相同负载的 Hermes 对照、Stencil 缓存及实际应用暂停调试仍需对应证据。默认开发引擎已切换，正式分发替换仍以 SM7 为准。

```mermaid
flowchart TD
  Base["SM0 固定引擎版本、工具链和对照基线"] --> Devices["SM1 验证原生嵌入、iOS 无 JIT 真机、Web Worker 与 Android"]
  Devices --> Costs["SM2 同负载比较性能、内存与包体"]
  Costs --> Feasible{"关键目标可行且成本可接受？"}
  Feasible -->|证据不足| Hold["保留现行路径，记录具体阻塞点"]
  Feasible -->|是| VM["SM3 验证实例隔离、异步、授权、中断和清理"]
  VM --> Cache["SM4 验证源码编译、Stencil 缓存与失效"]
  Cache --> Debug["SM5 验证实际目标断点、作用域与单步"]
  Debug --> Integrate["SM6 接回 Solid、事件、Scene、Motion 与开发工具"]
  Integrate --> Gate{"SM7 同一提交的六端制品与真实运行通过？"}
  Gate -->|否| Hold
  Gate -->|是| Replace["切换现行引擎，移除退役路径，保留原始证据"]
```

执行引擎拥有 VM 对象、编译格式、作业与调试机制。Rust Host 继续负责能力、平台语义和实际 UI。切换引擎无需同时引入第二个 UI 后端。评审时把「选用哪种引擎」和「哪些目标已通过切换条件」分别记录。

### 应用实例与挂载的关系

[#48 的身份与生命周期模型](https://github.com/tims-SP/Cavetto/blob/c45495a8eadcdec6802cbca46698fbe60d84f5d4/docs/CAVETTO_CORE_ARCHITECTURE.md) 按身份和责任建模。箭头表示关联，删除上游对象不意味着所有关联对象自动销毁。

```mermaid
flowchart LR
  App["Application<br/>稳定应用身份"] --> Install["Installation<br/>本地安装"]
  Install --> Release["Release<br/>当前激活版本"]
  App --> Instance["Instance<br/>逻辑实例"]
  Instance --> Gen["Generation<br/>执行代次"]
  Instance --> Surface["Surface 实例<br/>交互状态"]
  Surface --> Mount["Presentation<br/>一次挂载"]
  Mount --> Window["窗口与显示目标"]
  App --> Task["Provider 持有的 Task<br/>结果与持久记录"]
  App --> Private["应用私有数据"]
  Gen -.->|限定有效期| Handle["临时句柄与回调"]
```

- **切换 Skin**。先验证候选首页能正常激活，再提交选择并释放旧挂载的捕获和订阅。失败时由 Host 恢复已知可用入口，其他应用与任务按自身策略继续。
- **两个根出现相同节点号时**，[Presentation](../crates/cavetto-core/src/presentation.rs) 先核对挂载、存活代次和版本，再解析节点与监听器。Reading desk 为各根保留独立的 [Host 状态表](../crates/cavetto-gpui-host-renderer/src/host_state.rs)。卸载时释放捕获并恢复有效焦点。
- **重载或卸载**。拒绝旧代请求，核对句柄释放。业务任务的可恢复性由提供方声明。恢复历史记录与进程退出后继续执行需要分别证明。

### 多应用调度与迟到结果

**响应性研究**　[#47 · R6-C5](RESPONSIVENESS_ARCHITECTURE_RESEARCH.md#64-r6-c5--multi-app-execution-and-scheduling) 比较独立执行上下文与共享服务的调度。评估时可让 A 滚动，B 停在调试断点，后台提供方 C 正在为 A 解码图片。

```mermaid
flowchart TD
  Scroll["A 滚动"] --> UI["GPUI 处理已有内容与本地反馈"]
  Scroll --> Need["A 需要 C 的一张图片"]
  Paused["B 暂停"] --> Control["保留限定目标的恢复和清理通道"]
  Need --> Admit{"共享服务有任务、字节和回复容量吗？"}
  Admit -->|不足| Busy["在启动工作前报告繁忙或丢弃过期预取"]
  Admit -->|有| Decode["C 执行本次请求，保留请求标识"]
  Decode --> Validate{"交付时请求、代次、授权、挂载仍匹配吗？"}
  Validate -->|是| Bind["送回所属执行队列，更新对应视图"]
  Validate -->|否| Drop["丢弃过期绑定，确认资源释放"]
  Bind --> UI
```

实验应固定 A 的输入和 C 的内容，先测单独运行，再逐项加入 B 的干扰。在相同总预算下比较先到先服务和按应用公平分配。分别记录 JS 排队、共享服务等待、GPUI 帧耗时及内存，避免用一个总延迟推断原因。B 被暂停、请求超时和底层任务真正停止是三个不同状态。

本图仍是研究案例。[Core 执行线程](../crates/cavetto-core/src/execution.rs) 为每个 Rust 应用代次保留 16 个等待槽位。[回归测试](../crates/cavetto-core/tests/packages.rs) 让一个回调阻塞，同时验证另一应用继续执行、过期请求失效和新代次正常工作。被阻塞的本地代码仍可能继续运行。原生 JS 与 Web Worker 的隔离、真实调试暂停及公平调度需要各自取证。[#47 研究交接](RESPONSIVENESS_ARCHITECTURE_RESEARCH.md#8-r7-architecture-handoff) 已完成，20 个场景须逐项查验。

## 08 跨应用保存与生命周期

**SpiderMonkey 开发版**使用四个独立源码包。Reader 读取本地 RSS 或 Atom。Board 存储按正文摘要确定的引用，Files 负责确认目标、取消、写入和读回。原生导出到应用资料库，浏览器导出到站点存储。参见[应用约定](product/features/FTR-ECO-003-article-save.md)、[签名安装与恢复](product/features/FTR-ECO-004-signed-install.md)和[分目标验收记录](CORE_ACTIONS.zh-CN.md)。

**Reading desk 的实际流程。** [Foundation](../apps/foundation/src/lib.rs) 读取用户选定的本地 RSS，在暂存板保存文章引用，再由文件管理器写入新的文件。[Linux 窗口测试](../tools/test_core_desktop.py) 覆盖真实输入、冲突、取消与重启。

```mermaid
sequenceDiagram
  participant Reader as Feed Reader
  participant Board as 暂存板
  participant Core as Core 协调
  participant Files as 文件管理器
  participant Host as Host 与存储
  Reader->>Core: 发布文章版本，授权 Collect v1
  Core-->>Board: 发放有时限的读取租约
  Board->>Core: 请求保存资源
  Core->>Core: 核验版本、主体与范围
  alt 未授权或版本不兼容
    Core-->>Board: 返回原因，停止调用
  else 准入通过
    Core->>Files: 传递意图与有界资源引用
    Files->>Host: 在文件管理器面板中选择文件名
    Host-->>Files: 用户选择结果
    alt 用户取消
      Files-->>Core: 返回取消结果，不启动写入
    else 用户确认
      Files->>Host: 使用文件管理器自身的授权请求写入
      Host-->>Files: 实际结果、拒绝或冲突
      Files-->>Core: 提供方确认任务结果
    end
    Core-->>Board: 返回任务结果或取消状态
  end
```

- **授权分三层**，分别检查挂载 Surface、调用保存操作和访问目标存储的权限。资源引用不等于读写许可。拒绝或用户取消时停止相应步骤。调用者无需获取文件管理器的私有凭据。
- **生命周期相互独立**。安装版本、运行实例及代次、Surface 挂载和业务 Task 可以分别变化。关闭视图要释放相关焦点、捕获和订阅。任务能否继续取决于提供方与平台约定，取消请求也要等提供方确认最终结果。
- **结果核对**应查看实际文件和回执。[任务实现](../crates/cavetto-core/src/tasks.rs) 先返回快照，再合并推送后续进度。写入中断且缺少最终证据时，重启后按结果未知处理，先查目标再决定是否重试。[通用 Task/Event 设计](APPLICATION_TASK_EVENT_DESIGN.md) 的跨进程订阅和完整游标恢复仍需单独验证。

**桌面调用路径。** Desktop 处理暂存板自有内容时调用 `Core::save_owned`。提供方需通过 Save v1 授权和文件选择检查。对于其他应用借出的内容，仍需原始所有者的委托。较大的资源可由 [Exchange](../crates/cavetto-core/src/exchange.rs) 先生成有界副本，再按租约分块读取。每次读取都重新检查授权。

**两个产品入口的范围。** [基础应用计划](BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) 和[生态架构第 16 节](APPLICATION_ECOSYSTEM_ARCHITECTURE.md) 以三应用协作为最小验收。Desktop 另提供图片、视频和电子书等入口，文件管理器可以连接 WebDAV。桌面应用的共享目录、剪贴板和外部播放器不在 Reading desk 的验收范围内。笔记与音频播放器仍是候选。

## 09 迭代与评审清单

**建议从一个可观察的行为变化开始。** 在 [产品目录](product/catalog.json) 选最接近的 ID，查询归属与直接消费者。仅当消费者的公开契约继续变化时，再沿该方向检查影响。

```mermaid
flowchart TD
  Change["描述可观察的行为变化"] --> Owner["确认归属域与现有契约"]
  Owner --> Public{"公开契约需要变化吗？"}
  Public -->|否| Local["在所属模块修改实现与回归测试"]
  Public -->|是| Impact["查询直接消费者，核对实际调用"]
  Impact --> Update["更新契约、实现与受影响的消费者"]
  Local --> Proof["按行为选择协议、Host 或平台测试"]
  Update --> Proof
  Proof --> Check{"证据覆盖预期结果和失败路径吗？"}
  Check -->|否| Gap["定位缺口，修复或标明未验证范围"]
  Gap -->|补测| Proof
  Check -->|是| Review["记录结果，按需同步流程与目录"]
```

| 改动场景 | 先判断的边界 | 建议验证的行为 |
|---|---|---|
| 新增 UI Kit 开关 | 既有原语能否表达状态、焦点和键盘行为 | 切换一次只通知一次，卸载后旧监听器不再触发 |
| 新增 Scene 属性 | JS 编码、Rust 解码、布局与语义投影是否一致 | 合法批次生效，混入非法操作时整批保留旧版本 |
| 改动动画或变换 | 基础值、有效值与命中坐标分别归谁 | 中途重定向，核对同帧视觉位置与实际命中 |
| 接入平台服务 | 能力、可用性、授权和资源寿命能否分别报告 | 缺硬件、拒绝、撤销后重试，核对真实资源已释放 |
| 新增开发命令 | 共享操作、角色、租约与结果结构能否复用 | 客户端语义一致，过期目标被拒，失败可定位 |
| 调整引擎或后端 | 可替换细节是否限制了应用契约 | 同一目标比较行为、错误、调试与成本，单列未测项 |

**给开关增加新交互时**，先用前两条命令核对 Host Renderer 的现有能力。若只需组合已有属性，改组件并用真实输入验证。若要扩展 Host 契约，再追踪协议、渲染、语义查询和直接使用它的组件。

```sh
python3 tools/docs_catalog.py --context FTR-SCN-002
python3 tools/docs_catalog.py --impact CTR-HOST-CONTRACT-0.1
npm run test:protocol
python3 tools/docs_catalog.py --check
```

**PR 说明建议**写清行为变化、状态所有者、受影响契约、失败与恢复、实际测到的阶段和未验证范围。按 [开发工作流](DEVELOPMENT_WORKFLOWS.md) 补目标测试。依 [AGENTS.md](../AGENTS.md) 的架构介绍维护原则，实质改变职责、依赖、执行流程、所有权、平台或可替换边界时，在同一变更中更新相关介绍与图。局部修改不改变架构语义时无需更新总览；仅在链接失效时修正入口。研究不改变当前实现描述，可标注目标或候选方案。目录元数据变更遵循 [生成规则](product/README.md)。

## 10 追溯与维护

**按决策追溯实现。** 原始评审以 `09101cb` 的 394 个跟踪文件与 620 条可达提交为范围，扫描 #1–48 的完整变更集。下表保留当时的历史依据，当前行为以本文链接的源码和测试为准。

| 依据 | 读图时的含义 |
|---|---|
| [#7](https://github.com/tims-SP/Cavetto/pull/7) · [#8](https://github.com/tims-SP/Cavetto/pull/8) · [#10](https://github.com/tims-SP/Cavetto/pull/10) | 早期重放、真实字节码批次与平台对齐解释了协议来源。旧快照不能证明当下窗口输入。 |
| [#12](https://github.com/tims-SP/Cavetto/pull/12) · [#34](https://github.com/tims-SP/Cavetto/pull/34) · [#42](https://github.com/tims-SP/Cavetto/pull/42) | 目录管理决策、开发与验证三种状态。旧文中的 planned 字样要回到契约、代码和证据核对。 |
| [#16](https://github.com/tims-SP/Cavetto/pull/16) · [#17](https://github.com/tims-SP/Cavetto/pull/17) · [#27](https://github.com/tims-SP/Cavetto/pull/27) | UI Kit、Cavetto 命名和 Solid 单框架收敛。早期多框架结果仅用于历史比较。 |
| [#28](https://github.com/tims-SP/Cavetto/pull/28) · [#29](https://github.com/tims-SP/Cavetto/pull/29) · [#30](https://github.com/tims-SP/Cavetto/pull/30) · [#41](https://github.com/tims-SP/Cavetto/pull/41) | 平台 Provider、合成与动画有各自的执行位置。GPUI 上游改动需查 [源码准备](../tools/prepare_gpui_source.py) 和 [补丁](../tools/patch_zed_compositor.py)。 |
| [#31](https://github.com/tims-SP/Cavetto/pull/31) · [#32](https://github.com/tims-SP/Cavetto/pull/32) · [#33](https://github.com/tims-SP/Cavetto/pull/33) · [#35](https://github.com/tims-SP/Cavetto/pull/35) | 前两项关闭说明指向 #33。#35 保存该轮标准基线。开发工具和性能数据需按提交对应。 |
| [#40](https://github.com/tims-SP/Cavetto/pull/40) · [#43](https://github.com/tims-SP/Cavetto/pull/43) | 原生预构建已切到项目自托管发布，Android 对齐 NDK。旧 Ibex 说明不能用作当前构建参数。 |

**核对历史快照时**，[评审记录](ARCHITECTURE_PR_REVIEW.zh-CN.md) 描述的是 #44–48 当时的分支状态。#46 的引擎决策、#47 的研究以及 #51 的六端开发版已进入主干；#48 的总体设计仍为工作基线，未因交付首个切片而整体冻结。文档合并与产品验收分别记录，原评审中的待办需结合当前代码重新判断。

**维护图源**时直接编辑正文中的 Mermaid。变更时只复核受影响的入口和消费者，更新基线与对应连线，预览图形并运行 `python3 tools/docs_catalog.py --check`。目录检查只证明元数据及链接符合规则，架构语义需核对源码、有效契约和证据。保留实现、已接受方向与候选研究的边界，删除失效的当前描述，而非维护第二份架构总览。保留 [历史证据](../benchmarks/results/README.md) 的原始上下文。

## Node.js API 兼容研究（独立、显式启用，未成为默认运行时）

**后续执行规划（待执行）：** [Linux 优先 / 六端集中对齐](NODE_API_COMPAT_LINUX_FIRST_PLAN.md)。A01–A08 建立 Linux 基线与 CI 分流，R8.2–R13 先在 Linux 实现及验收共同契约，整体收束后集中完成六端 Provider 对齐及实际运行，最后单独验收生产 Runtime/GPUI/DevTools 接入。此为迭代和验收节奏调整，不表示现有六端工作流已经分流或未实现能力已经上线。

研究入口：[Node async compatibility](../tools/node-compat/README.md)。真实 Core 的 generation worker 仍独占 SpiderMonkey JSAPI；共享 Tokio reactor 负责具备 Capability 授权的 TCP/TLS I/O 和计时器，并以就绪事件唤醒宿主。现有 DynamicPermissionEngine 持有 endpoint scope、handle 与撤销取消通知；Rust 接收缓冲区所有权交给 JS 外部 ArrayBuffer，异步写入保留一次安全复制。当前 headless coordinator 尚未接入 GUI 的生产调度；Web 仅验证纯 JS 模块，不承诺浏览器直连 TCP。六端证据由独立 CI 分别记录运行或构建，不能将历史六端 Core 验证视为新兼容层结果。


兼容层 P0：HTTP(S) 客户端复用同一 TCP/TLS 连接能力（现阶段仅单授权目标，不另做生产网关策略）；`storage.app.files` 与 `network.dns.lookup` 由同一 DynamicPermissionEngine 授权，App 私有目录由 cap-std 管理，DNS 结果不能自动扩张 TCP 授权。Rust 阻塞任务通过 Core 的 Tokio 线程池调度、在返回时检查权限；二进制输入采用有界所有权复制，输出复用 External ArrayBuffer。gzip/deflate 的一次性原生计算使用 flate2，流式语义及 Web 使用统一 npm codec；Web 宿主网络和文件能力尚未接入。明确不适配 Node `vm`；不以 eval 仿真隔离语义。详见 [兼容研究入口](../tools/node-compat/README.md)。

R5 HTTP/1.1 入站由 Hyper + Tokio 解析和管理，JS 适配 Node 接口和 npm 框架；TLS 身份、精确回环监听权限、限额与撤销由 Rust 宿主决定。HTTP→WebSocket 使用同一物理连接资源凭证（SocketLease），待处理 JS 请求仅持弱引用；入站和出站共享原子限额，监听 backlog 不等于活动连接权限。真实 HTTP/HTTPS/WS/WSS 运行与原生资源撤销由跨端测试验证。Web 仅验证纯模块及宿主边界，尚未接入网络网关；生产 GUI 调度集成仍待验证。


R6：Crypto 的增量状态、随机数、密钥与有界密码计算进入 generation 所有的 Rust provider；同步 TypedArray 借用仅发生在 SpiderMonkey no-GC 区域，异步任务持一次 owned copy，结果沿用 External ArrayBuffer。AsyncLocalStorage 通过 mozjs JobQueue 宿主数据与微任务调度保留原生 await 上下文，生命周期由 GC 跟踪和 generation 关闭管理，不将上下文视为能力授权。TLS 可显式选择 rustls AWS-LC provider（ring 仍为默认兼容路径）；证书校验和权限边界不变。显式 node-compat-web 构建复用同一 Rust Crypto/二进制 provider 与 JobQueue，浏览器随机源经过既有 WASI random_get；Worker 中同步计算、异步 Promise 反馈，不宣称有原生后台密码线程。Web 网络/文件/定时器网关与完整 async_hooks 生命周期尚未实现。详见 [R6 实现范围](../tools/node-compat/README.md#r6-cryptography-and-native-async-context)。


R4：Node 文件能力在同一 App 私有目录与 Capability Engine 下增加 generation 所有的虚拟描述符；文件资源的授权登记和撤销回调统一由现有权限引擎负责，原生清理在有界独立任务中执行而不在授权锁内做 OS I/O。文件流按块调度，不再读取整个文件；读取输出继续使用 External ArrayBuffer，公开 Read API 按 Node 语义填充调用者缓冲区。流式压缩的便携实现增加固定版本校验和输出/单次计算上限，以支持可控取消；Node 官方测试参考进程隔离于 Cavetto ESM 配置。HTTP Server、完整 DNS 查询与 Web 宿主 I/O 仍待接入。

R7：非对称 KeyObject / CryptoKey 仍使用同一 generation Rust 密钥表与有界任务队列。RSA/ECDSA/Ed25519 签名委托 ring，RustCrypto 仅负责标准密钥编码、曲线点校验与签名编码转换。KeyObject→CryptoKey 与原生异步任务共享 Rust 密钥引用，宿主检查算法、用途、可导出属性；仅明确导出操作向 JS 返回密钥材料。同步消息直接借用，异步消息一次所有权复制；关闭 generation 时拒绝后续任务并回收密钥及外部缓冲区。Web Worker 无原生后台密码计算，兼容性通过不等于吞吐量对齐。详见 [R7 实现范围](../tools/node-compat/README.md#r7-asymmetric-signing-and-key-interoperability)。

R8.1：对称 Cipher 状态统一由 generation Rust Crypto provider 持有。CBC/CTR 复用 RustCrypto，完整数据块直接借用 SpiderMonkey 输入并写入独立 Rust 输出；GCM/ChaCha20-Poly1305 复用 ring 的整消息认证接口，采用有界缓冲、原地加解密且认证完成后才释放明文，不宣称完整 Node AEAD 流式输出语义。Node SecretKey、WebCrypto 密钥转换与异步计算共享零化 Rust Arc 租约；桥接复制仅发生于密钥初次导入、异步输入快照或必要的小块组装，输出沿用 External ArrayBuffer（有界回退）。已有 generation 关闭与资源清理边界不变；Web 不增加原生后台线程。见 [R8.1 实现范围](../tools/node-compat/README.md#r81-streaming-symmetric-cipher-and-key-ownership)。
