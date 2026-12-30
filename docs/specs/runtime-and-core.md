# Runtime & Core 规范（SpiderMonkey + Cavetto Core）

> **Status:** 现行架构与契约（合并原 `CAVETTO_CORE_ARCHITECTURE`、`SPIDERMONKEY_RUNTIME_DESIGN`、`SPIDERMONKEY_RUNTIME_MIGRATION_PLAN`、`WASI_WORKER_SCOPE_DEBUG_BOUNDARY` 及 Core 实施约束）。元数据与状态以 [`catalog.json`](../product/catalog.json)（[`DOM-FRM`](../product/domains/framework-runtime.md) / [`DOM-ECO`](../product/domains/application-ecosystem.md) / `CTR-SPIDERMONKEY-RUNTIME`）为准。

## 系统位置与跨域耦合

- **分层归属**：[`cavetto-core`](../../crates/cavetto-core/src/lib.rs::Core)（L3 应用协调）、`cavetto-install`（L1 安装信任）、`cavetto-spidermonkey`（L4 JS 引擎适配器）、`shared/scene.js` + `renderers/solid.ts`（L3 JS 共享/[Solid 2](scene-and-host.md) 渲染器）。
- **必须联检的邻居**：
  - 改 [`Generation`](../../crates/cavetto-core/src/execution.rs::SourceGeneration) / [`Subject`](../../crates/cavetto-core/src/lib.rs::Subject::app) / 安装与卸载 → 必须联检 [Capability & Platform](capability-and-platform.md)（[`AppGateway`](../../crates/cavetto-capability-gateway/src/app_gateway.rs::AppGateway) 授权 epoch 失效）与 [DevTools 控制面](dev-runtime-control-plane.md)（Session 租约与 pause 失效）。
  - 改 JS ↔ Host 帧批次或事件调度 → 必须联检 [Scene & Host](scene-and-host.md)（[`Scene`](../../crates/cavetto-scene-mutation/src/lib.rs::Scene) 原子 revision）。
  - Node.js 兼容 API 与 `tools/node-compat` → 见 [Node 兼容规范](node-compat.md)。
- **核心代码符号**：[`Core`](../../crates/cavetto-core/src/lib.rs::Core)、[`SourceGeneration`](../../crates/cavetto-core/src/execution.rs::SourceGeneration)、[`StorageSpaces`](../../crates/cavetto-core/src/storage.rs::StorageSpaces)、[`InstallStore`](../../crates/cavetto-core/src/install.rs::InstallStore)、[`Runtime`](../../crates/cavetto-spidermonkey/src/native.rs::Runtime)、[`DebugControl`](../../crates/cavetto-spidermonkey/src/debug.rs::DebugControl)、[`createComponent`](../../renderers/solid.ts#createComponent)、[`makeNode`](../../shared/scene.js#makeNode)。

---

## 1. SpiderMonkey JS 运行时（单一现行引擎）

- **引擎定位**：Mozilla [SpiderMonkey](../../crates/cavetto-spidermonkey/src/native.rs::Runtime)（Servo [`mozjs`](../../crates/cavetto-spidermonkey/src/native.rs::Runtime) Rust 绑定）为 Windows / Linux / macOS / Android / iOS / Web 唯一现行 JS 引擎；已退役的 Hermes 仅保留归档对照，不再维持双引擎。
- **六端执行边界**：
  - **桌面 / Android**：Native SpiderMonkey（允许 JIT）。
  - **iOS**：Native [JITless](../../crates/cavetto-spidermonkey/src/native.rs::Runtime) / PBL（禁止依赖调试器授权可执行内存或未授权 entitlement）；真机普通签名运行必须与模拟器分开验收。
  - **Web**：独立应用 Worker + SpiderMonkey WASI WASM 实例；禁止悄悄回退为浏览器主线程普通 JS。
- **源码与编译缓存**：规范分发物为 JS Bundle + Manifest + SourceMap（不要求可移植字节码）；支持不执行应用代码的 [Stencil](../../crates/cavetto-spidermonkey/src/spidermonkey/worker.rs::Worker::compile_stencil_only) 编译与本地缓存（按源码摘要、引擎 ABI、目标配置隔离，损坏时安全重建）。JSAPI 安全回调禁止普通应用调用动态字符串编译（含间接 `eval` / `Function` 构造器）；受信任的 DevTools 调试输入走独立授权路径。
- **隔离与调度**：每个独立 App Instance 默认拥有独立 JS Runtime（Realm/Compartment/Zone 仅作逻辑隔离，不单独宣称安全沙箱）；引擎句柄严格留在所属线程/Worker 内；Host 拥有事件循环、Promise jobs drain、`__cavettoCheckpoint`、预算与中断恢复。

原生 [Worker](../../crates/cavetto-spidermonkey/src/spidermonkey/worker.rs::Worker::start) 启动时，创建 VM、执行宿主引导和处理未执行的 Stencil 共用 30 秒总时限。工作线程在即将执行应用脚本时开始计算首轮预算，并取首轮截止时刻与启动总截止时刻中较早者。首轮包括顶层脚本、Promise 任务及首次 Scene 提交。开发宿主采用 3 秒执行预算。原生预打包 Node Worker 的入口以仅驻内存的 Stencil 编译并实例化，沿用启动总时限，执行前启动一秒的首轮预算，不共享应用编译缓存。隔离求值仍从求值 API 调用前计时。超时触发引擎中断并回收 worker，失败的重载不能替换旧代。

首轮之后，[原生命令](../../crates/cavetto-spidermonkey/src/spidermonkey/worker.rs::Worker::send)有单独的 5 秒排队上限。工作线程取出命令时记录执行起点。过期命令不进入 JS，调试暂停和同步子任务等待不延长排队上限。执行时限仍按同一代的策略计算，只扣除原有的调试器等待和受限的原生子任务等待。[多应用批次](../../crates/cavetto-spidermonkey/src/native.rs::Runtime::messages)先向独立 VM 分派全部请求，随后按排队或执行的最近期限收取结果。任一 VM 接单、回执、进入或结束调试等待时，批次重新计算期限。暂停一个 VM 不冻结其他 VM 的执行时限，暂停帧上的求值仍计时。宿主晚取回执时，仍以工作线程记录的开始和完成时刻判定超时，结果按请求顺序返回。

缓存校验或实例化失败时，可以从已验证源码重建一次。进入脚本执行后，应用抛出的错误不得触发二次执行。[原生启动测量方法](../../crates/cavetto-spidermonkey/README.md) 区分编译、缓存读写、解码与求值，首帧和首次交互另在真实窗口测量。

原生单应用 Host 可通过 owner FIFO 的 `JsCmd::ReadLifecycle` 取得当前 Target 与预算快照，再以 `JsCmd::UpdateLifecycle` 提交阶段、Host generation、递增序号、请求时间和显式截止时刻。Target 只在所属 Runtime 内有效，不能跨 owner 队列搬运。owner 与 Runtime 均复核当前实例和代次；过期、乱序、已退役或执行中的更新不改变现态。此入口不自动发现平台前后台事件，Workspace 暂不支持该命令。

`Runtime::update_target_lifecycle` 只在轮次之间修改当前代的执行时限，不重建 VM。显式额度必须为正且不超过该代原启动额度；未指定额度时沿用原启动额度，不推断产品后台分档。原 `set_app_turn_budget` 继续只影响未来代次。快照区分前后台分派轮数、完成轮数、阶段变化数、请求到生效延迟和恢复请求到首个完成轮次的延迟，不包含初始化。完成轮数包含检查器等维护回合，不等于成功业务数。单轮执行时限不是 CPU 配额、后台频率节流或 RSS 上限，恢复延迟不是窗口首帧。引擎耗时和平台真实前后台压力需独立验收。

桌面发行版启动单个已签名应用时，可显式传入 `--app <ID> --runtime-policy '{"turn_ms":500,"unfocused_turn_ms":40,"gc_heap_bytes":33554432,"total_workers":1,"group_workers":1}'`。示例中的窗口失焦时限为 40 毫秒，重新获得焦点后恢复启动时限 500 毫秒。省略 `unfocused_turn_ms` 时不订阅焦点变化。该值必须是 1 到 `turn_ms` 的整数，每个进程单独计数。焦点变化不修改 GC 堆限额、工作线程上限或权限，也不代表系统已挂起该进程。

窗口以创建时的 Host generation 订阅，只有对应的单应用 owner 能将焦点事件转换为该次签名启动的预算变更。连续且同代的焦点事件可以在队尾合并，不能跨越输入和其他任务。早于上次生效时间的事件、未来时间或排队已达 30 秒的事件无效。Linux [签名窗口验收](../../crates/cavetto-dev-host/tests/focus_budget.rs) 检查实际窗口切换、原实例连续交互和旧事件拒绝。

### 1.1 WASI Worker 调试边界（`CTR-SPIDERMONKEY-RUNTIME`）

- 当前 Web/[WASI Worker](../../crates/cavetto-spidermonkey/src/spidermonkey/worker.rs::Worker::start) **不提供** paused VM 栈帧与作用域变量调试。对 `debug.snapshot`、`debug.set_variable`、`debug.eval_frame`、`debug.breakpoints.set` 必须 **fail-closed** 返回 [`UNSUPPORTED_CAPABILITY`](dev-runtime-control-plane.md)，不得伪造快照或静默成功。
- 开发构建的 Inspector 在收到暂停或断点请求时才附着到目标，未请求调试时应用中的 `debugger` 语句不会自行挂起窗口。首次执行仍受原生启动时限约束。
- 原生 `cavetto-dev-host` 提供完整暂停调试（断点、单步、帧求值、变量读写）；两条路径差异必须在协议层显式可见。

### 1.2 迁移与验收门禁（SM0–SM7）

| 门禁 | 关注点 | 退出要求 |
|---|---|---|
| SM0–SM2 | 版本钉死、最高风险平台（iOS JITless/WASI Worker）、基准对照 | 同版本构建证据；分离真实引擎执行与合成微基准 |
| SM3–SM4 | Runtime/Realm 隔离、Promise/中断、无执行 Stencil 编译与缓存命中 | 跨应用拒绝、OOM/超时恢复、缓存损坏重建 |
| SM5–SM6 | 原生 Debugger API 断点/帧/变量、接入 Solid/Scene/Capability/Motion/Redux | 真实 Host 输入 → JS → 事务型 Scene → [Rune](rune-backend.md) 渲染 |
| SM7 | 六端同 SHA 打包与运行验收、清理旧 Hermes 现役路径 | 六端构建/运行与真实物理设备限制诚实记录 |

---

## 2. Cavetto Core 协调与生命周期

Core 只提供协调机制，**不持有应用业务状态**，不维护全局业务数据库，也不引入引擎/UI 后端类型：

- **身份拆分**：`Application`（稳定身份）↔ `Installation/Release`（本地安装与不可变版本）↔ `Instance / SourceGeneration`（执行[代次](../../crates/cavetto-core/src/execution.rs::SourceGeneration)）↔ `[Presentation](../../crates/cavetto-core/src/presentation.rs::Presentation) / [MountId](../../crates/cavetto-core/src/presentation.rs::MountId)`（挂载呈现）↔ [`TaskId`](../../crates/cavetto-core/src/tasks.rs::TaskId::new)（提供方任务）。
- **代次与热切换**：切换 [Shell/Skin](../../crates/cavetto-core/src/presentation.rs::Presentation)、重载或替换版本时，只废弃旧 `SourceGeneration`、取消其悬挂挂载与捕获、释放关联 `Lease`，**不连带破坏上游数据**；安装校验失败或未准备完的 Candidate 保留旧代次运行。
- **应用间互操作与权限平权**：
  - 优先进程内类型化协作（[`Operation`](../../crates/cavetto-core/src/exchange.rs::Operation) / [`ResourceRef`](../../crates/cavetto-core/src/exchange.rs::ResourceRef) / [`Lease`](../../crates/cavetto-core/src/exchange.rs::Lease)）；`ResourceRef` 不是路径也不是权限。
  - **基础 App（Shell、Files、Reader 等）与三方 App 权限模型完全平权**，同经 `AppGateway` 授权，无 Core 私有免授权后门。
- **[三空间存储](../../crates/cavetto-core/src/storage.rs::StorageSpaces::unified)（[`StorageSpaces`](../../crates/cavetto-core/src/storage.rs::StorageSpaces)）**：
  - `System`（安装与系统元数据）、[`App Sandbox`](../../crates/cavetto-core/src/storage.rs::StorageSpaces::unified)（按应用摘要隔离的私有目录）、[`Cavetto Home`](../../crates/cavetto-core/src/storage.rs::StorageSpaces::unified)（用户个人文件区）。
  - 分级卸载（[`UninstallLevel`](../../crates/cavetto-core/src/storage.rs::UninstallLevel)）**永不删除 `Cavetto Home`**；[`storage.sync`](../../crates/cavetto-core/src/storage.rs::StorageSpaces::unified) 当前明确延后并在全平台返回 `UNSUPPORTED_CAPABILITY`。
- **安装信任（[`InstallStore`](../../crates/cavetto-core/src/install.rs::InstallStore)）**：激活 Release 前校验发布者签名、完整性与兼容基线，原子发布并在崩溃时保留旧有效版本。
  - Linux 首次安装原签应用时，在写包前于安装索引外持久记录暂存归属和文件身份。只有完整目录才会原子进入索引。同一已验签包重试时，在写租约内只回收可证明是原件且仍未写完的包暂存。旧格式、已写完的就绪件、替换件、陌生文件和活跃事务保留。文件系统不能提供稳定身份时也保留暂存。
  - 桌面应用页通过 [`AppCatalog::scan`](../../crates/cavetto-core/src/install/catalog.rs::AppCatalog::scan) 读取已安装应用。扫描不创建目录、不申请写锁，也不执行恢复。它逐项核对选择和签名，跳过无法核验的条目并提示目录不完整。扫描期间的并发修改可能在下一轮才显示。
  - 只为列表复用相同根目录、发布者、版本、摘要和文件标记的元数据，最多 60 秒。时间戳精度不足时界面可能暂时显示旧信息。点击启动时传递选中版本的摘要，子进程仍须在 Core 租约下验证当前选择和实际签名包。列表不能授予执行权限。
  - [管理器清单](../../crates/cavetto-core/src/install/status.rs::Core::installation_inventory) 区分根目录读失败和单条记录无效。前者禁止对旧列表操作，后者明确计数并保留其他应用的管理入口。要求完整视图的调用继续使用严格的 `installations()`。
  - [原包修复](../../crates/cavetto-core/src/install/repair.rs::Core::repair_app) 只覆盖已确认的签名版本。宿主重新提供独立公钥和原包，必须匹配当前选择的签名、身份、版本、摘要、清单和存储模式。不能用另一个版本或已撤销版本修复。确认前后核对记录与故障文件的身份、长度和修改时间。对大小在正常包上限之内的故障文件还要比对内容摘要。超长故障文件不能执行，恢复时只核对其文件标记，避免无界读取。安装记录读写限 512 KiB，可容纳三个 64 KiB 的版本清单及其他元数据。超限的记录保持隔离。持有安装租约并检查应用空闲后，原子替换缺失或损坏的程序文件，再次核验。不会根据输入包重建安装记录。版本上限、停用状态、运行身份和私有数据均不改变。
  - **交互式变更**。宿主在显示确认页时调用 [`Core::review_installation`](../../crates/cavetto-core/src/install/status.rs::Core::review_installation)，只为当前请求持有 [`InstallReview`](../../crates/cavetto-core/src/install/status.rs::InstallReview)。用户确认时在执行变更的同一个 Core 租约中再次读取并比较。由于每次提交用新文件替换安装记录，重装相同签名版本或再次卸载保留数据也会使原确认失效。记录的文件身份与路径均不交给 JS，不在等待用户时持有存储写锁。
  - **受控分发**。桌面宿主与 CLI 共用 L3 的 [应用仓库客户端](../../crates/cavetto-registry-client/src/lib.rs)。两者依赖同一份版本、目录和包校验代码。Core 继续负责安装信任和用户数据，桌面不引入 CLI、发布服务或后台更新任务。
  - 只有用户选择当前服务会话的私有只读文件并确认目标后，管理器才能连接数字回环地址。客户端禁用代理及重定向，限定响应类型、体积和时间。服务关闭后应重新签发访问文件。应用无权读取访问凭据。
  - 每次下载固定应用 ID 和精确版本。目录条目只供发现，不能指定公钥和其他下载地址。用用户另选的发布者公钥验证包，并核对名称、发布者、能力、版本、ID 与摘要。进入原安装审核后还需要用户确认。取消、过期选择和校验失败均不提交安装。
- **上层 UI 与状态约定**：Solid 2 为唯一现行 UI 框架；第一方应用默认按“每应用实例独立 [Redux](evidence-replay-and-testing.md) Store”（不建全局共享 Store），瞬时 UI/动画状态留在 Solid 信号或 [Motion](motion.md) 域，网络请求走 [Network Gateway](capability-and-platform.md)。
