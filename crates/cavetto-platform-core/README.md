# cavetto-platform-core

> 架构定位：`L1-primitives` · `DOM-CAP` · `CMP-PLATFORM-CORE` · **平台注册、环境快照与 OS 权限状态**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供平台无关的 ProviderRegistry、Support/Availability/Permission/Policy 四维状态模型与环境快照，为上层能力网关提供 OS 权限事实。

## 非职责与边界
- 不实现具体平台 Provider、不弹权限请求 UI、不执行应用逻辑。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：Provider 注册表、状态模型与环境快照。

## 测试与验证入口
- `cargo test -p cavetto-platform-core`（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
