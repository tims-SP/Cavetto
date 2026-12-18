# Evidence Store、确定性回放与测试标准规范

> **Status:** 现行契约与全仓测试标准（合并原 `PERSISTENT_EVIDENCE_STORE_DESIGN`、`RUNTIME_EVIDENCE_EVENT_CATALOG`、`DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN`、`TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN`、`DEBUG_FIRST_TESTING_STANDARD`、`BROWSER_ENGINE_AND_EXTREME_BENCHMARK_PLAN`；对应 `CTR-EVIDENCE-STORE`、`CTR-RUNTIME-EVENT-CATALOG`、`CTR-REPLAY-0.1`、`CTR-COVERAGE-0.1`、`CTR-DEBUG-FIRST-TEST-0.1`、`CTR-TEST-RUN-0.1`）。

## 系统位置与跨域耦合

- **分层归属**：`cavetto-evidence-store`（L1 SQLite 持久化、记录信封与视觉基准比对）、`cavetto-dev-runtime`（L5 录制/回放、Test Run/Step、Coverage Ledger、[Scenario](../../crates/cavetto-dev-runtime/src/test_run.rs::TestRunEngine::start_run)）、`@cavetto/devtools-redux`（L5 [Redux](../../crates/cavetto-dev-runtime/src/recording.rs::ReplayTargetSession::apply_entry) 状态快照适配器）。
- **必须联检的邻居**：
  - 改记录信封、因果 Trace 或脱敏字段 → 必须联检 [Capability & Platform](capability-and-platform.md)（权限/网络审计事件）与 [DevTools 控制面](dev-runtime-control-plane.md)（操作回执与干预溯源）。
  - 改回放或动效快照 → 必须联检 [Motion 规范](motion.md)（虚拟时钟对齐）与 [Scene & Host](scene-and-host.md)（真实帧采集）。
  - 视觉黄金测试具体契约 → [`FTR-TST-009`](../product/features/FTR-TST-009-visual-regression-testing.md)。
- **核心代码符号**：[`SqliteEvidenceStore`](../../crates/cavetto-evidence-store/src/store.rs::SqliteEvidenceStore)、[`EvidenceRecordEnvelope`](../../crates/cavetto-evidence-store/src/envelope.rs::EvidenceRecordEnvelope)、[`GoldenManifest`](../../crates/cavetto-evidence-store/src/visual.rs::GoldenManifest)、[`OperationTracker`](../../crates/cavetto-dev-runtime/src/operations.rs::OperationTracker)、[`ReplayTargetSession`](../../crates/cavetto-dev-runtime/src/recording.rs::ReplayTargetSession)、[`CoverageLedger`](../../crates/cavetto-dev-runtime/src/coverage.rs::CoverageLedger)、[`TestRunEngine`](../../crates/cavetto-dev-runtime/src/test_run.rs::TestRunEngine)、[`createCavettoReduxMiddleware`](../../packages/cavetto-devtools-redux/index.js#createCavettoReduxMiddleware)、[`record.schema.json`](../../schemas/evidence/0.1/record.schema.json#/properties/record_id)。

---

## 1. Persistent Evidence Store 与事件目录

- **单一持久化底座（[`SqliteEvidenceStore`](../../crates/cavetto-evidence-store/src/store.rs::SqliteEvidenceStore)）**：所有 Span、Event、Log、Observation、Intervention、Test Run/Step、Recording/Replay 元数据与内容寻址制品（PNG/Trace）统一持久化至 SQLite [Evidence Store](../../crates/cavetto-evidence-store/src/store.rs::SqliteEvidenceStore)；禁止业务层或前端另建第二套证据库。
- **统一信封与 Trace 传播（[`EvidenceRecordEnvelope`](../../crates/cavetto-evidence-store/src/envelope.rs::EvidenceRecordEnvelope)）**：记录必须携带 `RecordKind`、`PersistenceClass`、来源演员/通道、[代次](runtime-and-core.md)/修订号、因果 `trace_id`/`span_id` 以及活跃 `InterventionRef`；密钥、Token 与敏感 URL 参数必须在落盘前脱敏。
- **视觉基准原则（[`GoldenManifest`](../../crates/cavetto-evidence-store/src/visual.rs::GoldenManifest)）**：使用真实帧采集与独立预期像素比对，禁止重构 [Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene) 截图冒充真实绘制，禁止失败后自动覆写 Golden 基线。

---

## 2. 确定性录制与时间旅行回放（[`ReplayTargetSession`](../../crates/cavetto-dev-runtime/src/recording.rs::ReplayTargetSession)）

- **录制即日志，回放即独立目标**：录制记录输入事件序列、干预来源、边界非确定性响应（随机/时钟/网络 Fixture）与校验检查点；回放必须在**全新隔离的 Replay Target** 中执行，禁止复用带脏状态的原实例。
- **分支与游标**：时间旅行游标按检查点定位并支持从指定步骤发起分支（Branch Replay），任何改变代次的重建必须显式标出新分支，不可把旧代次局部变量句柄混入新状态。

---

## 3. Debug-First 测试标准与覆盖账本（`FTR-TST-007/008`）

> **核心规则：仓库中的每条测试都必须先按“可被调试”设计，再考虑可回放。**

1. **测试资产不等于第二套 Runtime**：TS/JS/Rust 测试保持在各自语言生态，调用 `Cavetto Test SDK` 连接共享 [`DevRuntimeCore`](../../crates/cavetto-dev-runtime/src/lib.rs::DevRuntimeCore::new)；禁止在 TS 里自写第二套 GUI 驱动、Mock 引擎或证据库。
2. **Test Run / Test Step 边界（[`TestRunEngine`](../../crates/cavetto-dev-runtime/src/test_run.rs::TestRunEngine)）**：长流程测试必须拆分为具名可检查步骤，保留每步前后观测、操作回执与活跃干预。
3. **首败保护与显式同步**：
   - 遇到首次失败先锁定现场（状态、栈/Frame、Trace、截图），**禁止未经取证自动重跑覆盖首次失败**。
   - 用操作回执、Scene revision、事件或状态谓词同步，**禁止把固定 sleep 当常规等待**。
   - 区分失败类别：`Application` / `Test-code` / `Synchronization` / `Infrastructure` / `Unsupported` / `Inconclusive`；超时或断连不代表动作未送达。
4. **真实输入与覆盖账本（[`CoverageLedger`](../../crates/cavetto-dev-runtime/src/coverage.rs::CoverageLedger)）**：
   - 直接调用 JS 回调、Store Dispatch 或 Fixture 均属干预，不得用来宣称真实 GUI 交互通过。
   - 覆盖账本独立区分行/分支覆盖、状态转换覆盖、失败/取消/恢复覆盖与变异测试强度，禁止用无意义用例刷高行覆盖率；对使用 Redux 的第一方应用，通过 [`createCavettoReduxMiddleware`](../../packages/cavetto-devtools-redux/index.js#createCavettoReduxMiddleware) 关联 Action/State Diff。
5. **极限与浏览器差分基准（T5）**：差分/压测（[`FTR-PLT-004`](../product/features/FTR-PLT-004-layered-benchmark-matrix-gate.md)）保持与产品验收分离，独立报告负载生成开销，不得把人工假负载或非真实硬件延迟当作 `t4_gpu_present_latency_ms`。
