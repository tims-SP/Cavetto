# cavetto-dev-cli

> 架构定位：`L5-devtools` · `DOM-IFC` · `CMP-CLI-MCP-SDK` · **cavetto-dev 开发者与 Agent 命令行控制端**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供 `cavetto-dev` 命令行：通过统一 Runtime 协议（`/runtime/v1/rpc`）执行会话、检查、调试、录制回放与证据查询等开发者/Agent 操作。

## 非职责与边界
- 不包含第二套调试或控制引擎，不进入生产/基准组装；不实现业务应用。仅限开发组装使用。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：CLI 参数解析、协议客户端与子命令。

## 测试与验证入口
- `cargo test -p cavetto-dev-cli`；端到端验证通过开发宿主（`cavetto-dev-host`）运行（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
