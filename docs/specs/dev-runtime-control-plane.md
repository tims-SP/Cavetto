# DevTools 控制面与实时介入规范

> **Status:** 现行架构与契约（合并原 `DEVTOOLS_ARCHITECTURE`、`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE`、`DEV_RUNTIME_DESIGN`、`LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN`、`REMOTE_DEBUGGING_DESIGN`；对应 `CTR-DEV-RUNTIME-DESIGN`、[`CTR-AGENT-OP-0.2`](../../schemas/dev-runtime/0.2/operation-result.schema.json)、`CTR-LIVE-DEV-0.1`、`CTR-INTERVENTION-0.1`、`CTR-APP-UPDATE-0.1`、`CTR-REMOTE-DEBUG`）。

## 系统位置与跨域耦合

- **分层归属**：`cavetto-control`（L1 共享契约）、`cavetto-runtime`（L3 本体运行时）、`cavetto-dev-mcp` / `cavetto-dev-cli` / `cavetto-test-sdk` / `@cavetto/test-sdk` / `@cavetto/devtools-redux`（L5 接入端）、`cavetto-dev-host` / `cavetto-dev-host-android`（L6 宿主）。
- **必须联检的邻居**：
  - 改 `LeaseRole` / `SessionState` / `UpdateManager` → 必须联检 [Runtime & Core](runtime-and-core.md)（[代次](runtime-and-core.md)替换与 [SpiderMonkey](runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) 调试状态失效）与 [Evidence、回放与测试](evidence-replay-and-testing.md)（操作回执与干预溯源入库）。
  - 改 UI 观察、点击或输入控制 → 必须联检 [Scene & Host](scene-and-host.md)（[`HostDriver`](../../crates/cavetto-runtime/src/protocol.rs::HostDriver) 与真窗口渲染一致性）。
- **核心代码符号**：[`CavettoRuntime`](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime)、[`SessionState`](../../crates/cavetto-runtime/src/session.rs::SessionState)、[`LeaseRole`](../../crates/cavetto-control/src/lib.rs::LeaseRole)、[`DebugPauseController`](../../crates/cavetto-runtime/src/debugger.rs::DebugPauseController)、[`InterventionScope`](../../crates/cavetto-runtime/src/intervention.rs::InterventionScope)、[`UpdateManager`](../../crates/cavetto-runtime/src/update.rs::UpdateManager)、[`HostDriver`](../../crates/cavetto-runtime/src/protocol.rs::HostDriver)、[`handle_mcp_jsonrpc`](../../crates/cavetto-dev-mcp/src/lib.rs::handle_mcp_jsonrpc)、[`CavettoTestClient`](../../crates/cavetto-test-sdk/src/lib.rs::CavettoTestClient)、[`operation-result.schema.json`](../../schemas/dev-runtime/0.2/operation-result.schema.json#/properties/operationId)。

---

## 1. 单一目标与单一控制面原则

- **唯一控制面**：`cavetto-dev` CLI、`cavetto-dev-mcp`（本地 stdio / 远程 Streamable HTTP）、`Cavetto Test SDK` 与人类预览 UI 必须共连同一个运行目标、同一个 [`CavettoRuntime`](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime) 协议、同一套租约与 [Evidence Store](evidence-replay-and-testing.md)；禁止在 TS 或各自客户端重建第二套选择器、Mock 引擎或时间线。
- **生命周期**。宿主通过 [RuntimeServices::open](../../crates/cavetto-runtime/src/lib.rs::RuntimeServices::open) 建立证据库、权限、网络与检查服务，再由 [CavettoRuntime::bind](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime::bind) 连接真实 HostDriver。应用 Core 继续管理应用身份、业务资源与生命周期。进程内操作无需 RPC 端口。
- **工具接入**。原生和 Web Bridge 按需[挂接控制服务](../../crates/cavetto-dev-host/src/control.rs::ControlOptions::bind)。传输层校验凭据，运行时裁决角色、租约和代次。断开控制服务不重建应用，也不重置租约。仅接入时发布 `rpc_url` 与 `mcp_url`。Web 的 `preview_url` 用于选择会话，控制凭据仅发往控制端点。
- **预览输入 ≠ Agent 控制**：地址栏/文件导入仅用于构造 Preview Target，DevTools 不变成文件管理器、通用 Shell 或任意外站浏览器。
- **真实路径不可替代**：`ui.act` / 输入验证必须经真实 [GPUI](gpui-backend.md) 命中与窗口事件路径；绝不把直接调 JS 回调或直改 [Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene) 当作真实 GUI 交互证明。

---

## 2. 身份、生命周期与租约围栏（`Lease`）

严格区分互不混淆的四层生命周期：

1. **Runtime Process Instance**：单次宿主进程。
2. **Development Session（[`SessionState`](../../crates/cavetto-runtime/src/session.rs::SessionState)）**：逻辑开发会话，可跨越多次应用重载。
3. **App [Generation](runtime-and-core.md)**：单次 VM/宿主实例化身；**Full Reload** 必然产生新代次，旧代次句柄、暂停栈帧与定位器立即失效。
4. **Code / Module Revision**：同一代次内经安全验证的增量模块更新（HMR）；**绝不允许热更伪装成整包重载，也不允许激活中携带旧暂停栈帧**。

- **远程身份**：RPC 与 MCP 使用令牌对应的身份与权限上限。省略租约角色表示申请 Controller，Observer 凭据必须显式申请 Observer，不能通过省略角色或传入其他身份获得控制权。
- **租约与抢占（[`LeaseRole`](../../crates/cavetto-control/src/lib.rs::LeaseRole)）**：写操作（输入控制、干预、调试步进、更新）必须持有有效的 `Controller` / `Owner` 租约与匹配 `lease_epoch`；过期或被抢占的租约立刻 fail-closed 拒绝。
- **本地与远程安全边界**：调试/干预能力在 Release 默认关闭；高权限 JS 求值仅授予已认证的 `Controller`/`Owner` 会话，不授予 `Observer`，也不赋予绕过 OS 安全或未授权网络隔离的权利。

---

## 3. 检查、实时介入（Intervention）与热更新协议

- **检查只读默认 + 分页脱敏**：对象检查、Solid 适配器、[Redux](evidence-replay-and-testing.md) 状态（`@cavetto/devtools-redux`）默认只读、按页展开（[`ExpandPage`](../../crates/cavetto-runtime/src/inspector.rs::ExpandPage)）并自动脱敏密钥/Token。
- **状态修改优先级**：① 正常 Store Action → ② 已注册 `DebugProvider` 乐观并发写回（带修订号校验与读回值）→ ③ 授权 JS 求值；**所有干预（Fixture / Stub / Fake / Mock / Fault / 临时 JS 求值）必须记录 [`InterventionScope`](../../crates/cavetto-runtime/src/intervention.rs::InterventionScope) 与溯源**，若证据写入失败则拒绝执行，且不得把带干预的结果冒充正常用户路径。
- **应用更新协议（[`UpdateManager`](../../crates/cavetto-runtime/src/update.rs::UpdateManager)）**：先 `app update-validate`（校验格式/UTF-8/Digest 且不执行目标代码），再 `app update-reload` 启动候选 Worker；仅启动与首帧 Scene 事务均成功才切换当前代次，失败自动保留旧代次运行。

---

## 4. 远程暂停调试（[`DebugPauseController`](../../crates/cavetto-runtime/src/debugger.rs::DebugPauseController)）

- 原生 `cavetto-dev-host` 支持真实断点、暂停、单步、词法帧变量读写与暂停快照；**暂停一个应用不得阻塞其他独立应用实例或 [Dev Runtime](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime::new) 自身断开/恢复通道**。
- 断线重连后必须校验 `App Generation` 与 `Code Revision` 身份一致，绝不把新源码错位显示在旧栈帧上；Web/[WASI Worker](runtime-and-core.md#11-wasi-worker-调试边界ctr-spidermonkey-runtime) 暂停调试按 [Runtime & Core](runtime-and-core.md#11-wasi-worker-调试边界ctr-spidermonkey-runtime) 显式返回 [`UNSUPPORTED_CAPABILITY`](../../crates/cavetto-runtime/src/debugger.rs::DebugPauseController)。
