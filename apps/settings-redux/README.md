# @cavetto/app-settings-redux

> 架构定位：`L6-dev-composition` · `DOM-DEV` · `CMP-REDUX-DEVTOOLS-ADAPTER` · **仅在开发/测试组装中运行的 Redux Toolkit 设置示例**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 演示 Redux Toolkit 状态与设置界面的示例应用，提供 `store.js` 与 `store.d.ts` 作为类型化 store 入口。

## 非职责与边界
- 本示例是 `L6-dev-composition` 开发组装样例，可依赖 `L5-devtools` 的 `@cavetto/devtools-redux`；不进入生产或基准组装，不得被生产应用直接依赖。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `App.tsx`、`main.tsx`、`jsx.d.ts`：界面、入口与 Solid JSX 类型声明；`store.js` / `store.d.ts`：必要保留的 Redux store 及其类型声明。

## 测试与验证入口
- `npm run typecheck`、`npm run test:ts`（仓库根）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
