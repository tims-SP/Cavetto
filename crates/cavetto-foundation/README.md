# cavetto-foundation-host

> 架构定位：`L6-prod-composition` · `DOM-ECO` · `CMP-FOUNDATION-APPS` · **多应用隔离、跨应用 Exchange 与可替换 Shell/Skin 组装宿主**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 统一 Foundation Host：经 `cavetto_core::Core` 编排多应用隔离、跨应用 Exchange、可替换 Shell/Skin 多根 Surface 呈现、包身份与导出任务；目录名 `cavetto-foundation` 与包名 `cavetto-foundation-host` 的错位已登记 Issue #70。

## 非职责与边界
- 不实现业务应用 UI（JSX 应用位于 apps/foundation 的 `@cavetto/app-foundation`）；不直接依赖 `gpui*`/`mozjs`。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：Foundation Host 组装与编排；`examples/`：宿主示例。

## 测试与验证入口
- `cargo test -p cavetto-foundation-host`（需 Rust 工具链与 `.zed-source`）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
