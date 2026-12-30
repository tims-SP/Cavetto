# @cavetto/test-sdk

> 架构定位：`L5` · `DOM-IFC` · `CMP-CLI-MCP-SDK` · **TypeScript 测试 SDK（/runtime/v1/rpc 客户端）**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供 TypeScript 测试 SDK 客户端与类型声明，面向 `/runtime/v1/rpc` 版本化协议；源码 `src/index.ts` 经 `tools/build.mjs` 生成 `index.mjs` 产物。

## 非职责与边界
- 不包含第二套运行时；不是 Rust 的 `cavetto-test-sdk`。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/index.ts`：TypeScript 源码；`index.mjs`：构建产物；`index.d.ts` / `index.d.mts`：公共类型入口。修改 `src` 后需运行 `node tools/build.mjs` 同步产物。

## 测试与验证入口
- `npm run typecheck` 与 `npm run test:ts`（仓库根；先构建 dist/产物）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。

## 连接开发会话

在可信的测试环境中生成本次会话专用的随机令牌，通过环境变量 CAVETTO_DEV_RUNTIME_TOKEN 同时提供给宿主和测试进程。测试代码可显式传入 token，这会优先于环境变量。令牌必须由 1 至 1024 个可见 ASCII 字符组成，不允许空白。缺少或格式无效时，构造函数在发起请求前报告错误。请勿把令牌写入项目、命令行、截图或测试产物。

以下示例使用宿主公开的开发端点。运行前在测试进程中设置 CAVETTO_DEV_RUNTIME_ENDPOINT，并保持与宿主相同的会话令牌。

~~~js
import { CavettoTestSdkClient } from "@cavetto/test-sdk";

const endpoint = process.env.CAVETTO_DEV_RUNTIME_ENDPOINT;
if (!endpoint) throw new Error("Set CAVETTO_DEV_RUNTIME_ENDPOINT");
const client = new CavettoTestSdkClient({ endpoint });
const status = await client.status();
if (!status.ok) throw new Error("Runtime status request rejected");
~~~

使用 cavetto-dev 配合 --ready-file 时由 CLI 读取会话信息。直接连接 RPC 的测试客户端需要独立提供上述令牌。

## 核对输入分发

在设置应用的开发会话中，用上述客户端获取控制租约。下面的示例会执行一次真实的主题切换。

~~~js
await client.acquireController();
const result = await client.act("theme-toggle-btn", "click");
if (!result.ok || !result.data) throw new Error("Input failed");
const dispatch = await client.traceHostInput(result.data);
console.log(dispatch.backend, dispatch.generationId, dispatch.storeSequence);
console.log(result.data.receipt.stages.FrameComplete?.status);
~~~

`traceHostInput` 也接受 `actAt` 的 `data` 或 `actTimed` 的 `response.data`。它通过 `trace.query` 验证对应的唯一一条 `host.input.dispatched`，核对事件版本、操作、追踪、跨度、目标、输入序号和场景修订号。缺失、重复或不一致会抛出异常。查询失败时不要自动重复发送应用操作。分发成功后仍需单独核对帧状态。查询真实用户的原生输入可以使用 `client.trace({ eventName: "host.input.dispatched" })` 并按 `origin.actor` 和 `origin.channel` 区分来源。详见[证据与回放规范](../../docs/specs/evidence-replay-and-testing.md)。

## 记录测试结果

`runDebugFirstTest` 使用 `test.start` 创建的首次尝试。每个已开始的步骤只发送一次 `test.step_end`。步骤主体抛错、宿主拒绝确认或调用方捕获了步骤异常，都会使测试以失败结束。宿主若已断开连接，SDK 无法保证最终记录写入。请在恢复连接后通过 `test.inspect` 核实状态。只有主动重试才使用 `test.attempt`。

## 运行重启场景

普通场景继续使用 `client.runScenario(scenario)`。若场景指定 `lifecycle_policy: "restart_app"`，监督程序需等待旧宿主退出，在同一测试数据目录启动新宿主并重新取得控制租约。随后将 `client.runScenario(scenario, { restartFrom: previous })` 作为新会话的第一次场景调用。传入的 `previous` 包含旧宿主的 `pid`、`sessionId`、`processInstanceId`，可附带旧租约的 `leaseEpoch`。

SDK 只传递这些字段，运行时会核实进程退出与连续租约。重载页面不能代替进程重启。可参照 [Settings 重启与导航测试](../../tools/e2e/run-sdk-and-replay.mjs) 检查拒绝回执与每次场景的 `outcome`。
