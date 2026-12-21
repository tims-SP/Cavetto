# cavetto-motion

> 架构定位：`L1-primitives` · `DOM-SCN` · `CMP-MOTION-ENGINE` · **平台无关的确定性动画求解与时间轴引擎**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供 Apple 风格流体物理、MotionDomain、TransitionSession、Lookahead FLIP、PropertyMixer、VirtualClock 与 MotionEvaluator。原生窗口与浏览器使用同一套确定性求解器。

## 非职责与边界
- 本层不依赖图形后端、JS 引擎或平台窗口，不负责绘制、输入分发和业务状态。
- 独立仿真使用 `RendererCapabilities::solver()`。实际宿主按[适配器映射](../cavetto-rune-host-renderer/src/capabilities.rs)声明通道，支持的通道仍需在目标环境验证绘制与交互。
- 不支持的轨道标为 `Unsupported`。调用方指定的替代效果名称只用于诊断，必须另行提交可用通道。读取共享布局快照也不代表共享元素代理已绘制。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：运动值、时钟、会话与求解器；`tests/`：确定性/物理行为测试。

## 测试与验证入口
- `cargo test -p cavetto-motion`（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
