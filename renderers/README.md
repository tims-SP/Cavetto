# @cavetto/renderer-solid

> 架构定位：`L3-core` · `DOM-FRM` · `CMP-SOLID-ADAPTER` · **Solid 2 universal 渲染器（TS 实现）**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../docs/ARCHITECTURE_MAP.zh-CN.md](../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../docs/architecture-policy.json](../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../AGENTS.md)。

## 职责
- 以 `@solidjs/universal` 把 Solid 2 应用渲染为共享 Scene 协议输出（`solid.js` 公共入口），供 Native/WASM 的 Foundation、Settings、Showcase 等应用复用。

## 非职责与边界
- 渲染适配器只生成 Scene 变更。它不直接访问平台 API、宿主渲染引擎或应用业务逻辑。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `solid.ts`：Solid universal renderer 实现；`solid.js`：单行公共入口再导出；依赖 `@cavetto/shared-scene`。

## 测试与验证入口
- `npm run typecheck` / `npm run test:ts`（仓库根）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
