# cavetto-desktop

> 架构定位：`app` · `DOM-ECO` · `CMP-DESKTOP-WORKSPACE` · **原生桌面工作区应用（含 GPUI 直连视图的待收敛例外）**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- Linux GPUI 桌面壳：提供六个受信任应用、共享库、私有状态与显式任务切换的桌面工作区；当前仍包含直接使用 GPUI 的原生视图实现。

## 非职责与边界
- 按 I1/I5 最终不得直接依赖 `gpui`/`gpui_platform`，应由 JSX 本体应用 + Host 契约承载；现存 EX-001/EX-002 待清理项见 [清理计划](../../docs/ARCHITECTURE_CLEANUP_PLAN.zh-CN.md) 与 Issue #64。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：桌面壳与原生视图；`tests/`：桌面工作区测试；`FEEDS.md`、`HOME.md`、`FILES.md`、`LIBRARIES.md`、`VIDEO.md`：各工作区能力说明。

## 测试与验证入口
- `cargo test -p cavetto-desktop`（需 Rust 工具链与 `.zed-source`）；当前存在 EX-001/EX-002 待清理项。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
