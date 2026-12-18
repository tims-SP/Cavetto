# cavetto-dev-runtime

> 架构定位：`L5-control-plane` · `DOM-DEV` · `CMP-AGENT-RUNTIME` · **DevRuntimeCore：控制面会话、检查、调试、干预、录制回放与覆盖率**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供全仓唯一运行时控制面核心：会话与层级租约、检查、断点/单步调试、实时干预、确定性录制回放、覆盖率与响应协议；观察与控制真实宿主执行而非模拟宿主。

## 非职责与边界
- 不进入基准组装（`L6-bench-composition`）；生产组装可按权限与租约边界引入；不直接依赖 GPUI 或具体 UI 后端；不实现应用自身业务规则。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：核心运行时与协议实现（当前集中度较高，后续按职责拆分）；`visual` 视觉对比原语从 L1 `cavetto-evidence-store` 再导出以保持公共 API。

## 测试与验证入口
- `cargo test -p cavetto-dev-runtime`（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
