# cavetto-runtime

> 架构定位：`L3-core` · `DOM-DEV` · `CMP-AGENT-RUNTIME` · **CavettoRuntime：会话、调试、检查、干预、录制回放与覆盖率**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 每个宿主实例持有一个运行时，负责会话与层级租约、检查、断点/单步调试、实时干预、确定性录制回放、覆盖率与响应协议；观察真实宿主执行而非模拟宿主。

## 非职责与边界
- 通过 HostDriver 访问当前 UI 后端。应用自身的业务规则由应用实现。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：核心运行时与协议实现（当前集中度较高，后续按职责拆分）；`visual` 视觉对比原语从 L1 `cavetto-evidence-store` 再导出以保持公共 API。

## 应用 Provider 观察

先通过 `inspect.catalog` 取得当前代次的 `module_id`。用既有 Runtime 请求和操作回执调用以下观察入口，Observer 可用。观察范围是已登记的模块及 Provider 发布的快照。

| 方法 | 参数 | 回执 `data` |
| --- | --- | --- |
| `inspect.watch` | `moduleId` | `watchId`、`moduleId`、`generationId` |
| `inspect.watch.read` | `watchId`、可选整数 `limit`（默认 50，范围 1–100） | `events`、`hasMore` |
| `inspect.watch.stop` | `watchId` | `stopped: true` |

`events` 沿用 `inspect.history` 的变更记录，按记录顺序读取启动后的未读差异。空页可继续读，同代完全相同的快照不新增记录。读成功会推进观察水位。若相关未读记录被有界历史逐出，返回 `INSPECT_WATCH_OVERFLOW`，需停止当前观察并重新启动。`inspect.history` 可继续读取保留的记录。

观察绑定发起者和当前应用代次。停止后新发起的读、其他主体的读或停止，以及整包重载后对旧观察的读或停止均返回 `NOT_FOUND`。在停止前已取出的一页仍可返回给客户端。同代 HMR 保留观察。每个 Runtime 最多保留 128 个活动观察，达到上限时启动返回 `INSPECT_WATCH_LIMIT`。

## 测试与验证入口
- `cargo test -p cavetto-runtime`（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
