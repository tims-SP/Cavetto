# cavetto-install

> 架构定位：`L1-primitives` · `DOM-ECO` · `CMP-CAVETTO-INSTALL` · **可信本地安装策略、包校验与释放选择（不执行代码）**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 校验本地安装包与发行来源信任、执行版本固定与安装租约、按层级卸载策略选择可释放制品；验证与选择阶段均不执行包内代码。

## 非职责与边界
- 不执行应用或 JS 代码、不提供 UI、不代替 Capability Gateway 做运行时权限判断。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：信任输入、包校验与安装/卸载策略；Host 提供信任输入，而非归档自身。

## 测试与验证入口
- `cargo test -p cavetto-install`（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
