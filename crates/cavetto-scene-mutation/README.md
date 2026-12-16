# cavetto-scene-mutation

> 架构定位：`L1-primitives` · `DOM-SCN` · `CMP-UI-MUTATION` · **强类型 Mutation 协议解码与事务性 retained Scene 图**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 把紧凑位置数组与严格 tagged JSON 两种线格式解码为 `Mutation`，并以事务方式应用到 retained Scene；非法批次在修改场景前整体失败。

## 非职责与边界
- 不解释 UI 框架状态、不渲染、不直接接收外部输入；不反向依赖上层 Host 或引擎。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：Mutation 解码与 Scene 应用；`examples/`、`tests/`：协议与事务测试。

## 测试与验证入口
- `cargo test -p cavetto-scene-mutation`（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
