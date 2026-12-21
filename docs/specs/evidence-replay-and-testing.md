# Evidence Store、确定性回放与测试标准规范

> **Status:** 现行契约与全仓测试标准（合并原 `PERSISTENT_EVIDENCE_STORE_DESIGN`、`RUNTIME_EVIDENCE_EVENT_CATALOG`、`DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN`、`TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN`、`DEBUG_FIRST_TESTING_STANDARD`、`BROWSER_ENGINE_AND_EXTREME_BENCHMARK_PLAN`；对应 `CTR-EVIDENCE-STORE`、`CTR-RUNTIME-EVENT-CATALOG`、`CTR-REPLAY-0.1`、`CTR-COVERAGE-0.1`、`CTR-DEBUG-FIRST-TEST-0.1`、`CTR-TEST-RUN-0.1`）。

## 系统位置与跨域耦合

- **分层归属**：`cavetto-evidence-store`（L1 SQLite 持久化、记录信封与视觉基准比对）、`cavetto-runtime`（L3 录制/回放、Test Run/Step、Coverage Ledger、[Scenario](../../crates/cavetto-runtime/src/test_run.rs::TestRunEngine::start_run)）、`@cavetto/devtools-redux`（L5 [Redux](../../crates/cavetto-runtime/src/recording.rs::ReplayTargetSession::apply_entry) 状态快照适配器）。
- **必须联检的邻居**：
  - 改记录信封、因果 Trace 或脱敏字段 → 必须联检 [Capability & Platform](capability-and-platform.md)（权限/网络审计事件）与 [DevTools 控制面](dev-runtime-control-plane.md)（操作回执与干预溯源）。
  - 改回放或动效快照 → 必须联检 [Motion 规范](motion.md)（虚拟时钟对齐）与 [Scene & Host](scene-and-host.md)（真实帧采集）。
  - 视觉黄金测试具体契约 → [`FTR-TST-009`](../product/features/FTR-TST-009-visual-regression-testing.md)。
- **核心代码符号**：[`SqliteEvidenceStore`](../../crates/cavetto-evidence-store/src/store.rs::SqliteEvidenceStore)、[`EvidenceRecordEnvelope`](../../crates/cavetto-evidence-store/src/envelope.rs::EvidenceRecordEnvelope)、[`GoldenManifest`](../../crates/cavetto-evidence-store/src/visual.rs::GoldenManifest)、[`OperationTracker`](../../crates/cavetto-runtime/src/operations.rs::OperationTracker)、[`ReplayTargetSession`](../../crates/cavetto-runtime/src/recording.rs::ReplayTargetSession)、[`CoverageLedger`](../../crates/cavetto-runtime/src/coverage.rs::CoverageLedger)、[`TestRunEngine`](../../crates/cavetto-runtime/src/test_run.rs::TestRunEngine)、[`createCavettoReduxMiddleware`](../../packages/cavetto-devtools-redux/index.js#createCavettoReduxMiddleware)、[`record.schema.json`](../../schemas/evidence/0.2/record.schema.json#/properties/record_id)。

---

## 1. Persistent Evidence Store 与事件目录

- **单一持久化底座（[`SqliteEvidenceStore`](../../crates/cavetto-evidence-store/src/store.rs::SqliteEvidenceStore)）**：所有 Span、Event、Log、Observation、Intervention、Test Run/Step、Recording/Replay 元数据与内容寻址制品（PNG/Trace）统一持久化至 SQLite [Evidence Store](../../crates/cavetto-evidence-store/src/store.rs::SqliteEvidenceStore)；禁止业务层或前端另建第二套证据库。
- **统一信封与 Trace 传播（[`EvidenceRecordEnvelope`](../../crates/cavetto-evidence-store/src/envelope.rs::EvidenceRecordEnvelope)）**：记录必须携带 `RecordKind`、`PersistenceClass`、来源演员/通道、[代次](runtime-and-core.md)/修订号。有活跃跨度或干预时，还要写入对应的 `trace_id`、`span_id` 或 `InterventionRef`；密钥、Token 与敏感 URL 参数必须在落盘前脱敏。
- **视觉基准原则（[`GoldenManifest`](../../crates/cavetto-evidence-store/src/visual.rs::GoldenManifest)）**：使用真实帧采集与独立预期像素比对，禁止重构 [Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene) 截图冒充真实绘制，禁止失败后自动覆写 Golden 基线。

### 1.1 存储和协议版本

[RuntimeServices::open](../../crates/cavetto-runtime/src/lib.rs::RuntimeServices::open) 在宿主数据目录下使用 `system/evidence-v2/evidence.sqlite` 和 `system/evidence-v2/artifacts/`。SQLite 的 `user_version` 与 `store_meta.schema_version` 均为 3。记录遵循 [0.2 Schema](../../schemas/evidence/0.2/record.schema.json)，`envelope_version` 为 2。诊断包的 `bundle_version` 为 `0.2`，录制的 `format_version` 为 2。物理数据库、记录信封和事件载荷分别版本化。旧文件原位保留，使用原版本的宿主与代码读取。新宿主拒绝把旧库重新初始化或把旧录制当作当前格式回放。

### 1.2 输入证据与回执

[HostInputObserver](../../crates/cavetto-runtime/src/host_input.rs::HostInputObserver) 在原生 JS 队列接收当前代次的输入后记录分发。队列已合并的输入按实际送达的事件计。用户事件的 `origin.actor` 为 `user`，`origin.channel` 为 `host_ui`。原生用户事件按 `best_effort` 写入，验收时应一起核查 `session.status` 中的 `storeHealth` 和丢失计数。单独的用户事件允许没有跟踪跨度。Web Bridge 在收到并核对浏览器事件后记录对应来源。

开发控制面的 `host.input` 成功分发后，由 [OperationTracker](../../crates/cavetto-runtime/src/operations.rs::OperationTracker) 写入可按回执关联的 `host.input.dispatched`。其 `producer.kind` 为 `host`，`payload_version` 为 1。载荷只包含 `backend`、`host_event_id`、`input_kind`、`scene_revision` 及可选的 `target_element_id`，不包含输入文本、按键值和剪贴板内容。主动录制的回放步骤另有独立载荷，须按敏感数据管理。直接调用 `framework.invoke` 不会产生宿主输入分发记录。

通过 `trace.query` 传入 `eventName` 和 `operationId`，核对 `context.operation_id`、`context.trace.trace_id`、`context.trace.span_id` 及修订号。也可使用 [Test SDK](../../packages/cavetto-test-sdk/README.md) 的 `traceHostInput`。操作已经执行后发生证据写入失败时，必须检查应用状态，避免自动重试造成重复操作。

逐项核对 `HostDispatchComplete`、`FrameworkFlushComplete`、`SceneCommitComplete`、`LayoutComplete`、`FrameComplete`。场景已推进而尚未观察到对应新帧时，布局与帧状态为 `pending`。无需执行的阶段为 `not_required`。绘制完成只证明宿主完成绘制。缺少系统呈现时间戳时，`t4_gpu_present_latency_ms` 保持空值。

### 1.3 帧采集和来源

`ui.capture_frame`、`capture.render` 和 `capture.annotated` 的成功回执包含 `captureSource` 与解码后的 PNG 实际像素宽高 `width`、`height`。核对来源再判断证据适用范围。

| 来源 | 含义 |
| --- | --- |
| `window_frame` | 原生窗口读回的帧，可核对窗口绘制。 |
| `canvas_readback` | Web 画布的实际读回。无已知缩放比例时，渲染回执的 `scaleFactor` 为空。 |
| `offscreen_scene` | 原生端将场景独立离屏渲染。当前使用 CPU，`gpuRenderer` 描述目标宿主，不能据此推断离屏路径的硬件加速能力。 |
| `host_frame` | 其他 Host 提供的帧，包括测试替身。 |
| `provided_png` | 调用方提供的标注底图，来源和时序由调用方核实。 |

渲染请求的单边逻辑尺寸为 1 至 16,384 的整数，缩放范围为 0.25 至 8，输出最多 16,777,216 像素。尺寸参数无效时返回 `INVALID_ARGUMENT`，帧格式异常或像素数超限时返回 `INVALID_FRAME`，均不登记为有效图像产物。显式指定渲染尺寸或缩放但宿主无法满足请求时，标注操作会报告失败。只有原生端在未指定几何参数且离屏采集失败时，才允许改用窗口帧，回执按实际来源记录。

---

## 2. 确定性录制与时间旅行回放（[`ReplayTargetSession`](../../crates/cavetto-runtime/src/recording.rs::ReplayTargetSession)）

- **录制即日志，回放即独立目标**：录制记录输入事件序列、干预来源、边界非确定性响应（随机/时钟/网络 Fixture）与校验检查点；回放必须在**全新隔离的 Replay Target** 中执行，禁止复用带脏状态的原实例。
- **分支与游标**：时间旅行游标按检查点定位并支持从指定步骤发起分支（Branch Replay），任何改变代次的重建必须显式标出新分支，不可把旧代次局部变量句柄混入新状态。

---

## 3. Debug-First 测试标准与覆盖账本（`FTR-TST-007/008`）

> **核心规则：仓库中的每条测试都必须先按“可被调试”设计，再考虑可回放。**

1. **测试资产不等于第二套 Runtime**：TS/JS/Rust 测试保持在各自语言生态，调用 `Cavetto Test SDK` 连接共享 [`CavettoRuntime`](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime::new)；禁止在 TS 里自写第二套 GUI 驱动、Mock 引擎或证据库。
2. **Test Run / Test Step 边界（[`TestRunEngine`](../../crates/cavetto-runtime/src/test_run.rs::TestRunEngine)）**：长流程测试必须拆分为具名可检查步骤，保留每步前后观测、操作回执与活跃干预。
3. **首败保护与显式同步**：
   - 遇到首次失败先锁定现场（状态、栈/Frame、Trace、截图），**禁止未经取证自动重跑覆盖首次失败**。
   - 用操作回执、Scene revision、事件或状态谓词同步，**禁止把固定 sleep 当常规等待**。
   - 区分失败类别：`Application` / `Test-code` / `Synchronization` / `Infrastructure` / `Unsupported` / `Inconclusive`；超时或断连不代表动作未送达。
4. **真实输入与覆盖账本（[`CoverageLedger`](../../crates/cavetto-runtime/src/coverage.rs::CoverageLedger)）**：
   - 直接调用 JS 回调、Store Dispatch 或 Fixture 均属干预，不得用来宣称真实 GUI 交互通过。
   - 覆盖账本独立区分行/分支覆盖、状态转换覆盖、失败/取消/恢复覆盖与变异测试强度，禁止用无意义用例刷高行覆盖率；对使用 Redux 的第一方应用，通过 [`createCavettoReduxMiddleware`](../../packages/cavetto-devtools-redux/index.js#createCavettoReduxMiddleware) 关联 Action/State Diff。
5. **极限与浏览器差分基准（T5）**：差分/压测（[`FTR-PLT-004`](../product/features/FTR-PLT-004-layered-benchmark-matrix-gate.md)）保持与产品验收分离，独立报告负载生成开销，不得把人工假负载或非真实硬件延迟当作 `t4_gpu_present_latency_ms`。
