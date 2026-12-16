# cavetto-evidence-store

> 架构定位：`L1-primitives` · `DOM-OBS` · `CMP-EVIDENCE-STORE` · **本地 SQLite 证据库与内容寻址制品存储**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 为 Runtime 提供单一写者、WAL 模式的 SQLite 证据持久化与 SHA-256 内容寻址制品存取；记录执行、验证与观测证据，不解释业务语义。

## 非职责与边界
- 不持有应用状态、不执行 JS、不做网络访问与权限决策；不直接依赖任何上层 Runtime 或 UI 后端。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：证据存储、制品寻址与 `visual` 视觉回归/像素对比原语（供 L4 集成测试等下层单元复用，不依赖上层 Runtime）。

## 测试与验证入口
- `cargo test -p cavetto-evidence-store`（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
