# cavetto-foundation / @cavetto/app-foundation

> 架构定位：`app` · `DOM-ECO` · `CMP-FOUNDATION-APPS` · **Reading desk 三个信任 Rust 应用及 Foundation JSX 源码目录**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 该目录同时包含：Rust 端 Reading desk 信任应用组合（Feed Reader、Staging Board、File Manager 与两种布局）以及 JSX 端内置应用（Shell、阅读器、看板、文件管理 `@cavetto/app-foundation`），由 Foundation Host 编排。

## 非职责与边界
- Rust 与 JSX 两层不得互相引入非法依赖；不直接访问 `gpui*`/`mozjs`；业务数据通过 Core/Host 契约流转。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- Rust：`src/`、`Cargo.toml`（包名 `cavetto-foundation`，与 `crates/cavetto-foundation` 的 `cavetto-foundation-host` 命名错位见 Issue #70）；TSX：`app.tsx`、`shell.tsx`、`shell-deck.tsx`、`feed-reader.tsx`、`staging-board.tsx`、`file-manager.tsx`、`jsx.d.ts`、`package.json`。

## 测试与验证入口
- Rust：`cargo test -p cavetto-foundation`（需工具链）；JS：`npm run typecheck` / `npm run test:ts`（仓库根）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
