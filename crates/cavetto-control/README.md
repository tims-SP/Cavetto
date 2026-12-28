# cavetto-control

> [架构定位](Cargo.toml) · `L1-primitives` · `DOM-IFC` · `CMP-CLI-MCP-SDK`

## 职责

[`RuntimeRequest`、`LeaseRole` 与 `ControlTarget`](src/lib.rs) 定义控制请求、租约角色和目标调用接口。`build_operation_result` 按[操作回执契约](../../schemas/dev-runtime/0.2/operation-result.schema.json)组织结果。

## 调用方与边界

[CLI](../cavetto-dev-cli/src/main.rs)、[MCP](../cavetto-dev-mcp/src/lib.rs) 和 [Rust 测试 SDK](../cavetto-test-sdk/src/lib.rs) 共用[控制协议](../../docs/specs/dev-runtime-control-plane.md)。[`discover_ready_targets`](src/discovery.rs) 查找已就绪的目标。[存储参数校验](src/storage.rs)检查应用标识和 Home 导出路径的格式，实际租约检查和操作分派由 [Runtime](../cavetto-runtime/src/lib.rs) 执行。

## 测试与验证入口

在仓库根运行 `cargo test --locked -p cavetto-control --lib`，检查目标发现和存储参数校验。
