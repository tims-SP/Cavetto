# @cavetto/devtools-redux

> 架构定位：`L5-devtools` · `DOM-DEV` · `CMP-REDUX-DEVTOOLS-ADAPTER` · **第一方 Redux Toolkit 开发调试适配器**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- FTR-DEV-008 第一方 Redux Toolkit & Listener DevTools 适配器：向 DevTools 发布有界 Action、选中 State 的 diff/hash 与异步状态，供 Redux 调试/回放使用。

## 非职责与边界
- 仅供 L5 开发组装使用，不得被生产应用直接 import（当前 `apps/settings-redux` 直接导入登记为 EX-006，见 [清理计划](../../docs/ARCHITECTURE_CLEANUP_PLAN.zh-CN.md)）；不替代应用自身 store。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `index.js` / `index.d.ts`：公共入口与类型声明。

## 测试与验证入口
- `npm run typecheck` / `npm run test:ts`（仓库根）；类型声明随公共入口一起检查。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
