# Cavetto — Agent 指南

Cavetto 是覆盖 Windows、Linux、macOS、Android、iOS、Web 的轻量应用环境（Rust 运行时 + SpiderMonkey `mozjs` + GPUI UI 后端 + Solid 2 / TypeScript SDK）。全仓仅维护这一份 `AGENTS.md`。

## 1. 命令

| 目的 | 命令 |
|---|---|
| 构建 / 开发运行 | `npm run build` / `npm run dev`（Web 预览：`npm run preview:web`） |
| 本地 CI 等价 | `npm run ci` |
| TS 类型检查 | `npm run typecheck` |
| Scene 协议 | `npm run test:protocol` |
| TS 契约、Redux、SDK | `npm run test:ts` |
| Node 兼容 | `npm run test:node` |
| Core + SpiderMonkey（慢） | `npm run test:core` |
| mutation 引擎 | `cargo test --manifest-path crates/cavetto-scene-mutation/Cargo.toml` |
| Python 工具链 | `python3 -m unittest discover -s tools/tests -v` |
| 架构边界 + 目录校验 | `python3 tools/docs_catalog.py --check`（改过 `catalog.json` 先 `--generate`） |
| 功能上下文 / 影响面 / 全链追溯 | `python3 tools/docs_catalog.py --context ID` / `--impact ID` / `--trace QUERY` |

只跑能证明本次改动边界的几项，不要每次全跑。

## 2. 宏观架构（硬约束）

### 2.1 六层物理边界与依赖方向

依赖**只能从上层指向下层**（`App → L1..L3`；`L4` 适配器彼此独立；详情以 [architecture-policy.json](docs/architecture-policy.json) 为准，由 `docs_catalog.py --check` 阻断检查）：

| 层级 | 职责边界 | 核心单元 | 允许/禁止 |
|---|---|---|---|
| **L1 契约与原语** | 平台无关数据结构、协议解码、动画求解、证据、安装信任 | `platform-core`、`scene-mutation`、`motion`、`evidence-store`、`install` | 只依赖 L1；禁 `mozjs`/`gpui*` |
| **L2 宿主服务** | Capability 注册表、动态权限、网络网关、受控持久化 | `capability-gateway` | 依赖 L1–L2；禁 `mozjs`/`gpui*` |
| **L3 应用协调与 JS 共享层** | 应用身份/生命周期/代次/租约、三空间存储；Solid 2 渲染器与 UI Kit | `core`、`shared`、`renderers`、`packages/ui-kit` | 依赖 L1–L3；禁 `mozjs`/`gpui*`；Core 不持有业务状态 |
| **L4 可替换适配器** | 实现 L1–L3 契约；彼此独立 | `spidermonkey`、`gpui-host-renderer`、`gpui-android-backend` | 依赖 L1–L3；**唯一允许触碰 `mozjs` 与 `gpui*` 的层** |
| **L5 开发控制面（现行组装）** | 单一 Dev Runtime、MCP、CLI、Test SDK | `dev-runtime`、`dev-mcp`、`dev-cli`、`test-sdk`、`devtools-redux` | 依赖 L1–L3, L5；禁 `mozjs`/`gpui*` |
| **L6 组装入口** | 接线 Core + L4 适配器 + 平台后端（生产 / 开发 / 基准宿主） | `foundation-host`、`gpui-web-host`、`dev-host*`、`bench-*` | **唯一允许接线具体引擎与后端的层** |
| **App 应用层** | 业务应用与内置基础 App（Shell/Reader/Files 等） | `apps/foundation`、`apps/solid`、`apps/settings-solid`、`apps/uikit-showcase` | 依赖 L1–L3；基础 App 与三方 App 权限平权 |

### 2.2 核心执行流与边界不变式

- **渲染与事件环**：`Solid 2 (TSX) → shared/scene.js → SpiderMonkey (L4) → Mutation 批次 → Rust Scene (L1，原子 revision) → GPUI Host (L4) 布局/命中/绘制`。实时动画由 Host 逐帧采样 `Motion (L1)` 轨道，不每帧往返 JS；`HostEvent` 回传 JS。批次失败保留旧 revision（JS 副作用不自动回滚）。
- **六端执行分叉**：原生端进程内由 SpiderMonkey 线程提交 `SharedHostState`；Web 端在浏览器 Worker 运行 SpiderMonkey WASI，将批次消息发回主线程 `gpui_web` WASM。
- **能力与三空间存储**：`capability.invoke` / `capability.network.request` 必须经 `Capability Gateway` 核验主体、动态权限、代次与平台可用性（OS 许可 ≠ 应用权限）。`System` / `App Sandbox` / `Cavetto Home` 三空间中，分级卸载永不删除 `Cavetto Home`。
- **不改第三方引擎**：禁 fork、禁私有 API、禁侵入式补丁。唯一例外 `EX-GPUI-UPSTREAM`（Zed GPUI v1.30.2，仅限 L4）：只能修改 `architecture-policy.json` 列出的 `tools/patch_zed_*.py`，改动必须同步更新哈希并请求架构评审；不得新增补丁脚本。
- **控制面演进边界（已确认方向，尚未切换现行门禁）**：生产宿主可以提供经认证、授权、审计的统一控制面与 MCP；不得把开发权限默认开放给生产，也不得将控制面整体视为仅开发期能力。现行 I4 及生产/基准依赖门禁仍有效，实施时须在 [PR #162](https://github.com/tims-SP/Cavetto/pull/162) 的收束中同步修改所属契约、架构策略、检查器和测试，再切换组装；禁止仅改本文件或绕过门禁。纯性能基准仍须隔离非测量所需开销。
- **允许破坏式更新，不兼容旧数据**：项目处于早期活跃开发，替换内部设计或格式时直接删除旧路径并同步更新消费者与测试，不为旧实现、旧接口或存量数据留双轨、兼容层或迁移垫片（用户明确要求保留外部契约或迁移时除外）。
- **生成物只读**：`docs/product/feature-catalog.md` 与 `ARCHITECTURE_MAP` 中的 `BEGIN GENERATED` 区块不得手改；改 `catalog.json` / `architecture-policy.json` 后运行 `--generate` + `--check`。
- **mock 不算原生**：单测、mock 或基准通过不证明原生产品行为；声称 GUI / 视觉完成必须有真实 Host 输入与渲染证据（区分「已分发 / 已提交 / 已绘制」）。

## 3. 宏观工程责任与熵控制（设计、规划、跨边界改动必做）

单个 bug 或局部功能如果只按“最快过测试”或“网上最火的做法”去写，会在大型代码库累积不可逆的熵。**凡涉及新方案设计、技术选型、跨模块/跨层改动、修改公共契约、或存在多种解法时，动手写代码前必须完成以下 4 步推演**（单模块内部局部 bugfix 与纯测试除外）：

1. **查全局关联与反查上级文档**：凡规划方案、修改或变动模块代码前，先看目标模块清单 `specs` / 入口 `Spec:` 注释，并跑 `docs_catalog.py --trace <路径、符号、名字或 PR#>` 与 `--context/--impact` 双向溯源（「代码/路径 ⇄ 名字/概念 → Feature/Contract → Module → Code Symbol → Test → PR/Commit 历史」），对照 [架构总览](docs/ARCHITECTURE_MAP.zh-CN.md) §4.6 耦合矩阵与各规范首部的「必须联检的邻居」，确认根因与联动约束再动手。禁止在下游打补丁掩盖上游契约或抽象缺陷，也不得只看单一局部文件做全局决策。
2. **减法优先**：先搜仓库是否已有原语或服务；优先复用、合并或替换删除旧路径，不堆叠包装层、配置开关或兜底分支。
3. **算全系统熵**：比较候选方案净增的概念数、跨层依赖边、状态同步面、平台差异分支与长期维护成本，选**系统总熵最低**而非当前改动行数最少的方案。
4. **对齐方向并隔离假设**：从第 4 节方向推导方案，说明它为什么适合 Cavetto 自身边界（而非“主流框架都这么做”）；把实现假设关在所属边界内，确保未来可整体删换。

**过程可审计：** 上述结构性改动在出方案和交付汇报时，用 3–4 行写明：**架构归属（层/模块）｜否决的局部或流行方案｜净增与净减的熵**。

**禁止模仿的存量模式（Do Not Imitate）：**
- 存量未迁完的 `Result<T, String>`、非测试 `.unwrap()`、`export *`、遗留 `.js` 不得作为新代码模板。

## 4. 宏观方向（决策罗盘）

方向冲突时按真实功能、性能、稳定性、跨平台兼容性与长期维护成本权衡，不设固定排序：

1. **原生而不降级**：只共享各平台语义真正一致的部分；平台差异留在适配层，不把能力降到最低公分母。当前技术栈是手段，不是目标。
2. **后端自治**：统一绘制语义、共享计算，但每个 UI 后端复用自己成熟的渲染、缓存与资源管理。GPUI 是当前后端，不是计算或渲染标准（边界见 [GPUI 后端规范](docs/specs/gpui-backend.md)）。
3. **宿主与应用分离**：Core 提供协调与能力，不持有应用业务状态；Shell/Skin 负责组织与呈现，App 拥有业务行为，Surface 是可组合的呈现与交互边界。挂载 Surface 不等于获得所属 App 的业务权限。基础 App、Skin 与第三方应用遵循各自的主体权限；用户能选择、组合、个性化应用与界面，默认视觉风格不限制第三方创造力。
4. **Agent 优先，平台与 AI 解耦**：新功能的行为、状态、错误与性能要可观测、可控制、可验证。Cavetto 本体、核心架构及官方衍生工具不集成 AI 模型、推理服务或 Agent 业务逻辑，只提供与调用者无关的接口（CLI、MCP、Server、SDK 等）；用户自行开发的 Cavetto App 不受此产品范围限制。人类和 Agent 复用同一控制面，不另建独立 Dev Studio 或重复 Runtime、权限、证据系统。
5. **开闭原则与架构可演进性**：使新增能力尽量通过已有责任边界扩展；依赖、库、模块与架构可低成本删除、替换和重构，避免实现假设跨边界扩散。不以旧接口或既有目录阻碍必要的破坏式更新，也不为“将来可能”预建抽象、兼容层或依赖；以真实功能、性能和总维护成本检验边界是否合理。
6. **测量胜过理论**：性能决策以实测为准，不追求理论零拷贝或局部微优化。
7. **Web 与 Server 分离（已确认演进方向）**：Web 是可独立静态托管的客户端；Server 提供统一服务接口，可同时托管 Web，可内嵌 Native 本体，也可由原生 CLI 前台阻塞启动并独立部署。官方托管与自建复用同一实现，不因部署形态复制业务或控制逻辑。Web 保持独立静态预览与离线能力，不依赖官方账号、云端服务或专用 Server；Native CLI 管理服务生命周期，Dev-CLI 面向程序化操作和诊断，MCP 只是通用接入适配器，不是内部唯一协议。连接授权不等于跨 App、任意执行或开发特权。具体契约及实施状态见 [PR #162](https://github.com/tims-SP/Cavetto/pull/162)。
8. **可移植的运行证据（已确认演进方向）**：录制与回放复用统一 Evidence Store；支持导出自包含运行记录，在独立静态 Web Preview 中仅导入该文件即可离线查看已记录画面、时间轴与相关证据，不要求原项目、原 App、源码或原 Server。只读历史播放与确定性执行重放必须区分，导入默认不执行代码、不访问原地址、不上传数据；资源缺失、脱敏与未采集信息显式展示。详细格式、标注及验收由 [PR #162](https://github.com/tims-SP/Cavetto/pull/162) 的 R5/R6 收束，不在本文件冻结格式或宣称已实现。

外部参考仅提供候选知识；采纳、适用范围、规则强度及冲突裁决统一见 [规范裁决政策](docs/standards-policy.md)。已有硬约束不得局部绕过；按需读取，不重复维护规则。

**目标驱动与验证闭环**：先明确目标、验收标准及阻碍目标的实际问题；研究服务于决策或验证，证据足够即转入实践。新增任务须能解释对目标的实际贡献；优先最小充分实现，按定位、处理、验证、判定闭环推进。新证据推翻旧判断时及时删改计划；既有任务清单不等于必须执行的工作。验收满足即停止，不以研究数量、测试数量或持续推进代替真实成果。

## 5. 语言红线（按需深查全文）

日常改动先守以下红线；遇到并发、FFI、`unsafe`、Solid 响应式疑难、Redux 或公共 API 文档时，再读取 [RUST_STYLE.md](docs/RUST_STYLE.md) 或 [TYPESCRIPT_STYLE.md](docs/TYPESCRIPT_STYLE.md) 对应章节：

- **Rust**：内部错误用 `anyhow::Result` + `.context(...)`（禁 `map_err(|e| format!(...))` 压平）；跨 crate 需分类错误用 `thiserror`；非测试禁 `let _ =` 吞错、禁裸 `.unwrap()`；`unsafe` 紧邻 `// SAFETY:` 且原则上只放 FFI/引擎/平台边界（L1–L3 新增须说明原因）；每个 `tokio::spawn` 须有所有者与取消/超时；覆盖 lint 用 `#[expect(lint, reason = "...")]`。
- **TS / Solid 2**：自研新代码优先 `.ts`/`.tsx`；禁新增 `any`、`as any`、`@ts-ignore`、`@ts-nocheck`、空 `catch`、floating promise；Solid 组件**禁止解构 `props` 或在组件体顶层一次性读取动态 prop**；公共入口显式导出，不写单行 `export *`。

## 6. 按任务找入口

| 任务 | 先看 / 先做 | 拿到什么 |
|---|---|---|
| 规划、改代码前反查或全链追溯 | `docs_catalog.py --trace <路径/符号/名字/PR#>`；改公共契约加 `--impact ID` | 代码/路径 ⇄ 名字/别名 → 功能 → 契约 → 模块 → 符号 → 测试 → PR/Commit 历史 |
| 改模块归属、依赖或边界 | [架构总览](docs/ARCHITECTURE_MAP.zh-CN.md)（含 §4.6 耦合矩阵） | 六端映射、跨域耦合与上下游影响；实质变更同步更新总览 |
| JS 引擎与 Core（代次/三空间） | [Runtime & Core 规范](docs/specs/runtime-and-core.md) | SpiderMonkey、Core 身份/存储/代次边界与门禁 |
| Scene / Host / Motion / GPUI 后端 | [Scene & Host](docs/specs/scene-and-host.md)、[Motion](docs/specs/motion.md)、[GPUI 后端](docs/specs/gpui-backend.md) | Mutation 事务、物理动画代理与后端自治契约 |
| 能力网关、权限与平台边界 | [Capability & Platform](docs/specs/capability-and-platform.md) | AppGateway、NetworkGateway 与 OS 权限边界 |
| Dev Runtime / Replay / 视觉测试 | [DevTools 控制面](docs/specs/dev-runtime-control-plane.md)、[Evidence 与测试](docs/specs/evidence-replay-and-testing.md)、[视觉回归](docs/product/features/FTR-TST-009-visual-regression-testing.md) | 单一控制面、Evidence Store 与真实渲染证据要求 |
| SSH 调试、CI 基准与日常工作流 | [DevTools 与 CI 手册](docs/specs/devtools-and-ci-runbook.md) | SSH、T0–T3 基准分层、DevTools 迭代与工作流 |
| 全仓文档目录与 Node 兼容 | [docs/README.md](docs/README.md)、[Node 兼容规范](docs/specs/node-compat.md) | `specs`/`rfcs`/`research`/`evidence`/`archive` 导航 |

行为以所属规范与契约为准；调研、提案与历史证据不作为新增约束。局部缺陷不遍历无关文档。

## 7. 完成标准、文档约定与规则卫生

- **Debug-first 测试**：修改或新增测试前读取 [Evidence 与测试](docs/specs/evidence-replay-and-testing.md) §3；长流程按可检查步骤组织，首败先取证再重试，使用回执、事件、revision 或状态谓词同步，不以固定 sleep、无意义覆盖率或 mock 代替真实行为验证。可复现缺陷优先晋升为所属仓库回归测试。
- **决策与现状同步**：继续既有工作前核对最新分支、相关 PR/Issue、所属现行契约与代码/测试证据；明确区分已确认方向、现行硬约束、研究候选、实现及验证状态。用户明确修改的方向与现行门禁冲突时，记录冲突及同步范围，在所属 PR 中收束规范、机器策略和实现；不得静默遵循过时方向，也不得绕过尚有效的门禁。跨会话交接保存必要决策、实际证据及剩余缺口，不把历史计划全部转成任务。
- **交付汇报**：列出执行的命令与结果、未验证项与原因；结构性改动附第 3 节的 3–4 行熵评估。可复用回归放进所属测试套件。
- **文档与引用（双向）**：新增或整理文档按角色归入 [docs/README.md](docs/README.md) 规定目录（`specs/` 唯一现行规范、`rfcs/` 提案、`research/` 调研、`evidence/` 快照、`archive/` 退役），细节留在源码与 Schema 中，不往文档抄代码或排期；文档引用代码一律用符号锚点（`path::Symbol` / `path#Export` / JSON Pointer），禁硬编码易漂移行号；代码引用文档须在单元清单（`Cargo.toml [package.metadata.cavetto]` / `package.json "cavetto"` 的 `specs`）与入口/边界文件头（`Spec: docs/...` 注释）声明所属规范；规划、修改或变动模块代码前先按路径/符号 `--trace` 反查上级文档，变更后同步维护 [catalog.json](docs/product/catalog.json) 的 `aliases`/`couplings`/`code_refs`/`history` 并过 `--check`。
- **主动选择并改进工作路径**：遇到平台特定失败、本地缺少目标系统或 CI 反复试错时，主动按 [DevTools 与 CI 手册](docs/specs/devtools-and-ci-runbook.md) 使用 SSH/Tailscale runner 增量诊断（授权和环境允许时），不等待用户逐次提醒；最终仍须干净 CI 验收。对任何反复、缓慢或不可观测的工程流程，先定位工具与流程的真实缺口，按任务范围复用、改进或记录反馈，不局限于 DevTools。
- **工具改进与反馈（`cavetto-dev*`、`dev-mcp`、`test-sdk`、`tools/`）**：遇到阻断当前任务且改动小、边界清楚的问题时先定位并改进验证；若需新功能、跨模块改造或属范围外体验摩擦（非误用），先用 `gh issue list --state open` 查重（已有则评论补充），再按[反馈模板](.github/ISSUE_TEMPLATE/devtools-feedback.md)建 `[DevTools]` 前缀 GitHub Issue（加 `devtools` 与 `enhancement`/`bug` 标签，写清场景与命令、实际卡点、期望接口与归属、环境）。无网络或 `gh` 未认证时，在汇报末尾附「待建工具 Issue 草案」，不得静默丢弃或用临时绕行掩盖缺陷。
- **约定**：Commit / PR 用 `type(scope): 摘要`；使用 [命名规范](docs/PROJECT_NAMING_AND_REBRANDING_PLAN.md) 中的 Cavetto 词汇（上游技术名保持原样）；设计冲突交给所属契约澄清，不在本文件加全局例外。
- **维护本文件**：新增规则须同时满足「不显而易见、反复出现、可直接执行」。工作中发现候选规则只在汇报或 PR 中建议，不顺手改本文件。