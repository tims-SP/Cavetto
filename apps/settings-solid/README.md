# @cavetto/app-settings-solid

> 架构定位：`app` · `DOM-UIK` · `CMP-UIK-COMPONENTS` · **Solid 2 设置示例应用**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 以 Solid 2 和 UI Kit 组件实现设置界面示例，作为设置/重试/能力提示等 UI Kit 一致性验证的应用入口。
- **Data & Chart** 每页显示十条内置审计记录。排序作用于整批记录，返回标签时保留当前页。

## 非职责与边界
- 不直接依赖 `rune` 和 `mozjs` 或宿主平台 API；不包含业务持久化逻辑。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `App.tsx`：设置界面（TSX，第 2 批迁移）；`main.tsx`：应用入口。

## 测试与验证入口
- `npm run typecheck` / `npm run test:ts`（仓库根）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
