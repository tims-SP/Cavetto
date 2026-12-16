# @cavetto/app-solid

> 架构定位：`app` · `DOM-FRM` · `CMP-SOLID-ADAPTER` · **Solid 2 通用渲染器示例应用**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- Solid 2 universal renderer 的示例应用，展示 Basic 控件、列表、事件与渲染器协议对接（`solid-renderer.js` 配合 `renderers/solid.js`）。

## 非职责与边界
- 不依赖 UI Kit 业务组件库（依赖仅 `@cavetto/renderer-solid` 与 `@cavetto/shared-scene`）；不直接访问宿主能力。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `App.tsx`、`main.tsx`：示例应用（TSX，第 1 批迁移）；`jsx.d.ts`：universal宿主元素的最小 JSX 全局类型声明；`solid-renderer.js`：兼容再导出入口。

## 测试与验证入口
- `npm run typecheck` / `npm run test:ts`（仓库根）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
