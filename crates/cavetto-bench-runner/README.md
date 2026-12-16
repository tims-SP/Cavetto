# cavetto-bench-runner

> 架构定位：`L6-bench-composition` · `DOM-PLT` · `CMP-PLATFORM-NATIVE` · **桌面与 iOS 独立 Release 基准可执行入口**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供桌面与 iOS 的独立 Release 基准可执行程序（每个二进制一个框架），组装 `cavetto-bench-core` 并输出基准结果/截图证据。

## 非职责与边界
- 不启动 DevTools/HTTP/RPC；不承载开发交互。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：可执行入口与平台启动接线。

## 测试与验证入口
- Release 基准二进制运行（需对应平台 Rust 工具链与 `.zed-source`）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
