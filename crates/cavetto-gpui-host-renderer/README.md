# cavetto-gpui-host-renderer

> 架构定位：`L4-adapter` · `DOM-SCN` · `CMP-HOST-RENDERER` · **Scene 到 GPUI 的共享渲染器、HostStateTable、输入命中与无头截图**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 把共享 Scene 渲染为真实 GPUI 界面并处理焦点、滚动、输入命中、输入 epoch 与无头截图；是 L4 可替换 UI 后端适配器。

## 非职责与边界
- 不实现应用逻辑、不直接嵌入 JS 引擎；按 policy 仅允许通过固定 Zed GPUI v1.30.2 补丁集接入 GPUI。当前 dev 依赖与 Android 接线存在已登记待清理项 EX-003 / EX-004 / EX-005（见 [清理计划](../../docs/ARCHITECTURE_CLEANUP_PLAN.zh-CN.md)）。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：共享渲染器与 Host runtime；`examples/`（含待迁出的 Reading desk 入口）；`tests/`：渲染与输入测试。

## 测试与验证入口
- `cargo test -p cavetto-gpui-host-renderer`（需 Rust 工具链与 `.zed-source`）；当前存在 EX-004/EX-005 待清理项。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
