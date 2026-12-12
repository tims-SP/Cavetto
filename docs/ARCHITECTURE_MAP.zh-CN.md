# Cavetto 架构流程与迭代指南

**主干结论**　[main · 09101cb](https://github.com/tims-SP/Cavetto/commit/09101cb373805296a5c1703001e9eceed81394f0) 的应用路径仍是 Solid 2 → Hermes → Rust Scene → GPUI。当前开发宿主运行单应用。多应用 Core、用户可替换的 Shell、SpiderMonkey 迁移和响应性研究分属不同提案，均未进入这次核对的主干实现。

**使用方法**　改功能时先定位状态的所有者，再沿事件与数据流查直接调用方。改公开契约时从第 09 节开始。所有图都能直接编辑 Markdown 中的 `mermaid` 文本。

- **现有实现与验收**　[系统全景](#01-系统全景) · [点击到绘制](#02-一次点击如何变成一帧) · [动画与帧](#动画与帧的一致性) · [平台分叉](#03-六个平台在哪里分叉) · [能力与授权](#04-平台能力与授权) · [开发控制](#05-开发控制与证据) · [验收边界](#06-验收能证明到哪一步)
- **候选方案与研究**　[Core 与替换边界](#07-候选架构与替换边界) · [迁移判断](#引擎迁移的验证顺序) · [实例与挂载](#应用实例与挂载的关系) · [多应用调度](#多应用调度与迟到结果) · [跨应用保存](#08-候选协作流程与生命周期)
- **开发与评审建议**　[改动判断与测试选择](#09-迭代与评审清单) · [历史依据](#10-追溯与维护)

[核查记录与 PR #1–48 索引](ARCHITECTURE_PR_REVIEW.zh-CN.md) 保留了各分支的版本、证据与冲突分析。图中的连线表示交互或责任关系。查编译依赖时请看 [Cargo 工作区](../Cargo.toml) 和各模块清单。行为以归属域及其契约为准，状态查 [产品目录](product/catalog.json)。

## 01 系统全景

**应用决定业务状态，Rust Scene 保存已提交的界面结构，GPUI Host 负责实际交互与呈现。** DevTools 接入同一个运行目标。下图按职责展开，原生与 Web 的具体部署见图 03。

```mermaid
flowchart TB
  App["应用与 UI Kit<br/>组件、状态、监听器"] --> Solid["Solid 2 · Hermes<br/>通用渲染器与 JS 节点"]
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
- **组合入口**在 [start_dev_host](../crates/cavetto-dev-host/src/lib.rs)。它装配一份 Bundle、JS 工作线程、共享 Scene 和开发服务。产品级多应用协调仍是 [DOM-ECO](product/domains/application-ecosystem.md) 的设计问题。

## 02 一次点击如何变成一帧

**原生路径，以能触发状态变更的 Solid 按钮为例。** 图中角色按职责分列，JSI 调用和 Scene 提交发生在 JS 工作线程内。实线是调用或消息，虚线是结果或唤醒。

```mermaid
sequenceDiagram
  participant Window as GPUI 窗口
  participant Worker as JS 工作线程
  participant App as Solid 应用
  participant Scene as Rust Scene
  participant Shared as 共享状态
  Window->>Worker: 命中 → DispatchEvents
  Worker->>App: 分发至 JS 监听器
  Worker->>App: 微任务 → __cavettoTick
  App->>Scene: 刷新 Solid 与 Scene，发出 JSI 批次
  alt 非空批次全部成功
    Scene-->>Worker: 提交新 revision
  else 空批次
    Scene-->>Worker: 保持当前 revision
  else 解码或应用失败
    Scene-->>Worker: 返回错误，保留上次提交
  end
  Worker->>Shared: 更新可见 Scene 副本
  Worker-->>Window: 唤醒 UI
  Shared-->>Window: 提供最新已提交的 Scene
  Window->>Window: 布局与绘制
  Window->>Shared: 记录帧、几何、焦点与版本
```

- **线程边界**见 [RootHostView 与 LiveBridge](../crates/cavetto-dev-host/src/lib.rs)、[JSI 分发](../crates/cavetto-hermes-bridge/src/hermes_shim.cc) 和 [Solid 入口](../apps/solid/main.jsx)。监听器闭包留在 JS。事件排队后，由工作线程调用 `__cavettoDispatchEvent`，再通过 `__cavettoTick` 依次刷新 Solid 与 Scene。
- **事务边界**见 [flush 与 dispatchHostEvent](../shared/scene.js)、[apply_mutation_batch](../crates/cavetto-hermes-bridge/src/lib.rs) 和 [Scene::apply_mutations](../crates/cavetto-scene-mutation/src/lib.rs)。一次提交只覆盖当前批次。批次失败时保留原 Scene，已发生的 JS 业务副作用不会自动回滚。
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
- **回归建议**。一个控件在移动中改变目标时，验证当前位置的真实点击，同时验证旧位置不再误触。再让消费者落后于 [Scene 指令日志](../crates/cavetto-scene-mutation/src/lib.rs) 的保留窗口，检查遗漏指令如何被发现或恢复。连续交付仍需实测。

## 03 六个平台在哪里分叉

**原生把已提交的 Scene 交给 UI，Web 把批次送回浏览器再提交。** 两条路复用 Scene 语义及渲染器代码，各自持有运行时实例。箭头只画前向更新。

```mermaid
flowchart TB
  Build["JSX → JS Bundle<br/>hermesc → HBC"]
  Build --> NativeVM["原生 · JS 工作线程<br/>Hermes + JSI"]
  Build --> WebWorker["Web · 专用 Worker<br/>Hermes WASM"]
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
  class NativeVM,NativeScene,RootHostView,Desktop,iOS,Android native
  class WebWorker,WebScene,WebHost,Browser web
```

- **构建**由 [Babel 与 esbuild 打包](../tools/build.mjs)、[HBC 编译](../crates/cavetto-hermes-bridge/src/bin/compile-hbc.rs) 和 [引擎构建配置](../tools/matrix_spec.json) 衔接。引擎版本、制品和支持的 CPU 以构建配置为准。
- **原生**的 [Android](../crates/cavetto-dev-host-android/src/lib.rs) 和 [iOS](../crates/cavetto-dev-host/src/bin/cavetto-dev-host-ios.rs) 复用开发宿主。[Android 后端](../crates/cavetto-gpui-android-backend/) 适配平台，通用语义留在 [共享渲染器](../crates/cavetto-gpui-host-renderer/src/renderer.rs)。
- **Web** 的 [Worker](../platforms/web/cavetto-hermes-worker.js) 与 [浏览器桥](../platforms/web/cavetto-web-runtime.js) 交换批次和事件。[Web Host](../crates/cavetto-gpui-web-host/src/lib.rs) 执行提交及绘制。开发调试另经 [WebProxyHostDriver](../crates/cavetto-dev-host/src/bin/cavetto-web-bridge.rs)，它不承担浏览器绘制。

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
- **多应用隔离**仍需验证。当前授权表按 capability ID 查找，[ExecutionContext](../crates/cavetto-evidence-store/src/envelope.rs) 记录会话与代次。扩展到多应用前，用两个请求同一能力的应用验证独立授权。撤销 A 时，检查 A 的真实资源已释放、B 的独立授权仍然有效。句柄被标记为失效只是第一项证据。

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
- **平台支持**需核对 [DOM-PLT](product/domains/platform-benchmark.md)、[运行工作流](../.github/workflows/cavetto-cross-platform-runtime.yml)、[性能工作流](../.github/workflows/cavetto-performance-suite.yml) 与 [包检查器](../tools/verify_package.py)。[标准基线](../benchmarks/results/standard-baseline.json) 记录的是 `c87e8fc`，不能替后续提交背书。

## 07 候选架构与替换边界

**评审视图，未合并。** [PR #48](https://github.com/tims-SP/Cavetto/pull/48) 将 Core 划为六项逻辑职责。连线表示需要协调的责任，实际请求只经过相关方。框内项目不预设 crate 数量、进程或线程拓扑。

```mermaid
flowchart TB
  Provider["App / Provider<br/>业务状态、数据、任务结果"] --> SDK["应用 SDK 与契约<br/>Solid、UI Kit、Feature、Host API"]
  Skin["Skin · 承担 Shell 角色<br/>首页、布局、导航策略"] --> SDK
  subgraph Core["候选 Core · 协调职责"]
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

- [#44 UI 后端](https://github.com/tims-SP/Cavetto/pull/44) 保留未来替换的契约边界，GPUI 仍是当前后端。[#46 引擎](https://github.com/tims-SP/Cavetto/pull/46) 提议迁至 SpiderMonkey。先验证 iOS 无 JIT、Web Worker/WASM、调试和成本，再替换 Hermes 相关路径。
- [#45 Shell](https://github.com/tims-SP/Cavetto/pull/45) 将首页交给可选应用。可信选择、恢复和同意界面归 Host。[#47 响应性研究](https://github.com/tims-SP/Cavetto/pull/47) 讨论提交、激活与呈现分离。Scene 复制成本需测量，不能预判瓶颈。
- [#48 计划](https://github.com/tims-SP/Cavetto/blob/c45495a8eadcdec6802cbca46698fbe60d84f5d4/docs/CAVETTO_CORE_IMPLEMENTATION_PLAN.md) 的早期验证重点是两个应用独立激活、授权和重载，两个根在同一 Host 内正确命中。重叠的本地节点 ID 与旧代事件应有回归用例。DevTools 按目标附着，沿用图 05 的控制边界。

### 引擎迁移的验证顺序

[#46 的迁移计划](https://github.com/tims-SP/Cavetto/blob/3333c3bbc31914132084741f6d06325eed3a1728/docs/SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md) 在分支内指定 SpiderMonkey 为目标。下图按验收问题归组。所有阶段都需新证据，不能沿用 Hermes 的通过记录。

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

执行引擎拥有 VM 对象、编译格式、作业与调试机制。Rust Host 继续负责能力、平台语义和实际 UI。即使引擎方案获批，也无需同时引入第二个 UI 后端。评审时把「选用哪种引擎」和「哪些目标已通过切换条件」分别记录。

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
- **两个根出现相同节点号**。现有 [Host 状态表](../crates/cavetto-gpui-host-renderer/src/host_state.rs) 在表内使用本地节点号。新增多根时要按实际根、挂载与代次路由事件，验证焦点、拖动捕获与回调不会串到另一个根。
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

本图是研究案例。当前 [原生工作线程](../crates/cavetto-dev-host/src/lib.rs) 和 [Web 消息桥](../platforms/web/cavetto-web-runtime.js) 的单应用路径不能证明上述隔离。R6-C6 和 R6-C7 已梳理从输入到显示的帧链路与开发工具的证据边界。[R7 研究交接](RESPONSIVENESS_ARCHITECTURE_RESEARCH.md#8-r7-architecture-handoff) 列出各领域的验证方法，20 个场景均待实测。

## 08 候选协作流程与生命周期

**评审示例，尚待实现与验证。** 用 [#48 的首个产品场景](https://github.com/tims-SP/Cavetto/blob/c45495a8eadcdec6802cbca46698fbe60d84f5d4/docs/CAVETTO_CORE_ARCHITECTURE.md) 检查跨应用权限。示例选择由暂存板发起保存，具体交互仍由提供方定义。

```mermaid
sequenceDiagram
  participant Reader as Feed Reader
  participant Board as 暂存板
  participant Core as Core 协调
  participant Files as 文件管理器
  participant Host as Host 与存储
  Reader->>Board: 收集 Article 引用
  Board->>Core: 请求保存资源
  Core->>Core: 核验版本、主体与范围
  alt 未授权或版本不兼容
    Core-->>Board: 返回原因，停止调用
  else 准入通过
    Core->>Files: 传递意图与有界资源引用
    Files->>Host: 挂载文件管理器的目标选择界面
    Host-->>Files: 用户选择结果
    alt 用户取消
      Files-->>Core: 返回取消结果，不启动写入
    else 用户确认
      Files->>Host: 使用文件管理器自身的授权请求写入
      Host-->>Files: 实际结果、拒绝或冲突
      Files-->>Core: 提供方确认任务结果
    end
    Core-->>Board: 路由最终回执
  end
```

- **授权分三层**，分别检查挂载 Surface、调用保存操作和访问目标存储的权限。资源引用不等于读写许可。拒绝或用户取消时停止相应步骤。调用者无需获取文件管理器的私有凭据。
- **生命周期相互独立**。安装版本、运行实例及代次、Surface 挂载和业务 Task 可以分别变化。关闭视图要释放相关焦点、捕获和订阅。任务能否继续取决于提供方与平台约定，取消请求也要等提供方确认最终结果。
- **验收时**用真实内容核对目的地，覆盖授权撤销、冲突和回执丢失。结果未知先查回执或目标，再按幂等约定重试。重连通过快照与游标恢复，遇缺口重新同步。参见 [应用生态](APPLICATION_ECOSYSTEM_ARCHITECTURE.md) 与 [Task/Event](APPLICATION_TASK_EVENT_DESIGN.md)。

**范围分歧**　主干的 [基础应用计划](BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) 在 Phase E 指定上述三个应用，[生态架构第 16 节](APPLICATION_ECOSYSTEM_ARCHITECTURE.md) 则列出文件管理器、笔记、图片库、视频播放器和最小消费应用。[#48](https://github.com/tims-SP/Cavetto/pull/48) 提议先验证三应用协作，再按证据扩大范围。该顺序仍待评审。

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

**PR 说明建议**写清行为变化、状态所有者、受影响契约、失败与恢复、实际测到的阶段和未验证范围。按 [开发工作流](DEVELOPMENT_WORKFLOWS.md) 补目标测试。若跨边界调用或所有权改变，同步修改对应图。仅替换内部实现时按需更新定位链接。目录元数据变更遵循 [生成规则](product/README.md)。

## 10 追溯与维护

**按决策追溯实现。** 本次以主干 `09101cb` 的 394 个跟踪文件与 620 条可达提交记录为范围，扫描 #1–48 的完整变更集，并重点复核入口、跨域调用、验收脚本和架构讨论。下表选出影响当前架构判断的变更。

| 依据 | 读图时的含义 |
|---|---|
| [#7](https://github.com/tims-SP/Cavetto/pull/7) · [#8](https://github.com/tims-SP/Cavetto/pull/8) · [#10](https://github.com/tims-SP/Cavetto/pull/10) | 早期重放、真实字节码批次与平台对齐解释了协议来源。旧快照不能证明当下窗口输入。 |
| [#12](https://github.com/tims-SP/Cavetto/pull/12) · [#34](https://github.com/tims-SP/Cavetto/pull/34) · [#42](https://github.com/tims-SP/Cavetto/pull/42) | 目录管理决策、开发与验证三种状态。旧文中的 planned 字样要回到契约、代码和证据核对。 |
| [#16](https://github.com/tims-SP/Cavetto/pull/16) · [#17](https://github.com/tims-SP/Cavetto/pull/17) · [#27](https://github.com/tims-SP/Cavetto/pull/27) | UI Kit、Cavetto 命名和 Solid 单框架收敛。早期多框架结果仅用于历史比较。 |
| [#28](https://github.com/tims-SP/Cavetto/pull/28) · [#29](https://github.com/tims-SP/Cavetto/pull/29) · [#30](https://github.com/tims-SP/Cavetto/pull/30) · [#41](https://github.com/tims-SP/Cavetto/pull/41) | 平台 Provider、合成与动画有各自的执行位置。GPUI 上游改动需查 [源码准备](../tools/prepare_gpui_source.py) 和 [补丁](../tools/patch_zed_compositor.py)。 |
| [#31](https://github.com/tims-SP/Cavetto/pull/31) · [#32](https://github.com/tims-SP/Cavetto/pull/32) · [#33](https://github.com/tims-SP/Cavetto/pull/33) · [#35](https://github.com/tims-SP/Cavetto/pull/35) | 前两项关闭说明指向 #33。#35 保存该轮标准基线。开发工具和性能数据需按提交对应。 |
| [#40](https://github.com/tims-SP/Cavetto/pull/40) · [#43](https://github.com/tims-SP/Cavetto/pull/43) | 原生预构建已切到项目自托管发布，Android 对齐 NDK。旧 Ibex 说明不能用作当前构建参数。 |

**合并前核对**　截至上述快照，#44–48 均为文档或目录变更。#44 与 #45 共同修改生态域定义，#44 与 #46 共同修改 Host 契约及生成目录，#46 与 #48 共同修改文档导航。合并时保留各自归属，按 [产品目录](product/catalog.json) 核对契约状态，再重新生成只读视图。#46 的两个功能文档还需修正指向引擎设计与迁移计划的链接。

**维护图源**时直接编辑正文中的 Mermaid。变更时复核相关入口和消费者，更新基线与对应连线，预览图形并运行目录检查。图 07–08 反映评审时点，提案合并后先核对最终契约，再按实际接入与验收范围移动边界。保留 [历史证据](../benchmarks/results/README.md) 的原始上下文。
