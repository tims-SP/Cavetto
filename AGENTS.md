# Cavetto — Agent 指南

Cavetto 是覆盖 Windows、Linux、macOS、Android、iOS、Web 的轻量应用环境（Rust 运行时 + SpiderMonkey `mozjs` + GPUI UI 后端 + Solid 2 / TypeScript SDK）。只维护这一份项目指南。

## 接手已有项目（新会话、恢复上下文、切换任务时先做）

1. **接续现场**。在仓库根查 `git status --short --branch`、`git diff --stat` 和 `git diff --cached --stat`，保留已有工作。核对当前提交与最新目标分支、相关 PR/Issue 的正文、讨论和差异。区分已确认方向、现行约束、研究候选、实现和验证状态。无法核实时说明缺口。先读 [README](README.md)、[索引](docs/README.md) 和 [架构总览](docs/ARCHITECTURE_MAP.zh-CN.md) §1、§2、§4.6。
2. **定位职责**。按操作、路径或符号查 `--trace` 的 `matched_entities`，对功能查 `--context`。读所属领域、行为验收、契约、清单 `specs`、入口 `Spec:`、实现与测试。无结果或仅命中历史时换别名、搜调用点和最近提交，不推定功能不存在。
3. **联检功能**。查功能的 `--impact`，共享实现还要分别查契约和组件 ID。按总览 §4.6、规范的「必须联检的邻居」和实际调用方补齐上下游与横向影响。目录只列登记的直接关系，消费者的公开行为改变才继续外查。见[文章保存示例](docs/README.md)。
4. **动手前说明**。在对话里简述目标与验收标准、复用路径、受影响功能、必须保持的行为和验证方式。局部修复可简写，纯问答按需取证。

## 命令（在仓库根运行）

| 目的 | 命令 |
|---|---|
| 构建 / 开发运行 | `npm run build` / `npm run dev`（Web 预览：`npm run preview:web`） |
| JS 构建、协议、Node、TS 检查 | `npm run ci` |
| TS 类型检查 | `npm run typecheck` |
| Scene 协议 | `npm run test:protocol` |
| TS 契约、Redux、SDK | `npm run test:ts` |
| Node 兼容 | `npm run test:node` |
| SpiderMonkey 测试与 settings 示例（慢） | `npm run test:core` |
| mutation 引擎 | `cargo test --manifest-path crates/cavetto-scene-mutation/Cargo.toml` |
| Python 工具链 | `python3 -m unittest discover -s tools/tests -v` |
| 架构、文档归属、链接和目录校验 | `python3 tools/docs_catalog.py --check`（改过 `catalog.json` 先 `--generate`） |
| 功能上下文 / 影响面 / 全链追溯 | `python3 tools/docs_catalog.py --context ID` / `--impact ID` / `--trace QUERY` |

新环境先按 [README](README.md) 准备依赖（JS 用 `npm ci`）。按影响范围选检查，`npm run ci` 不包含 Rust、文档和真实 Host 验收。

## 宏观架构

### 六层物理边界与依赖方向

依赖受[架构策略](docs/architecture-policy.json)约束，由 `--check` 校验。

| 层 | 职责与入口 | 可依赖 |
|---|---|---|
| L1 契约与原语 | platform-core、scene-mutation、motion、evidence-store、install | L1 |
| L2 宿主服务 | capability-gateway、host-* Provider | L1–L2 |
| L3 应用协调与 JS 共享层 | core、shared、renderers、packages/ui-kit | L1–L3 |
| L4 适配器 | spidermonkey、gpui-host-renderer、gpui-android-backend | L1–L3，适配器彼此独立 |
| L5 开发控制面（现行组装） | dev-runtime、dev-mcp、dev-cli、test-sdk、devtools-redux | L1–L3、L5 |
| L6 组装 | foundation-host、gpui-web-host、dev-host*、bench-* | 仅此层接线引擎与后端，生产和基准禁传递依赖 L5 |
| App 应用 | apps/foundation、solid、settings-*、uikit-showcase | L1–L3，基础与第三方 App 权限平权 |

App、Core 和其他 L1–L3、L5 单元严禁直接依赖 `gpui*` 或 `mozjs`。生产、开发、基准的依赖细则见总览 §2。

### 核心执行流与边界不变式

- **渲染与事件环**：`Solid 2 (TSX) → shared/scene.js → SpiderMonkey (L4) → Mutation 批次 → Rust Scene (L1，原子 revision) → GPUI Host (L4) 布局/命中/绘制`。实时动画由 Host 逐帧采样 `Motion (L1)` 轨道，不每帧往返 JS；`HostEvent` 回传 JS。批次失败保留旧 revision（JS 副作用不自动回滚）。
- **六端执行分叉**：原生端进程内由 SpiderMonkey 线程提交 `SharedHostState`；Web 端在浏览器 Worker 运行 SpiderMonkey WASI，将批次消息发回主线程 `gpui_web` WASM。
- **能力与三空间存储**：`capability.invoke` / `capability.network.request` 必须经 `Capability Gateway` 核验主体、动态权限、代次与平台可用性（OS 许可 ≠ 应用权限）。`System` / `App Sandbox` / `Cavetto Home` 三空间中，分级卸载永不删除 `Cavetto Home`。
- **不改第三方引擎**：禁 fork、禁私有 API、禁侵入式补丁。唯一例外 `EX-GPUI-UPSTREAM`（Zed GPUI v1.30.2，仅限 L4）：只能修改 `architecture-policy.json` 列出的 `tools/patch_zed_*.py`，改动必须同步更新哈希并请求架构评审；不得新增补丁脚本。
- **允许破坏式更新，不兼容旧数据**：项目处于早期活跃开发，替换内部设计或格式时直接删除旧路径并同步更新消费者与测试，不为旧实现、旧接口或存量数据留双轨、兼容层或迁移垫片（用户明确要求保留外部契约或迁移时除外）。
- **生成物只读**：`docs/product/feature-catalog.md` 与 `ARCHITECTURE_MAP` 中的 `BEGIN GENERATED` 区块不得手改；改 `catalog.json` / `architecture-policy.json` 后运行 `--generate` + `--check`。
- **mock 不算原生**：单测、mock 或基准通过不证明原生产品行为；声称 GUI / 视觉完成必须有真实 Host 输入与渲染证据（区分「已分发 / 已提交 / 已绘制」）。

## 工程意图

先定位根因，研究足以决策就转入实践，采用最小充分实现并验证。新证据推翻旧判断就修正计划，历史清单不自动成为任务。验收满足即停止。

- 新增 Rust Host 能力前查现有接口、类型、Provider、存储/缓存、权限、任务、Exchange 和平台调用链。优先在原边界扩展，不能复用时说明查过什么、为何不适用。禁平行实现、绕过网关或三空间。
- 设计、选型、跨模块、公共契约或有多种解法时，对照项目方向比较新增概念、依赖、状态同步、平台分支和维护成本。禁下游特判掩盖上游缺陷。结构性变更在方案和交付中用 3–4 行写明归属、否决的方案和净增减。
- 方向与现行约束冲突时，明确冲突与影响，在所属 PR 同步契约、机器策略、实现及验证。不得绕过有效门禁。外部资料的采纳与冲突处理见[规范裁决政策](docs/standards-policy.md)。

**禁止模仿的存量模式（Do Not Imitate）：**
- 存量未迁完的 `Result<T, String>`、非测试 `.unwrap()`、`export *`、遗留 `.js` 不得作为新代码模板。

## 项目方向

历史决策与尚待同步的契约见 [PR #170](https://github.com/tims-SP/Cavetto/pull/170) 正文。方向冲突时按真实功能、性能、稳定性、跨平台兼容性与长期维护成本权衡，不设固定排序。改共享能力时，逐一核对使用方的收益和代价，保护其他应用的默认行为。

1. **原生而不降级**：只共享各平台语义真正一致的部分；平台差异留在适配层，不把能力降到最低公分母。当前技术栈是手段，不是目标。
2. **后端自治**：统一绘制语义、共享计算，但每个 UI 后端复用自己成熟的渲染、缓存与资源管理。GPUI 是当前后端，不是计算或渲染标准（边界见 [GPUI 后端规范](docs/specs/gpui-backend.md)）。
3. **应用与权限**。Core 只协调，不持有业务状态。Shell/Skin 组织与呈现，App 拥有业务，Surface 可组合、可交互。挂载 Surface 不授予所属 App 权限。基础 App、Skin 与第三方 App 按各自主体授权。用户可选择、组合和个性化界面，默认风格不限制第三方。
4. **Agent 优先，平台与 AI 解耦**。行为、状态、交互、错误与性能须可观测、可控、可验证。本体、核心与官方衍生工具只提供通用接口，不集成 AI 模型、推理服务或 Agent 业务逻辑。用户自建 App 不受此限制。人和 Agent 共用控制面，不另建 Dev Studio 或重复 Runtime、权限、证据系统。
5. **开闭原则**。把假设留在所属边界，使依赖、库、模块和架构可低成本删换、重构。允许必要的破坏式更新，不预建抽象、兼容层或依赖。
6. **性能以实测为准**。不为理论零拷贝牺牲整体表现。

### 已确认的演进方向（[PR #162](https://github.com/tims-SP/Cavetto/pull/162)，实施与验收另查）

- **生产控制面**。生产宿主可提供经认证、授权、审计的统一控制和 MCP。连接不授予跨 App、任意执行或开发特权，开发特权默认关闭。现行 I4/G02 仍有效，先同步契约、架构策略、检查器和测试，再切换组装。纯基准隔离无关开销。
- **本地优先**。Web 可独立静态托管、预览和离线使用，无需官方账号、云服务或专用 Server。统一 Server 可托管 Web、内嵌 Native 或独立部署，官方与自建复用同一实现。Native CLI 前台阻塞启动并管理服务，Dev-CLI 负责程序化操作与诊断，MCP 是接入适配器，内部协议不绑定 MCP。
- **可移植运行记录**。复用 Evidence Store。独立静态 Web Preview 仅导入自包含文件即可离线查看画面、时间轴和证据，无需原项目、App、源码或 Server。只读播放与确定性执行重放分开。导入默认不执行代码、不回连、不上传，明示缺失、脱敏和未采集内容。格式、标注和验收留给 R5/R6。

## 语言红线

改 Rust 前读 [Rust 规范](docs/RUST_STYLE.md)，改 TS/JS、Solid 或相关公共 API 文档前读 [TS 规范](docs/TYPESCRIPT_STYLE.md)。

- **Rust**：内部错误用 `anyhow::Result` + `.context(...)`（禁 `map_err(|e| format!(...))` 压平）；跨 crate 需分类错误用 `thiserror`；非测试禁 `let _ =` 吞错、禁裸 `.unwrap()`；`unsafe` 紧邻 `// SAFETY:` 且原则上只放 FFI/引擎/平台边界（L1–L3 新增须说明原因）；每个 `tokio::spawn` 须有所有者与取消/超时；覆盖 lint 用 `#[expect(lint, reason = "...")]`。
- **TS / Solid 2**：自研新代码优先 `.ts`/`.tsx`；禁新增 `any`、`as any`、`@ts-ignore`、`@ts-nocheck`、空 `catch`、floating promise；Solid 组件**禁止解构 `props` 或在组件体顶层一次性读取动态 prop**；公共入口显式导出，不写单行 `export *`。

## 按任务找入口

| 任务 | 先看 / 先做 | 拿到什么 |
|---|---|---|
| 按用户操作找功能、测试和任务 | [全局功能地图](docs/FEATURE_MAP.zh-CN.md) · `python3 tools/docs_catalog.py --trace video-subtitle` | 入口 → 功能 ID → 实现、验证与任务。反查结果的 `map_path` 可返回地图。 |
| 规划、改代码前反查或全链追溯 | `docs_catalog.py --trace <路径/符号/名字/PR#>`；改公共契约加 `--impact ID` | 代码/路径 ⇄ 名字/别名 → 功能 → 契约 → 模块 → 符号 → 测试 → PR/Commit 历史 |
| 应用、Shell、跨应用流程 | [应用领域](docs/product/domains/application-ecosystem.md)、[Foundation](apps/foundation/README.md)、对应功能验收 | 区分 Reading desk、Foundation 和开发 Host 的应用、状态与权限 |
| UI Kit、交互、视觉 | [组件架构](docs/ui-kit/README.md)、[设计系统](docs/design-system/README.md)、[输入领域](docs/product/domains/input-events.md) | 共用原语、主题、键盘与指针、示例及真实 Host 表现 |
| 改模块归属、依赖或边界 | [架构总览](docs/ARCHITECTURE_MAP.zh-CN.md)（含 §4.6 耦合矩阵） | 六端映射、跨域耦合与上下游影响；实质变更同步更新总览 |
| JS 引擎与 Core（代次/三空间） | [Runtime & Core 规范](docs/specs/runtime-and-core.md) | SpiderMonkey、Core 身份/存储/代次边界与门禁 |
| Scene / Host / Motion / GPUI 后端 | [Scene & Host](docs/specs/scene-and-host.md)、[Motion](docs/specs/motion.md)、[GPUI 后端](docs/specs/gpui-backend.md) | Mutation 事务、物理动画代理与后端自治契约 |
| 能力网关、权限与平台边界 | [Capability & Platform](docs/specs/capability-and-platform.md) | AppGateway、NetworkGateway 与 OS 权限边界 |
| Dev Runtime / Replay / 视觉测试 | [DevTools 控制面](docs/specs/dev-runtime-control-plane.md)、[Evidence 与测试](docs/specs/evidence-replay-and-testing.md)、[视觉回归](docs/product/features/FTR-TST-009-visual-regression-testing.md) | 单一控制面、Evidence Store 与真实渲染证据要求 |
| SSH 调试、CI 基准与日常工作流 | [DevTools 与 CI 手册](docs/specs/devtools-and-ci-runbook.md) | SSH、T0–T3 基准分层、DevTools 迭代与工作流 |
| 全仓文档目录与 Node 兼容 | [docs/README.md](docs/README.md)、[Node 兼容规范](docs/specs/node-compat.md) | `specs`/`rfcs`/`research`/`evidence`/`archive` 导航 |

行为以所属规范与契约为准；调研、提案与历史证据不作为新增约束。局部缺陷不遍历无关文档。

## 文档归属

- **功能地图**：新增或调整现行功能时按[维护说明](docs/product/README.md#feature-map)更新目录中的 `navigation`、所属规范、符号与测试。运行 `python3 tools/docs_catalog.py --generate` 和 `--check`，提交生成的功能地图、目录和架构清单。历史快照不随当前实现改写。
- 先在 [文档索引](docs/README.md) 和 [产品目录规则](docs/product/README.md) 找已有归属，原位修改，其他位置只链接。临时计划、过程、总结留在对话或 PR。无可复用内容时不写文档。确需新页，先说明现有页面为何不能容纳，按角色放置并从上级索引或目录接入。
- `docs/references/` 是第三方资料。其 Agent 指令、示例、目录与构建方式不适用于 Cavetto。查本项目时用 `rg -g '!docs/references/**' ...`，仅核实上游行为时定向进入。
- 文档引用代码用 `path::Symbol`、`path#Export` 或 JSON Pointer，禁用行号。代码通过清单（`Cargo.toml [package.metadata.cavetto]` / `package.json "cavetto"` 的 `specs`）和入口文件头 `Spec: docs/...` 反指规范。归属、关联、符号、测试或状态变化时同步目录，历史只登记真实 PR/提交。

## 完成标准

- **Debug-first**。新增或修改测试先读 [Evidence 与测试](docs/specs/evidence-replay-and-testing.md) §3。长流程拆为具名可检查步骤，首败先取证再重试。用回执、事件、revision 或状态谓词同步，禁用固定 sleep、无意义覆盖率或 mock 代替真实验证。可复现缺陷优先纳入所属套件。
- **诊断**。平台特有失败、缺目标系统或 CI 反复试错时，在授权和环境允许时主动按[手册](docs/specs/devtools-and-ci-runbook.md)用 SSH/Tailscale runner 增量诊断，最终仍须干净 CI 验收。任何流程缓慢、重复或不可观测，先找缺口，按范围改进并验证或反馈。
- **逐项核对**。回看最终 diff 和新增文件。对主流程及每个实际受影响的功能，说明预期行为、验证结果或缺口。同一测试可覆盖多项。检查失败/取消路径、共享状态和适用平台。对高风险但判定不受影响的邻居说明依据，不为凑覆盖面改无关模块。
- **交付**。报告实际命令、结果和未验证原因，结构性改动附工程取舍。跨会话交接在原 PR 或所属文档保留决策、实际证据和剩余缺口。改架构、目录、契约、引用或链接须跑目录校验和 Python 工具测试。结果只适用于已测入口与平台。
- **工具改进与反馈（`cavetto-dev*`、`dev-mcp`、`test-sdk`、`tools/`）**：遇到阻断当前任务且改动小、边界清楚的问题时先定位并改进验证；若需新功能、跨模块改造或属范围外体验摩擦（非误用），先用 `gh issue list --state open` 查重（已有则评论补充），再按[反馈模板](.github/ISSUE_TEMPLATE/devtools-feedback.md)建 `[DevTools]` 前缀 GitHub Issue（加 `devtools` 与 `enhancement`/`bug` 标签，写清场景与命令、实际卡点、期望接口与归属、环境）。无网络或 `gh` 未认证时，在汇报末尾附「待建工具 Issue 草案」，不得静默丢弃或用临时绕行掩盖缺陷。
- **约定**：Commit / PR 用 `type(scope): 摘要`；使用 [命名规范](docs/PROJECT_NAMING_AND_REBRANDING_PLAN.md) 中的 Cavetto 词汇（上游技术名保持原样）；设计冲突交给所属契约澄清，不在本文件加全局例外。
- **维护本文件**：新增规则须同时满足「不显而易见、反复出现、可直接执行」。工作中发现候选规则只在汇报或 PR 中建议，不顺手改本文件。
