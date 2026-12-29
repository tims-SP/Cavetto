# @cavetto/ui-kit

> 架构定位：`L3-core` · `DOM-UIK` · `CMP-UIK-DESIGN` · **Cavetto UI Kit 设计 tokens 与 Solid 2 组件（经 Host 原语渲染）**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供类型化明/暗语义设计 tokens、排版/圆角/变体配方，以及基于 Solid 2 的 UI Kit 组件与导出注册表（`registry.json`）。

## 非职责与边界
- 只使用公开的宿主原语。UI Kit 不依赖渲染引擎或脚本引擎，也不持有应用的业务状态。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `tokens.ts`：设计 tokens 类型化实现，`tokens.js` 为单行公共入口再导出；`solid/`：Solid 组件与运动封装（`base.tsx`、`overlays.tsx`、`collections.tsx`、`data_content.tsx`、`inputs.tsx`、`motion.tsx`、`companions.tsx` 均已迁为 TSX，对应 `.jsx` 与 `index.js`/`index.jsx` 为具名再导出入口）；`registry.json`：组件元数据与导出登记。

## 测试与验证入口
- `npm run typecheck` 与 `npm run test:ts`（仓库根，先按仓库脚本构建 dist）；组件一致性见产品目录 CMP-UIK-CONFORMANCE 相关测试。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。

## Command 搜索键盘

[Command](solid/collections.tsx#Command) 在 TS 中过滤候选并维护当前项。搜索变化后选中第一条匹配项；上下键循环移动当前项，焦点留在搜索框，回车只执行当前可见项。空列表展示无结果且回车无操作。Esc 清空查询并调用可选的 `onCancel`；内联使用时保留搜索框焦点。`autoFocus` 用于包含它的模态面板。

正式入口是 [showcase](../../apps/uikit-showcase/App.tsx) 的 Collections → Search commands。它复用 Sheet 的 `anchorRef`、取消和卸载后焦点返回，确认后切换 Alpha/Beta。重新打开会重新挂载空查询。普通 Input 不带 Command 标记，仍走原生编辑与提交；修饰键和 IME 组合期间不转发 Command 操作。候选选中状态由 option 的 `selected` 表达；搜索框保持原生 textbox。屏幕阅读器播报和六端实际窗口输入需分别联验。

[专属适配](../../crates/cavetto-rune-host-renderer/src/input/command.rs) 仅在单行 input 同时有 `data-command-input=true` 和 `command` 监听时生效，复用现有 HostEvent 的 `key`，不新增公共事件字段。TS 拥有筛选、选择与取消，适配不保存第二份业务状态。

组件专项：`node --experimental-strip-types tests/ts/run-command-keys.ts`，会构建可供原生 Host 复用的 `dist/command-keys.debug.js`。Rune Runtime 键盘、普通编辑、IME 和焦点返回专项：`cargo test --locked -p cavetto-rune-host-renderer --lib input::command::tests`。前者验证真实 Solid 组件的 Scene 事件联动，后者使用 Rune 的输入与焦点执行；二者不代替 Linux 窗口输入、绘制及系统输入法验收。
