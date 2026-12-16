# cavetto-motion

> 架构定位：`L1-primitives` · `DOM-SCN` · `CMP-MOTION-ENGINE` · **平台无关的确定性动画求解与时间轴引擎**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供 Apple 风格流体物理、MotionDomain、TransitionSession、Lookahead FLIP、PropertyMixer、VirtualClock 与 MotionEvaluator；Native GPUI 与 Chrome WASM 使用同一套确定性实现。

## 非职责与边界
- 不依赖 GPUI、JS 引擎或平台窗口；不做渲染与输入分发，不持有业务状态。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：运动值、时钟、会话与求解器；`tests/`：确定性/物理行为测试。

## 测试与验证入口
- `cargo test -p cavetto-motion`（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
