# @cavetto/app-uikit-showcase

> 架构定位：`app` · `DOM-UIK` · `CMP-UIK-COMPONENTS` · **UI Kit 组件展示应用**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 展示 UI Kit 的 Solid 2 组件、变体与主题 token 的示例/回归应用，供组件一致性与视觉验证使用。

## 非职责与边界
- 不直接依赖 `gpui*`/`mozjs`；不包含业务领域状态。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `App.tsx`：组件展示页；`main.tsx`：应用入口；`jsx.d.ts`：Solid JSX 类型声明。

## 测试与验证入口
- `npm run typecheck` / `npm run test:ts`（仓库根）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
