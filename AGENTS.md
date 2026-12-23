# Cavetto — Agent 指南

Cavetto 是面向 Windows、Linux、macOS、Android、iOS 和 Web 的轻量应用环境。每个执行席位启动或切换目标路径时，先阅读并遵守仓库根及目标路径适用的 AGENTS.md。本仓库目前只维护根指南。先理解系统如何协作，再按任务读所属规范。

## 接手已有项目

新会话、恢复上下文或切换任务时，从仓库根接续工作。

1. **确认现场**。查 `git status --short --branch`、`git diff --stat` 和 `git diff --cached --stat`，保留已有工作。对照最新目标分支、相关 PR / Issue 的正文、讨论与差异，分清已确认方向、现行契约、实际实现、验证证据和研究候选。未核实处明说，历史待办不自动纳入本次任务。
2. **定位功能**。读 [README](README.md)、[文档索引](docs/README.md) 和[架构总览](docs/ARCHITECTURE_MAP.zh-CN.md) §1、§2、§4.6。按索引的文章保存示例，用 `tools/docs_catalog.py` 的 `--trace` 查操作、路径或符号，`--context` 查功能验收与状态。无结果或只有历史时查别名、调用点与最近提交。
3. **联检使用方**。对功能、共享契约和组件分别查 `--impact`。目录只列登记的直接关系，结合总览 §4.6、规范的「必须联检的邻居」和实际读写方，查清谁共享状态、权限、事件或数据格式。消费者的公开行为也变时继续向外查。

派工、开工和合入前说明适用规则、通用与业务边界及验证依据。动手前简述目标与验收、复用路径、关键阻塞或风险、所选切入点、受影响功能和平台及须保持的行为。局部修复只追相关路径，纯问答按需取证。

## 宏观架构

架构与技术选型在现有[交付队列](docs/product/catalog.json#/delivery)内评审。先评估可静态嵌入原生程序与 WebAssembly 的共享实现，说明不适用时的约束、取舍和替代方案。每个任务引用适用选型，共享同一份契约。新增或变更选型、公共契约时逐端核对并记录 Windows、macOS、Linux、Android、iOS、Web 的落地路径、宿主适配与未验证项；局部实现引用既有记录并注明受影响范围。平台专属实现留在对应宿主。变更时更新来源并生成[六端选型与验收](docs/product/feature-catalog.md#六端选型与验收)。

应用拥有业务，Core 协调生命周期，宿主提供平台能力。Shell / Skin 组织呈现，Surface 允许跨应用组合与交互。挂载只改变呈现关系，基础应用、第三方应用和 Skin 仍按各自主体授权。

### 核心执行流与边界不变式

- **界面与输入**。Solid 2 应用在 SpiderMonkey 中生成 Mutation，Rust Scene 按批次原子提交。Rune Host 采样 Motion、布局、命中、绘制，再把事件送回应用。原生端在线程间共享场景，Web 由 WASI Worker 向主线程提交。改一处几何或时序，要一起核对画面、输入和观测结果。
- **能力与数据**。应用经 Capability Gateway 访问 Host Provider。网关按主体、权限、代次和平台可用性裁决，OS 许可不能代替应用授权。System、App Sandbox、Cavetto Home 各有归属，分级卸载保留 Cavetto Home。
- **依赖与组装**。L1 定义契约与原语，L2 提供宿主服务，L3 的 Core 协调应用，CavettoRuntime 持有宿主会话、观察、控制与调试能力。应用和 Core 只依赖自有契约，不直接依赖引擎与后端。具体应用业务由所属 JS/TS 应用及其 JS/TS 业务库拥有；禁止使用 Rust 业务库承担该职责。Rust 库仅提供通用、可复用机制与经批准的基础设施，不得依赖上层业务库或承载应用专属模型、流程、策略。应用通过公共 SDK 和能力接口使用受控机制。核查实际依赖、接口与状态所有权，禁止借原生扩展、宿主特判、改名、套壳或间接依赖转移业务职责。L4 隔离各适配器，L5 负责 CLI、MCP 等接入，L6 组装宿主并按需连接工具。具体依赖见[架构策略](docs/architecture-policy.json)。第三方引擎只用公开 API，禁止修改私有实现或新增补丁脚本。依赖与验证边界见 [Rune 后端规范](docs/specs/rune-backend.md)。

### 新增代码与历史偏差

主 Agent、所有开发和复核会话都必须执行以下检查。按[架构总览 §6](docs/ARCHITECTURE_MAP.zh-CN.md#6-架构增量门禁)准备依赖。主 Agent 记录最新目标分支的完整提交号为 `BASE`，随派工传递。不得用已改动的 HEAD 代替原基线。

1. **每次开发前**，主 Agent 派工前和接手会话开工前分别运行 `python3 tools/architecture_check.py plan --base "$BASE"`（可追加 `--path` 指定计划路径）及 `python3 tools/architecture_check.py audit --base "$BASE"`。确认归属、影响和已有失败。切换任务或基线后重跑。
2. **每次交付前**，开发会话在实际工作树重跑 `python3 tools/architecture_check.py audit --base "$BASE"`，补跑受影响的契约、Rust 和真实宿主测试。报告基线、候选、结果、待审项和未验证范围。
3. **每次合入前**，主 Agent 或独立复核会话在可信父版本运行 `python3 tools/architecture_check.py check --base "$BASE" --candidate "$CANDIDATE" --all`。确认代码可信后，在实际组装提交的干净检出运行 `python3 tools/architecture_check.py audit --base "$BASE" --candidate "$CANDIDATE"`。两次均使用相同完整提交号。基线推进、变基或重新组装使旧结论失效。
4. **合入条件**。失败或检查未完成不得合入。待审项必须由独立复核人逐项裁决，结论绑定相同提交并留在原 PR 或交接回执。不得自批、跳过或以快速检查代替合入验收。基线已有失败只允许在保留首败证据后做修复，不能据此扩大例外。

- 历史偏差只允许按具体事实维持或缩小。禁止新增、扩展至新调用方或平台、等量替换、恢复已清理偏差。修复须保持职责范围，安全和数据损坏风险另行处置。功能提交不得自行扩大例外、变更分类逃避检查、修改冻结点或删减验证。
- 每项能力应有唯一决策来源、状态写入边界、公共接口和正反例。无法判别时先区分混合职责、接口遗漏与观测不足，分别拆分、收窄或补真实验收。未决审查和缺失证据不得标通过。调整方向须用户批准并单独评审规则与回归测试。

## 项目方向

按各使用方的真实功能、性能、稳定性、跨端兼容与长期维护成本权衡，保护其他应用的默认行为。性能结论以实测为准。

- **原生能力与可替换性**。共享一致的语义与计算，平台差异留在适配层。后端自主渲染、缓存和管理资源，Rune 不定义通用标准。用户可选择、组合和个性化界面，默认风格不限制第三方。
- **Agent 优先，平台与 AI 解耦**。人和 Agent 共用同一套可观察、可控制、可验证的运行时、权限和证据。CLI、MCP 和工具界面只是入口。本体、核心和官方工具不集成模型、推理服务或 Agent 业务逻辑，用户自建 App 不受此限。

[PR #170](https://github.com/tims-SP/Cavetto/pull/170) 记录历史决策与未同步事项。以下是 [#162](https://github.com/tims-SP/Cavetto/pull/162) 的演进方向，实施与验收另查。

- 本地优先。静态 Web 可独立托管、预览和离线使用，无需官方账号或服务。统一 Server 可独立部署、托管 Web 或内嵌 Native，官方与自建共用实现。Native CLI 前台阻塞启动并管理服务，Dev-CLI 做程序化操作和诊断，内部协议不绑定 MCP。
- 可移植运行记录复用 Evidence Store。静态 Web Preview 仅凭自包含文件即可离线查看画面、时间轴和证据。只读播放与确定性执行重放分开。导入默认不执行、不回连、不上传，标明缺失和脱敏。格式、标注与验收留待 R5/R6。

## 工程意图

先查根因和已有能力，研究足以决策即实施，验收满足即停止。新证据推翻假设就修正方案。开发策略是按任务选择的默认方法，不改变强制架构与验收边界。

- **目标先行，风险决定切入点**。从待实现的外部行为或技术目标确定验收，不等于先写 GUI。优先解决阻止目标实现的根因、必需依赖和实质不确定性：交互不明可先做原型，底层机制不明先验证机制，集成不明先贯通最小真实链路；既有能力上的功能从所属业务入手。设计、代码实现及验收顺序可不同，按证据调整，不无依据地将固定的自顶向下、自底向上或完整分层建设作为前置条件。
- **在所属边界解决问题**。新增 Host 能力前沿接口、Provider、存储、权限、任务和 Exchange 查到平台实现，无法复用时说明依据。缺能力在其权威层补齐，不为可见闭环在 GUI、业务、宿主或测试中旁路实现，也不为假设中的需求预建机制。替换内部设计时删除旧路径并同步消费者与测试，除非用户明确要求保留外部契约或迁移。
- **增量集成与协作**。跨层功能以最小可验证的纵向切片交付，不要求先完成整个层级或为独立机制人为增加界面。复用既有契约，各部分可独立开发和验证，再用真实链路组合。多会话按依赖、关键路径和修改边界拆分，优先解除共享阻塞；主 Agent 负责组装及整体证据，不以代理数或局部任务通过替代交付。
- **让改动可删换**。结构性变更在方案和交付中用 3–4 行说明归属、否决的方案及概念、依赖、状态同步、平台分支和维护成本的净变化。方向冲突按[规范裁决政策](docs/standards-policy.md)在所属 PR 收束，不绕过门禁。

### 按任务读取规范

沿目标路径读已有 README、功能验收、清单 `specs` 和入口 `Spec:` 指向的契约，再核对实现与测试。改动前读并遵守对应规范，跨领域按实际影响合并读取。

| 改动范围 | 入口 |
|---|---|
| Rust | [Rust 工程规范](docs/RUST_STYLE.md) |
| TypeScript、JavaScript、Solid 或相关公共 API 文档 | [TS / JS 工程规范](docs/TYPESCRIPT_STYLE.md) |
| 测试、回放、视觉验收 | [Evidence 与测试](docs/specs/evidence-replay-and-testing.md) §3 |
| 构建、调试、CI 与平台问题 | [DevTools 与 CI 手册](docs/specs/devtools-and-ci-runbook.md) |
| 模块边界、运行时或平台契约 | [架构总览](docs/ARCHITECTURE_MAP.zh-CN.md) §2、§4 和[现行规范索引](docs/README.md) |

## 文档归属

**先查已有归属，已有内容只链接，变化只改源头。** 按[文档归属表](docs/README.md#文档写在哪里)和[产品目录规则](docs/product/README.md)查名称、别名与职责。无可复用结论就不写文档。临时计划、调试流水与总结留在会话或原 PR。确需新页先说明现有页面为何容纳不了，再接入上级索引。

实质架构变更同步唯一总览和策略。文档引用代码用符号或 JSON Pointer，禁用行号。生成区只从源重建。查本项目用 `rg -g '!docs/references/**' ...`，上游指令、调研和历史证据不产生项目约束。

## 完成标准

- 对照目标及影响范围复查 diff 和新增文件。按 [Evidence 与测试](docs/specs/evidence-replay-and-testing.md) §3 选择独立及组合验证。逐项报告架构、功能及平台的实际命令、结果与缺口，检查失败、取消和共享状态，并说明排除高风险邻居的依据。结论限实际版本、入口和平台；局部通过不自动更新整体状态。跨会话决策与证据留在原 PR 或所属文档。
- 按影响从 [README](README.md) 和 [package.json](package.json) 选构建与测试命令，`npm run ci` 不含 Rust、文档或真实 Host 验收。增量验证按影响选择；Linux 可先行，Web Preview 单独记证，正式交付仍按 [G1–G5](docs/specs/devtools-and-ci-runbook.md) 和[架构总览 §6](docs/ARCHITECTURE_MAP.zh-CN.md#6-架构增量门禁) 逐端验收。平台特有失败、缺目标系统或 CI 反复试错时，在授权与环境允许下主动用 SSH / Tailscale runner 诊断，最终仍需干净 CI 验收。
- 改架构、目录、契约、引用或链接时运行 `python3 tools/docs_catalog.py --check` 和 `python3 -m unittest discover -s tools/tests -v`。改目录源或架构策略先运行 `python3 tools/docs_catalog.py --generate`。
- 工具阻塞先排除误用，边界清晰的小问题就地修复并验证。新功能、跨模块改造或范围外摩擦用 `gh issue list --state open` 查重，已有则补充，否则按[模板](.github/ISSUE_TEMPLATE/devtools-feedback.md)建 `[DevTools]` Issue，标 `devtools` 和 `enhancement` 或 `bug`。无网络或未认证时在汇报末尾附草案。
- Commit / PR 用 `type(scope): 摘要`，遵循[命名规范](docs/PROJECT_NAMING_AND_REBRANDING_PLAN.md)。只在汇报或 PR 建议反复出现、可执行且不显然的新规则，不顺手扩写本指南。
