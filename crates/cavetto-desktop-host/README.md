# cavetto-desktop

> 架构定位：`L6-prod-composition` · `DOM-ECO` · `CMP-DESKTOP-WORKSPACE` · **Linux 桌面工作区已冻结退役中的过渡性生产组装根（禁止新增 Rust/GPUI 上层视图，按清理计划迁入 SolidJS 后整体删除）**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- Linux GPUI 桌面壳（**明确过渡实现**）：把 `Home`、`Feed reader`、`Staging board`、`File manager`、`Image library`、`Video player`、`Books` 绑定到共享库与私有状态，作为现阶段六端之外的 Linux 原生参考工作区。

## 非职责与边界
- **明确过渡边界**：本 crate 内部仍包含直接使用 Rust/GPUI 编写的原生视图（包括暂未在 TSX 端覆盖的照片、视频、电子书视图），属于阶段性过渡宿主；**后续所有上层 UI 只使用 SolidJS（TSX + SpiderMonkey + Scene/Host）编写**，不再新增 Rust/GPUI 直连上层应用视图。
- 随着桌面端功能与应用生态（`Surface`/`Component`/`Feature`）逐步迁入 SolidJS + Capability Gateway 体系，本过渡实现将按 [清理计划](../../docs/ARCHITECTURE_CLEANUP_PLAN.zh-CN.md) 退役或收敛为纯 L6 壳。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：桌面壳与过渡性原生 GPUI 视图；`FEEDS.md`、`HOME.md`、`FILES.md`、`LIBRARIES.md`、`VIDEO.md`：各工作区能力说明；端到端 Python 测试脚本暂保留于 [../../apps/desktop/tests/](../../apps/desktop/tests/workspace.py)。

## 测试与验证入口
- `cargo test -p cavetto-desktop`（需 Rust 工具链与 `.zed-source`）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
