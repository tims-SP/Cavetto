# @cavetto/ui-kit

> 架构定位：`L3-core` · `DOM-UIK` · `CMP-UIK-DESIGN` · **Cavetto UI Kit 设计 tokens 与 Solid 2 组件（经 Host 原语渲染）**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供类型化明/暗语义设计 tokens、排版/圆角/变体配方，以及基于 Solid 2 的 UI Kit 组件与导出注册表（`registry.json`）。

## 非职责与边界
- 不直接依赖或调用 `gpui*`/`mozjs`；不拥有业务状态，不绕过 Host 原语自建渲染后端。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `tokens.ts`：设计 tokens 类型化实现，`tokens.js` 为单行公共入口再导出；`solid/`：Solid 组件与运动封装（`base.tsx`、`overlays.tsx`、`collections.tsx`、`data_content.tsx`、`inputs.tsx`、`motion.tsx`、`companions.tsx` 均已迁为 TSX，对应 `.jsx` 与 `index.js`/`index.jsx` 为具名再导出入口）；`registry.json`：组件元数据与导出登记。

## 测试与验证入口
- `npm run typecheck` 与 `npm run test:ts`（仓库根，先按仓库脚本构建 dist）；组件一致性见产品目录 CMP-UIK-CONFORMANCE 相关测试。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
