# cavetto-bench-core

> 架构定位：`L6-bench-composition` · `DOM-PLT` · `CMP-PLATFORM-NATIVE` · **纯 Release 性能基准核心（剥离所有 DevTools 开销）**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 纯 Release 性能基准引擎：剥离 Dev RPC/HTTP/TLS/Inspector/Debugger/多 bundle 运行时开销，通过 SpiderMonkey + StencilCache + Scene + host renderer 原生 GPUI Render 执行单个内嵌生产 JS bundle。

## 非职责与边界
- 不包含任何开发/调试/网络控制通道；不实现业务应用。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：基准引擎与执行流程；`build.rs`：内嵌 bundle 构建接线。

## 测试与验证入口
- Release 基准运行（需 Rust 工具链与 `.zed-source`）；相关基准结果记录于 `benchmarks/results/`。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
