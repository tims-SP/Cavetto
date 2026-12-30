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

### 安装级权限记录

[独立签名应用](../product/features/FTR-ECO-005-independent-apps.md)的管理操作由 [Core](../../crates/cavetto-core/src/app/access.rs::Core::apply_app_access_from) 持有安装配置租约，复用 `installed-apps/system/evidence-v2` 下的 SQLite Evidence Store。运行中应用和开发会话各自的证据目录保持独立。仅受信宿主可读取当前已验证、已确认、空闲应用所声明能力的最近 50 条记录。[本地查询](../../crates/cavetto-dev-cli/README.md#查看停用与恢复独立应用的权限)按存储序号升序返回。

[安装级权限事件](../../crates/cavetto-capability-gateway/src/installed_access.rs)使用 `capability.permission.evaluated`。生产者为 `host.installed_access`。会话标识绑定应用、安装身份与能力的摘要。代次属于本次管理操作，不代表应用 JS 已启动。来源区分 `agent/cli` 和 `user/host_ui`，同一操作的请求与结果共享 `operation_id`。载荷只含能力、决定、权限状态、固定范围和原因，禁止记录文件路径、业务内容或凭据。

`block_requested` 和 `restore_requested` 表示用户或本地操作方已选择操作，写入尚未确认。结果为 `blocked`、`restored` 或 `ask_each_time`。收到 `change_unconfirmed` 或缺少结果时重新读取有效状态。记录和权限文件各自提交。无法记录请求时禁止恢复访问，撤权仍要尝试，并向调用方报告记录失败。

### 1.2 输入证据与回执

[HostInputObserver](../../crates/cavetto-runtime/src/host_input.rs::HostInputObserver) 在原生 JS 队列接收当前代次的输入后记录分发。队列已合并的输入按实际送达的事件计。用户事件的 `origin.actor` 为 `user`，`origin.channel` 为 `host_ui`。原生用户事件按 `best_effort` 写入，验收时应一起核查 `session.status` 中的 `storeHealth` 和丢失计数。单独的用户事件允许没有跟踪跨度。Web Bridge 在收到并核对浏览器事件后记录对应来源。

开发控制面的 `host.input` 成功分发后，由 [OperationTracker](../../crates/cavetto-runtime/src/operations.rs::OperationTracker) 写入可按回执关联的 `host.input.dispatched`。其 `producer.kind` 为 `host`，`payload_version` 为 1。载荷只包含 `backend`、`host_event_id`、`input_kind`、`scene_revision` 及可选的 `target_element_id`，不包含输入文本、按键值和剪贴板内容。主动录制的回放步骤另有独立载荷，须按敏感数据管理。直接调用 `framework.invoke` 不会产生宿主输入分发记录。

通过 `trace.query` 传入 `eventName` 和 `operationId`，核对 `context.operation_id`、`context.trace.trace_id`、`context.trace.span_id` 及修订号。也可使用 [Test SDK](../../packages/cavetto-test-sdk/README.md) 的 `traceHostInput`。操作已经执行后发生证据写入失败时，必须检查应用状态，避免自动重试造成重复操作。

`trace.query` 在存储层先筛选再分别限制事件和跨度数量。`sessionId`、`operationId`、`traceId` 同时筛选两组结果；`eventName` 和 `level` 仅筛选事件。`level` 不区分 ASCII 大小写，匹配采集级别或载荷的字符串 `level`；仅在载荷没有 `level` 字段时才使用字符串 `severity`。无 `afterSeq` 时，事件返回最新的 N 条匹配记录并按序号升序排列；有 `afterSeq` 时，返回严格大于该游标的最早 N 条匹配记录，便于继续向前分页。跨度始终按起始存储序号升序排列，游标也按起始序号排除旧跨度。不能先截取固定数量的未筛选记录，否则稀疏匹配和第 401 个以后的跨度可能消失。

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

[Foundation](../../apps/foundation/app.tsx) 多应用工作台与内置 [UI Kit](../../apps/uikit-showcase/App.tsx) 预览用 `cavetto-dev record start <应用 ID> --no-source` 记录 CLI 输入日志。该命令显式设置 `captureSource=false`，保留宿主实际送达的事件与点击路由，不捕获 SDK 源码或物理输入。独立重开宿主核对业务结果仍需匹配构建与输入。默认录制失败时不会自动切换模式。

- **录制即日志，回放即独立目标**：录制记录输入事件序列、干预来源、边界非确定性响应（随机/时钟/网络 Fixture）与校验检查点；回放必须在**全新隔离的 Replay Target** 中执行，禁止复用带脏状态的原实例。
- **分支与游标**：时间旅行游标按检查点定位并支持从指定步骤发起分支（Branch Replay），任何改变代次的重建必须显式标出新分支，不可把旧代次局部变量句柄混入新状态。

`record start` 请求宿主捕获当前已验证、已激活的单应用 SDK 源码。源码来自提交代次的内存快照，不重新读取工程路径；摘要不符、代次变化或宿主不能提供单应用源码时明确失败。私有 Evidence Store 的 `recording_bundle` 保留执行包，公开回执和只读 `.cavtrace` 不携带源码。已有不请求 `captureSource` 的协议调用仍以 legacy 模式采集元数据或手工边界，不启用物理采集；缺少执行包不代表可创建全新 VM。

原生 `host.input` 主动录制使用渲染器实际送达 JS 的 `HostEvent` 整批载荷。无法取得载荷的驱动将该步骤标为 `non_replayable`。回放先校验完整非空批次，摘要、坏事件或空批次报错且不推进该步游标，不执行有效前缀。只读导出仍仅取允许的动作摘要，排除事件内容。

Native 桌面开发宿主的单应用 SDK 源码录制在已有控制租约下额外采集当前应用中带公开 ID 的普通指针点击。窗口派发原始批次时绑定录制 ID、源码摘要和租约，JS owner 仅在实际消费批次并发布 Scene 后写入原批次与该次 VM 回合的结束修订。未消费、录制前入队、停止后到达、源码或代次更换、控制主体或租约失效的批次均不产生步骤或可关联游标。采集范围排除文本、键盘、滚动、拖放、获准的原生文件选择器回合、其他应用和系统输入流。显式录制中的 `host.input` 保持现有调用与回执，和普通点击在同一 owner 按消费顺序写入一次。旧驱动与不采集源码的 Native 调用沿用 legacy 行为。图像仍由第 2.1 节的读回判据决定是否能关联步骤。

Web Preview 的单应用 SDK 录制以显式开始/停止 fence 托管物理和 CLI `host.input` 的统一成功交付流，私有批次按实际发送顺序保留，不按异步完成顺序重排或重复追加 CLI 步骤。停止先关闭新采集，再等待之前的 Worker 交付。单批上限 2,048 事件和 1 MiB，整个私有缓冲上限 1,024 批、4,096 事件和 4 MiB；超过预算、交付/传输/fence 失败、页面/代次/代码变化均关闭采集，持久记录明确不完整并报告失败，不宣称无缺口。普通观测不携带事件内容；只读导出仍排除私有事件和源码。已激活 SDK 源码与清单在同一代内存快照中成对取得，不重新读取工程路径；epoch 还绑定完整源码摘要。 每个成功批次的期望逻辑修订必须取自串行 VM dispatch 完成后的 `turn.revision`（Worker `cmd_result.data.proof.revision`），保存到 `expected_scene_rev`；缺失该值时终止采集并标不完整，不允许用输入事件派发前修订、GPU 修订或帧序号替代。重放沿原有 `scene_revision_mismatch` 将结果标为 `diverged`，而不是把非初始实时状态误报为已恢复。托管录制期间拒绝手动 `record.ingest` 和其他会改变实时目标的控制边界，避免把它们与延迟收集的物理流混排；先停止录制再执行这些控制。单应用 Web 物理输入的实操证据须单独记录。 托管流在停止 fence 后才提交到 journal；在此之前 `capture.render`、`ui.capture_frame` 和 `capture.annotated` 没有已提交步骤游标，返回 `recordingStep=null`。这些图片可单独取证，不得宣称已关联到某个尚未入账的输入或检查点。

源码包只保留已验证代码，不包含录制起点的 signal、存储内容或任意 VM 堆检查点。`complete` 描述输入采集结束，`completed` 描述已执行流及已有期望检查，并不证明完整状态相等；单纯修订相同也不能验证未采集的网络、存储、原生服务、随机、时钟或定时器依赖。此类应用不得据本专项宣称确定性恢复。对已经录入流的边界，没有对应执行适配器时按下述规则拒绝；尚未采集的依赖不会因修订相同而自动成为已验证状态，仍需逐项采集和验证。

真实 SpiderMonkey 目标将 `state_checkpoint` 作为无应用副作用的校验边界。时钟和已实现的 Test Control 必须成功调用 VM 接口后才能推进；未知 Test Control、没有执行适配器的网络、存储、原生能力、异步、随机和计时器记录明确返回 `UNSUPPORTED_REPLAY_BOUNDARY`。保存了响应载荷只证明采集，不等于已将响应重放到应用。

### 2.1 导出只读运行记录

在已取得控制租约的开发会话里，用同一目标执行 `cavetto-dev record start <应用 ID>`，记下 `data.recording.recording_id`。完成第一步操作、确认画面更新后执行 `cavetto-dev capture --mode window --out "$private/first.png"`，保留同名 JSON 回执。继续操作并执行 `cavetto-dev record stop`。在只有自己可读的目录保存原始回执，它可能含输入内容。以下示例从仓库根运行，`$private` 是该目录，`$id` 是录制 ID。

```sh
cavetto-dev record inspect "$id" > "$private/inspect.json"
python3 tools/export_trace.py "$private/inspect.json" --capture "$private/first.png" --dry-run
python3 tools/export_trace.py "$private/inspect.json" --capture "$private/first.png" --out "$private/run.cavtrace"
```

[导出工具](../../tools/export_trace.py) 使用 Python 3.11+。可重复传 `--capture 图片.png`，也可省略所有图片。可用 `--start` 和 `--end` 选取连续区间，保留原序号。未采集的步骤留空。

[运行时采集](../../crates/cavetto-runtime/src/capture.rs) 在 `ui.capture_frame` 和 `capture.render` 的读回前后核对控制租约、代次、代码版本、已绘制和逻辑场景的同一快照及最新步骤的预期修订号。成功后将包含录制 ID、原序号、场景修订、操作 ID、来源和 PNG 摘要的关联写入 `data.recordingStep` 和录制清单的 `capture_links_v1`，每次录制最多 128 条。截图不占用步骤，不改变执行回放。观察者、没有修订号的步骤、期间录制游标变化、场景仍在提交、操作 ID 重复或超过限额时，截图仍可单独使用，关联为空。关联仅表示采集期间场景稳定，不能推断精确呈现时间、动画进度或输入当帧。

导出时将采集回执与已结束的录制清单、对应步骤、会话、代次、来源、PNG 摘要和尺寸核对。任何选中的截图缺少关联、存在冲突或不在区间内均拒绝导出。仅对缺少两侧新字段的旧回执保留 `--frame 序号=图片.png`，由导出者自行确认时序。两种模式不能混用。

只分享目标文件。应用 ID、版本标识、时间及所选截图中的像素原样保留，分享前检查隐私。去除原始载荷、干预详情、自定义元数据、会话 ID、状态哈希与应用代码，仅保留已知输入动作和来源类别。工具拒绝覆盖已有文件。

将 [静态查看器](../../tools/trace-viewer/index.html) 所在目录中的四个文件一起部署在 HTTPS 或本机静态站点。也可在本机执行 `python3 -m http.server 8765 --bind 127.0.0.1 --directory tools/trace-viewer`，在浏览器打开 `http://127.0.0.1:8765/`。页面加载完成后可以停服、断网。选择 **Import recording** 或拖入一个文件，逐步查看、拖动或循环播放。按每秒一步浏览，原始时间显示在证据栏。此入口没有应用执行、授权、远程补取或上传功能。各平台开发目标共用现有录制与采集回执，查看器独立于正式 Web 宿主。

**容器 v1** 使用固定头 `CAVTRACE1` 加 LF、4 字节小端无符号索引字节数、32 字节原始 SHA-256 索引摘要、UTF-8 JSON 索引，随后按 `assets` 顺序紧接去重 PNG。索引包含 `format = cavetto.trace`、索引版本 `version`、录制 v2 身份和覆盖状态、`redacted`、`entries`、`assets`。帧按内容摘要引用。索引 v1 供旧版手动关联或无图时间轴使用。索引 v2 至少有一张运行时关联截图，每个非空帧引用的 `scene_revision` 必须等于该步骤的 `expected_scene_rev`。没有路径、可执行区或归档解压。校验和只用于检查完整性，无法认证作者。未关联的 Scene、日志、网络正文及标注均不包含。损坏、缺失引用、未知版本或超限时拒绝整个文件。

文件上限 32 MiB，索引 2 MiB，原录制 4096 步，最多关联 128 帧。单张静态 8 位 RGB/RGBA PNG 上限 8 MiB、单边 16384、16777216 像素，去重后共 67108864 像素。重复引用的图片按实际读取量合计上限 128 MiB。原始 inspect 回执上限 8 MiB，采集回执 1 MiB。

在仓库根准备 release JS、开发宿主和 Dev CLI 后，执行 [Reader 录制验收](../../tools/e2e/run-foundation-trace.py) `python3 tools/e2e/run-foundation-trace.py --out "$private/reader"`，Linux 需要 X11 显示。Web Preview 另传 `--web-bridge target/debug/cavetto-web-bridge` 并准备预览资源。验收检查 Reader 翻页后捕获窗口、返回后采集渲染图，关闭宿主并按逆序传入两张图导出。离线导入时比对两步像素，另测只选择第一张时的空帧提示。保留同版宿主、CLI、应用包和证据的哈希。输出目录含原始回执，保持私有。

用至少两步的录制和第一步的不透明截图执行 [浏览器验收](../../tools/e2e/run-trace-viewer.py)，例如 `python3 tools/e2e/run-trace-viewer.py "$private/inspect.json" "$private/first.png" --linked --out "$private/check"`。需要 Pillow、Playwright 与 Chromium，输出目录须为新目录，可用 `--chromium` 指定浏览器可执行文件。

---

## 3. Debug-First 测试标准与覆盖账本（`FTR-TST-007/008`）

> **核心规则：仓库中的每条测试都必须先按“可被调试”设计，再考虑可回放。**

1. **测试资产不等于第二套 Runtime**：TS/JS/Rust 测试保持在各自语言生态，调用 `Cavetto Test SDK` 连接共享 [`CavettoRuntime`](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime::new)；禁止在 TS 里自写第二套 GUI 驱动、Mock 引擎或证据库。
2. **Test Run / Test Step 边界（[`TestRunEngine`](../../crates/cavetto-runtime/src/test_run.rs::TestRunEngine)）**：长流程测试必须拆分为具名可检查步骤，保留每步前后观测、操作回执与活跃干预。 同一轮只允许一个未结步骤；步骤与重试的生命周期变更串行提交。结步回执必须匹配当前 attempt 与 step，过期回执拒绝且不修改当前结果；已失败轮次和首败证据在重试后保留。 首次尝试仍允许只传 Run ID 调用 `test.abort`。开始重试后，中止及中止重发均须传当前 `attemptId`，以隔离上一轮迟到的请求。
3. **首败保护与显式同步**：
   - 遇到首次失败先锁定现场（状态、栈/Frame、Trace、截图），**禁止未经取证自动重跑覆盖首次失败**。
   - 用操作回执、Scene revision、事件或状态谓词同步，**禁止把固定 sleep 当常规等待**。
   - 区分失败类别：`Application` / `Test-code` / `Synchronization` / `Infrastructure` / `Unsupported` / `Inconclusive`；超时或断连不代表动作未送达。
4. **真实输入与覆盖账本（[`CoverageLedger`](../../crates/cavetto-runtime/src/coverage.rs::CoverageLedger)）**：
   - 直接调用 JS 回调、Store Dispatch 或 Fixture 均属干预，不得用来宣称真实 GUI 交互通过。
   - 覆盖账本独立区分行/分支覆盖、状态转换覆盖、失败/取消/恢复覆盖与变异测试强度，禁止用无意义用例刷高行覆盖率；对使用 Redux 的第一方应用，通过 [`createCavettoReduxMiddleware`](../../packages/cavetto-devtools-redux/index.js#createCavettoReduxMiddleware) 关联 Action/State Diff。
   - 以 TestRun 作为证据时，形如 `linux-solid-debug` 的覆盖目标按平台、框架和构建环境逐项核验。只声明平台或平台与框架的目标核验已声明项。缺少所需维度或维度错配时记为 `inconclusive`，并列入覆盖缺项。TestRun 默认记录当前目标的平台、框架和构建环境。覆盖目标未提供时，从当前目标的平台和框架生成。Web Preview 使用 `web`，以浏览器目标的身份归属，桥进程的 OS 不参与归属。
   - 开发模式下，`dev.hook.install` 的 `family` 允许 `lifecycle`、`observability`、`intervention` 三个字符串。省略时使用 `intervention`。显式传入其他值或类型时返回 `INVALID_ARGUMENT`，且不会登记或包装宿主函数。撤销或替换同名钩子后，旧包装函数仍转发原调用，其条件和钩子动作不再运行。 用不带 `targetFn` 的同名登记替换已包装钩子时，须先确认宿主已移除旧包装登记，再更新 Runtime 登记。
5. **极限与浏览器差分基准（T5）**：差分/压测（[`FTR-PLT-004`](../product/features/FTR-PLT-004-layered-benchmark-matrix-gate.md)）保持与产品验收分离，独立报告负载生成开销，不得把人工假负载或非真实硬件延迟当作 `t4_gpu_present_latency_ms`。
