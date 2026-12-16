# @cavetto/shared-scene

> 架构定位：`L3-core` · `DOM-FRM` · `CMP-SHARED-SCENE` · **Scene 协议与工作负载分析的 JS 共享模块**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../docs/ARCHITECTURE_MAP.zh-CN.md](../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../docs/architecture-policy.json](../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../AGENTS.md)。

## 职责
- 提供非 DOM 的 JS retained Scene 图、监听器表、公共 Scene/Workload 入口（`scene.js` / `scene.d.ts`、`workload.ts`），供 JS 渲染器、应用与基准共享。

## 非职责与边界
- 不依赖 Solid 或宿主 UI 后端；不直接访问平台能力或 DevTools。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `scene.js`：必要保留的 Scene 协议与运行时共享 JS，配 `scene.d.ts` 类型声明；`workload.ts`：共享基准工作负载（TS），`workload.js` 单行再导出入口。

## 测试与验证入口
- `npm run typecheck` / `npm run test:ts`（仓库根）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
