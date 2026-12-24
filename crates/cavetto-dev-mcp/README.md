# cavetto-dev-mcp

> 架构定位：`L5` · `DOM-IFC` · `CMP-CLI-MCP-SDK` · **面向 CavettoRuntime 的本地 stdio 与远程 Streamable HTTP MCP 适配**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 把 MCP 协议（P7 本地 stdio 与 RD3 远程 Streamable HTTP over HTTPS）适配到唯一的 Rust CavettoRuntime，不另建调试器或控制引擎。

## 非职责与边界
- 不持有独立的运行时/调试状态；不直接暴露未授权主机能力。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：stdio/HTTP MCP 适配与协议映射；`examples/`：接入示例。

## 测试与验证入口
- 在仓库根运行 `cargo run --locked -q -p cavetto-dev-mcp --example manifest`，可离线查看与 stdio 和 HTTPS 的 `tools/list` 相同的工具清单。输出仅含 `result` 正文，无需启动或连接应用。
- 用 `cargo test --locked -p cavetto-dev-mcp listed_ui_query_fields_match_the_shared_runtime` 核对 [查询示例](../../docs/specs/dev-runtime-control-plane.md)和真实的运行时返回值。
- `cargo test -p cavetto-dev-mcp`（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
