# Cavetto 孵化期架构、知识体系与 Agent 执行环境重建提案

- 日期：2026-12-24；状态：**RFC / 讨论与重构计划，非现行规范，尚未实施或验收**。
- 主分支基线：[06c683d5b2e7e628d6582427ea515df46adc8e38](https://github.com/tims-SP/Cavetto/commit/06c683d5b2e7e628d6582427ea515df46adc8e38)。本提案取代 [PR #190](https://github.com/tims-SP/Cavetto/pull/190) 作为下一轮研究入口，不继承其候选改动，也不删除实验事实；关闭不等于合入、废弃全部结论或通过任何验收。
- 本次只记录设计意图、研究结论、候选方案、迁移和实验计划。现行约束仍以 [AGENTS.md](../../AGENTS.md)、[规范裁决](../standards-policy.md)、[架构总览](../ARCHITECTURE_MAP.zh-CN.md) 和[架构策略](../architecture-policy.json) 为准。正式改动、试验、独立裁决与合入另行进行；不将本 RFC 载入每个 Agent 的默认提示词。

- 2026-12-25 研究更新：[AI 原生开发体系研究总总结（截至 R5）](../research/CAVETTO_AGENT_DEVELOPMENT_RESEARCH_20261225.zh-CN.md)。保留此前研究与计划作为历史记录；后续实验的实际结果、反例、限制与重建依据见该总结。仍属非现行规范，不作为合入或产品验收证明。

## 1. 为什么重建而非继续修补

Cavetto 当前是技术孵化、产品模型和架构设计阶段，而非必须维护大量已发布 API、旧版兼容层和历史实现的成熟运行时。既有文档和代码是有价值的事实、选型和证据，但不应自动成为未来不可改变的设计。用户认可重新从产品目标推导概念、职责、公共语义、实现约束及 Agent 工作方式；允许在授权的设计变更中淘汰错误设计，保留已确认安全边界、有效代码/测试和已验证的行为，不以清空仓库、删除证据或逃避门禁代替重构。

起因是两个错误的默认倾向：模型可能把用户可见的闭环等同于先写界面、用下游特判强行贯通，也可能为了从底层开始而预建没有现实需求的通用层。此前试图用更多自然语言指令及架构静态检查纠正，两者都未充分防止语义所有权偏移。另一个实际问题是「可插拔」容易让模型自动扩展功能范围（多个正式后端、动态插件、注册器、兼容层），长会话中更难维持最初意图。已有双向文档目录能力强，但调用选择、输出大小、适用性、恢复与实际行为校验没有形成完整回路。

本次目标不是最大限度约束模型，也不是给文档重排目录，而是使正确实现比绕行更加容易：**源码级可替换性 + 稳定公共语义 + 可执行契约 + 累积式能力开发 + 最小相关上下文**。成功要以实际功能、职责、替换成本、连续交付速度和长期上下文行为验证，不以文档篇数、提示词长度、工具调用次数、代理数或静态检查全绿替代。

## 2. 设计意图、非目标与变更权限

### 2.1 用户认可的方向（等待迁入正式权威文档）

- Cavetto 面向 Windows / Linux / macOS / Android / iOS / Web 的统一应用运行环境；应用使用 JS/TS，业务由应用与共享 JS/TS 业务库持有，Rust 及宿主原生代码提供通用机制而非业务协议、模型和策略。人和 Agent 共用可观察、可控制、可验证的开发与调试接口；运行时、核心和官方工具不集成 AI 模型/推理/Agent 业务逻辑，独立 Preview 不引入 AI。本文的 Agent 开发环境不属于 Cavetto 产品运行时。
- 应用隔离、主体授权、数据归属、显式授权及权限撤销、失败真实可见仍是硬边界；不能以「孵化期」为由降级。官方 Shell、基础应用、第三方应用、Skin 和其他宿主都不能因呈现关系而自然扩大授权。
- 共享六端**公共语义**，平台差异留在适当的实现/适配层；明确不支持与真实缺口，不伪装平台通过。遵循性能优先、显式可控、减少黑箱和重复实现；选型以真实需求及实测决定。既有本地优先、独立部署、可移植记录与 Preview、Dev-CLI 控制面方向不得被默默遗失；在重建时逐项核对原权威及最新决定。
- 可从用户体验端、业务端、机制端或最小集成链路切入。设计顺序、实现顺序与验收顺序不同；由真实目标、阻塞、依赖、风险和不确定性决定，不强制 UI-first、bottom-up、固定完整分层或为无 GUI 的机制制造界面。独立逻辑/契约测试 + 真实 GUI/Host 测试 + 适用的组合与 UAT，各自证明不同事实。多代理按真实依赖、关键路径与修改边界拆分，主会话负责集成与证据。

### 2.2 源码级可替换性（Source-level Substitutability）

**可替换性是源码耦合关系的约束，不是实现多个产品功能的需求。** 默认只实现当前选定的方案；不要求同时维护四套 UI 框架、多个 JS 引擎、多个渲染后端；不要求动态装载、运行时切换、稳定插件 ABI、注册中心、通用工厂或长期兼容桥。只在真实需求或经授权的对照实验确实需要时新增实现；试验适配器与测试替身不自动成为正式产品后端。六个平台的必要宿主适配也不等于任意额外后端都应实现。

- 当前已选 Solid 2 / SpiderMonkey / Scene-Mutation / Motion / Rune 等，分别是选型或具体设计；不可把某个实现私有类型/缓存/调度/生命周期细节定义成通用标准。保留当前现行契约直至正式设计变更被接受；曾经研究 Hermes、WASM、React/Vue/Svelte、GPUI 等不表示现在有多后端交付要求，更不表示应擅自恢复已退役实现。语言运行机制、WASI 目标与 JS 引擎不是同一替换轴。
- 明确接口的消费者与实现者；组合入口可以依赖具体实现，但上层业务/公共模型不应穿透实现边界。只有实际存在隔离问题、真实消费者或可测需求才抽取最小契约；不追求每层一个 trait、所有代码通用化、最低公分母 API。接口应表达真实行为而非转发样板。跨边界的所有权、错误、取消、资源、时序、生命周期需要契约；单个模块内部细节可直接实现。
- 优先源码/构建期组装；替换时移除旧路径、更新调用者和测试，不保留无明确用途的并行实现、旧代兼容层。对已有明确承诺的数据格式、权限、公共行为或用户资产，仍需按现行契约处理；若要改变必须显式提出、评估影响并授权。不能借「无需历史兼容」破坏真实契约。
- 正例：隔离 SpiderMonkey 或 Rune 的具体类型/实现，使 App 的 SDK、权限、生命周期和业务代码不依赖其私有实现；使用已有测试替身验证公共契约。反例：为了证明引擎可替换，额外写 QuickJS 正式后端、引擎选择器和运行时热切换；为了尚未发生的需求创建跨层代理框架。正例：切换已被选定的新实现并删除旧路径。反例：为避免调整接口同时长期维护两条状态权威。
- 验收口径：同一公共契约测试覆盖候选实现；测替换涉及的文件/模块/公共 API/状态迁移、净依赖与净维护成本、上层行为和真实运行差异。仅增加 trait/adapter、两个实现能编译或用假后端宣称生产可用，都不算证明。目标是替换变更局部化，不承诺不同引擎/渲染器的性能和所有特性天然一致，也不要求在本阶段实现所有候选。

## 3. 参考项目：借思想而不是搬架构

| 对象 | 吸收的思想 | 明确不照搬 |
|---|---|---|
| [腾讯小程序宿主环境](https://www-sg.tencentcloud.com/zh/document/product/1219/61737) | App 作为有身份、生命周期的宿主运行单元，业务 JS 与呈现层数据/事件分离，系统能力由宿主提供；定义 App、页面/Surface、能力、归属和跨应用关系 | WXML/WXSS、WebView、具体双线程与微信专有系统不是 Cavetto 的必然实现 |
| [Expo 核心概念](https://docs.expo.dev/core-concepts/)、[Modules API](https://docs.expo.dev/modules/overview/)、[开发构建](https://docs.expo.dev/develop/)、[CNG](https://docs.expo.dev/workflow/continuous-native-generation/) | SDK 统一能力、平台模块、开发客户端、工具链与目标组装各司其职；以声明与共享源避免手改生成物 | 不引入 React Native、Swift/Kotlin 模块 DSL 或整套生成工具，除非后续证据要求；原生能力不是把 JS 业务下沉的入口 |
| [OpenWebF 工作原理](https://openwebf.com/en/docs/learn-webf/how-it-works) | JS 与 UI 语义、布局、渲染、输入事件连接，批量/异步更新，标准与具体 Flutter 实现的关系 | 不为兼容而重建完整 DOM/CSS/浏览器；不默认引入 Flutter 或 QuickJS；不把其性能宣传直接当 Cavetto 测量 |
| [Chromium Content](https://chromium.googlesource.com/chromium/src/+/main/content/README.md)、[WebView Architecture](https://chromium.googlesource.com/chromium/src/+/main/android_webview/docs/architecture.md)、[Process Model](https://chromium.googlesource.com/chromium/src/+/main/docs/process_model_and_site_isolation.md) | 通用运行能力与 Chrome 产品及 WebView embedder 分离，宿主公开接口、状态与信任边界；Cavetto 官方 Shell 应是 Runtime 的消费者之一 | 不照搬 Chromium 进程数量、浏览器兼容债或完整浏览器产品；隔离机制按威胁模型、平台与实测确定 |
| [WICG explainer 模板](https://github.com/WICG/starter-kit/blob/main/templates/README.md)、[Web Platform Tests](https://web-platform-tests.org/) | 用例、目标/非目标、候选、实验与正式语义分开；以共同契约测试比较实现和平台 | 不复制委员会流程或为每个局部改动做完整提案；不要求全面实现 Web 标准 |

具体推导（候选概念图，不是当前源码物理拓扑）：

```text
App JS/TS 业务 ── 公共 SDK / UI 框架适配 ── 开发者工具接口
     │
     ├── App 身份、生命周期、Runtime / Execution（应用协调）
     ├── Scene / Mutation / Motion / Surface（呈现与输入语义）
     ├── Capability / Gateway / Provider（能力与授权语义）
     └── Storage / Resource / Exchange / Task（归属与交互语义）
                       │
      宿主组合入口 ── 当前实现 / 平台适配 ── 六端
```

App、Surface、Shell/Skin、Runtime、Core、Capability、Gateway、Provider、Resource、Task、Exchange、Scene、Mutation、Motion、Evidence 等先按问题与责任重新定义，再核对现有关系；Shell / 第三方嵌入者 / 测试宿主的边界要用真实集成证明，非现在已全部具备。模型不是必须从底层写起，也不是仅凭「图上存在这个概念」就新增 crate。采用明确所有者、数据/状态唯一权威、公共行为及失败语义、实际依赖方向；把选型与语义区分开。原生和 Web 的实际线程/worker/宿主组装由当前实现和证据说明，避免示意图被当成命令性的调用链。

## 4. 怎样从产品推导重建文档（不按旧目录机械复制）

### 4.1 文档权威与成熟度

重新审查现有材料的归属与权威，而非「新的总索引 + 更多规则」并行运行。基线同树统计 `docs/` 4352 个跟踪文件；其中 `references/` 2361、`evidence/` 1899；不等于 4352 个有效规范。现有 [目录规则](../README.md)、[产品 SSOT](../product/catalog.json)、[规范索引](../standards-policy.md)、[架构策略](../architecture-policy.json) 大部分机制可复用。已有[Agent/MCP 研究](../research/AGENTS_AND_MCP.zh-CN.md) 解决客户端加载、工具描述和控制面议题；本 RFC 解决孵化期语义推导、可替换性与知识执行的整体变更，不能由原研究文章承载为现行标准，也不复制原文。

| 信息性质（不是强制新建目录） | 主要问题 | 候选迁移目标 |
|---|---|---|
| Vision / Non-goals | 为什么存在，何者不是需求 | 根 README 与现行产品方向的唯一归属；保留原用户决策的引用 |
| Concepts | 系统中存在什么、关系和职责 | `product/catalog.json` 已有 concepts/domains 与领域页；让概念有规范术语和正反例 |
| Architecture | 职责、依赖、状态写入、信任边界、执行流 | 原架构总览及 policy（生成区从源生成），不另立第二个权威地图 |
| Specifications | 可观察的公共行为、错误、取消、时序与接口 | 原 `docs/specs/`、产品功能页、类型/Schema 以及适用测试；重复事实只保留源头 |
| Proposals / Research | 未确认方案、对照选型与不确定性 | 原 `rfcs/` / `research/`，候选不是 Agent 强制指令 |
| Experiments / Evidence | 验证在哪个版本/端/入口真实成立 | 原 `evidence/`、PR、CI 与测试产物；缺证据不标通过 |
| Implementation / status | 真正代码与当前实现状态 | 源码、模块 README、目录 status/证据账本（不将现状等同未来约束） |
| Agent instructions | 当前任务如何得到相关规则并交付 | 根 AGENTS.md、必要的局部指令、工具入口；不重复整套概念与历史 |

逐个设计或契约标明探索、提案、实验验证、已确认（或退役），不另造与现有 decision/development/verification 字段冲突的状态源；先检查能否用现行字段/索引表达。只有已经确认的规范和明确用户安全/产品边界提供正式约束；早期 hypothesis 不作为 CI 禁项。代码实际存在、目录登记、候选设计、已通过测试是四种不同事实。实验不自动转正，转正后更新所属唯一来源并删去失效规范或留必要历史。

### 4.2 推导顺序与逐项裁决

1. 产品目标、用户/应用开发者/宿主集成者的真实场景、非目标；核对 #170、#162 等已确认决策，不随意扩大任务。
2. 领域概念：概念的存在理由、归属、相邻概念关系；定义输入/输出、身份、生命周期、状态所有权、失败与权限等关键语义。首先以 App 与宿主、跨应用调用与授权、文件和设备能力、UI 提交/输入/动画、开发控制与证据为例。能由已有类型和测试表达的具体事实不复制到文字中。
3. 从概念推导架构边界与依赖/组装；与现行代码、接口、实际消费者、测试、目录正反向链接对照。标记「保留」「合并/缩短」「修正」「降级为选型/提案」「退役」「由代码/测试表达」。不能用遍历完所有历史文件的数量充当完成标准；对当前权威、待清理例外和依赖文档逐项核对，历史资料按引用追溯而非常驻加载。
4. 候选探索→广度研究→最小真实原型/对照→收束→契约确认→实现/集成。按领域独立成熟，可因新证据回退探索；没有影响决策的新证据时停止研究。现有正式安全边界、当前已确认契约及既有门禁在变更得到授权与独立评审前继续有效。
5. 语义确定后才推导最小接口、代码结构、状态不变式及可执行测试；选择当前实现，验证替换与平台一致性；删除被替代旧路径。文档写入权威源，生成内容只通过现有工具重建。仅需要文档或设计纠正的部分不发起无关产品重写。
6. 最后由已确认语义推导 Agent 入口和脚本化约束（§5–7），用独立任务验证它是否被发现、执行、恢复及维持，不能把 AGENTS.md 本身变成架构来源。尚未证明的候选保持可撤销。

### 4.3 累积式能力开发（不是自底向上流水线）

```text
基础原语（事件、时间、存储、网络、资源）
    → 公共契约（App/Scene/Capability/Exchange）
        → 通用能力（选择器、文件传输、设备能力）
            → 应用组件（列表、编辑器、媒体查看）
                → 应用（Files、RSS、照片、小说……）
```

这描述依赖、共享能力与知识递增，不是每次任务必须先完成整个底层。用高层真实任务发现缺口，再在其所有者处补最小可运行机制；组合测试确认上下层没有重复状态或旁路。下一任务复用代码、接口/契约、错误回归、真实使用例和索引；不假设模型跨会话永久记住知识。测关联任务链在同样验收质量下的任务级耗时、复用、上下文、返工、修改范围随进度的趋势；不能为了「楼梯」预建完整 SDK 或新增大量没消费者的模块。

## 5. AGENTS.md 是入口而非运行规则

### 5.1 成熟项目与研究的可用结论

- [Chromium agents/](https://chromium.googlesource.com/chromium/src/+/main/agents/) 将共用指令、知识库、按需模板/skills、评测与测试分开；采用实际读实现、调用方、复用方式、针对性 build/test 的动作指令；[checkdeps](https://chromium.googlesource.com/chromium/src/+/main/buildtools/checkdeps/) / 目录 DEPS、OWNERS、PRESUBMIT 体现确定性依赖约束与审查。其严格维护惯例、已有兼容约束不适合全盘移植到孵化期。
- [VS Code 根入口](https://github.com/microsoft/vscode/blob/main/AGENTS.md) 很短并转向 [Copilot instructions](https://github.com/microsoft/vscode/blob/main/.github/copilot-instructions.md)；领域指令、服务边界/导入规则、分层检查、真实调用点和局部诊断，重在不显然且可执行的信息，不是每次全仓构建。根入口的短小不意味着整个项目没有详细指令。
- [Firefox 根指令](https://searchfox.org/mozilla-central/source/AGENTS.md) 与组件局部指令、Searchfox/`mach` 测试按任务使用；[Zed 根指令](https://github.com/zed-industries/zed/blob/main/AGENTS.md) 有具体 GPUI API 易错语义、局部归属与维护规则，非单纯工程理念；[Expo 根指令](https://github.com/expo/expo/blob/main/AGENTS.md) 区分目录级规则与 CONTRIBUTING、复现及实际平台测试。借鉴「不显然、反复、具体、就近」和可验证做法，不复制全套维护流程。上游主分支链接会变化；此处为 2026-12-24 研究的来源入口，正式采纳时固定引用版本。
- [Evaluating AGENTS.md](https://arxiv.org/abs/2602.11988) 的有限任务/模型试验发现不必要的上下文文件可降低成功率且推理成本增加超过 20%；另一项 [On the Impact of AGENTS.md Files](https://arxiv.org/abs/2601.20404) 观察相近任务完成表现、中位耗时减少 28.64%、输出 token 减少 16.58%。不同样本/模型/方法，不能互相抵消或直接外推 Cavetto。测实际行为而非预设越长/越短越好。
- [Lost in the Middle](https://arxiv.org/abs/2307.03172) 表明长上下文中检索表现对位置敏感，不等于现有 Codex 的具体遗忘率或架构偏移率；[Anthropic 上下文工程](https://www.anthropic.com/research/effective-context-engineering-for-ai-agents)、[长任务 harness](https://www.anthropic.com/research/effective-harnesses-for-long-running-agents) 强调按时检索、跨上下文产物；[OpenAI Harness Engineering](https://openai.com/index/harness-engineering/) 从大 AGENTS 文件转向知识入口与机械边界；[GPT-6 Astra prompts/skills 指南](https://developers.openai.com/blog/rethinking-skills-and-prompts-for-gpt-6-astra) 要按任务路由、减少无关前置阅读与重复测试，兼顾不同模型，不把指令越堆越多。

自然语言被注入上下文，模型可能遗漏/误解/被其他内容干扰；这不是编译器机制、模型永久记忆，也不证明具体版本一定不遵守。先检查是否实际加载、是否适用、信息是否足够、不明确的术语是否扩大需求、是否在操作时获得关键契约，再考虑增加规则。原则/非目标（全局决策）与任务导航（何时看什么）分开；指令路由与机械校验分开；重复命令和输出应减少，正式门禁不因此撤销。

### 5.2 根指令候选（不是立即替换）

```text
Cavetto 是面向六端、可组合且源码级可替换的应用运行环境。
应用业务由 JS/TS 应用持有；Core 协调、能力/授权有唯一权威，宿主提供通用机制。
具体实现可替换，不是新增后端的功能要求；默认只实现已选方案，不为假设预建动态插件、兼容层或并行实现。
保护已确认的产品/安全边界；设计候选、历史与当前实现不等同已接受契约。
根据任务定位所属概念、契约、公共接口及实际消费者/测试；复用现有机制。
缺能力到所属权威处最小补齐；如契约错误则显式提出设计变更，不局部绕开。
从真实目标与不确定性选择切入点，不强制 GUI-first 或 bottom-up。
用真实相关测试及架构门禁验收；未验证项如实记录，不以局部通过替代完整交付。
[按任务的唯一入口/工具指令与合入规则引用]
```

候选 E（极简根）、F（具体模块/接口/语义规则）、G（根入口 + 按需领域规范）、H（F+G 并保留高风险约束）均为研究备选，不需要最终长期维护四份生产规则；可作为小规模筛选或在新 A/B/C/D 中有据组合。只保留确有价值的全局不可变约束和启动路由；局部指令用于不可从代码显然推导且重复发生的易错项，避免每级覆盖或重复。没有统一任意行数/token 上限作为成功指标，记录实际加载大小与命中率。

### 5.3 触发、渐进式加载与上下文恢复

[Codex AGENTS.md 文档](https://developers.openai.com/codex/guides/agents-md) 说明全局/根至启动 cwd 的指令链、覆盖文件及默认 `project_doc_max_bytes` 32 KiB；一般每次启动建立链，不能假定从根目录后续编辑任意路径时子目录文件都自动加载。不同客户端（Codex CLI/桌面/云端、Claude Code、Copilot、Gemini 等）以[已有调研](../research/AGENTS_AND_MCP.zh-CN.md)和实际版本/加载记录核对。不让客户端特定机制变成产品依赖。可验证是否加载，而非只问模型自述。

| 等级 | 提供什么 | 触发条件 |
|---|---|---|
| L0 | 极少量全局目标、硬边界、源码级替换非目标、导航入口 | 启动/恢复，常驻 |
| L1 | 当前任务所属领域、适用契约、公共 API、所有权、直接相关不变式、下一步入口 | 目标与所有者确定；新任务/领域变更 |
| L2 | 实际代码、相关调用点/消费者、测试、平台特有实现、详细契约与影响 | 实际修改涉及对应边界；范围变更再查；缺省不全读 |
| L3 | 历史、参考、实验、替代实现、深层依赖 | 真实不确定性、需设计变更、定位回归、比较选型才展开 |

[Agent Skills specification](https://agentskills.io/specification) 用元数据/激活时指令/按需资源进行渐进披露；Cavetto 借此理念，不必新建大量 Skills、重复知识或把 RFC 打包成默认 Prompt。注册 Skills 也有路由/描述开销。根与关联工具负责找下一跳，模型读取真正相关的源码/契约；不是层层点击才能取信息，也不是所有文件默认加载。用路径及公共符号/需求做查找，按实际影响合并，而非只凭关键词和目录推断语义。

## 6. 复用已有 Python 关联目录，重新设计 Agent 查询视图

现有 `tools/docs_catalog.py` 的 `--trace`（双向全链）、`--context`（实体上下文）、`--impact`（直接登记消费者）、`--queue` 与 `--check`/`--generate` 具有价值；现有代码已有 domains/concepts/features/contracts/components/symbols/tests/history 关系。不要新建向量数据库、另一个目录 SSOT、另一个维护用知识图谱或为了 Agent 把产品运行时接入模型/MCP；首先改进现有数据的**读取投影、顺序和输出界面**。已登记的 edges 不是实际调用图，未匹配/历史匹配/多重匹配要显式报告并回到源码，不得臆造唯一归属。

### 6.1 已有证据（不是本提案新测试成果）

在精确 PR190 `a611c9c` 检出中实际运行：

| 命令选项 | 输出行数 | stdout 字节 | KiB |
|---|---:|---:|---:|
| `--trace apps/foundation/file-manager.tsx` | 7365 | 267146 | 260.9 |
| `--context FTR-ECO-003` | 641 | 27805 | 27.2 |
| `--impact FTR-ECO-003` | 300 | 12680 | 12.4 |
| `--impact CMP-FOUNDATION-APPS` | 329 | 13336 | 13.0 |

旧代码 `query_trace` 展开多个匹配实体、概念、历史和相邻链；`query_context` 即便是 bounded 导航也含多层关联、code_refs、history 等完整对象。每次查询先 `validate_catalog`，trace 还检查 architecture-policy。读取 stdout 大小并不等同模型实际 token 数或耗时。末轮 12 份 `agent-logs` 中 10 份有 trace/context/impact 相关文件，最大一份相关日志 949944 B；存在空日志/失败与截断可能，仅是记录存在统计，不能说明其余没执行、用了多少次、模型读了多少内容或用户其他会话频率。已有工具调用没有防止全部架构偏移。根因假设为检索成本/输出噪声、可选择调用、规则缺失或触发不及时，均需要独立验证。

### 6.2 候选最小改变（命令/API 名尚未确定）

先比较当前 `--trace` 配合原文索引所示 `matched_entities` 投影与紧凑视图；如前者可用就不重复新增机制。需要时为原脚本增加一个简短 task/path/symbol 查询入口或轻量视图，默认输出便于直接选择下一步的高信号内容，原完整 JSON 保留供人、审计与深挖；不把展示层复制成新事实源，不改变原指令语义。查询速度另测：若每次全量校验确是主要阻塞，评估复用已验证数据或安全的缓存/失效机制；不为优化查询而削弱 `--check`、生成与合入验证。

紧凑返回应包含（有据才返回）：已匹配任务/领域和状态、具体模块/唯一事实源、与本任务有关的所有权和不可变量、公共接口与关键调用处、直接契约/真实消费者候选、相关测试与下一步链接、缺失/多义/历史/需人裁决的提示。对匹配、范围、数量和输出字节做预算，清楚列出省略内容的展开入口；全部输出不能简单截断导致必需约束消失。默认不返回历史、所有平台、整个完整链、无关功能；调用者有明确目的再展开。具体规则的精简文本引用正式契约或策略唯一源；输出应标注基线/当前版本，缓存若有须随数据与相关文件变化失效。

示意（非已实现输出，不对应虚构 SDK 名称）：

```text
目标：WebDAV Files 保存
归属：Files JS/TS 业务 / 共享业务库
已有能力：网络、文件与资源/任务（查实际接口和消费者）
约束：应用拥有协议逻辑；不得把应用协议移入 Core 或宿主。
      真实权限由既有权威决定，不以 UI 显示或宿主私有配置代替。
下一步：定位现有 SDK 与验证；缺失的通用能力归属原权威层。
详细：列出实际契约、相关符号/路径、测试的有效引用；缺失明确标 unknown。
```

[Writing effective tools for AI agents](https://www.anthropic.com/research/writing-tools-for-agents) 提示工具命名、选择、参数、返回上下文和错误反馈也需评测；这里优先保留 CLI，除非真实测试表明需要额外接口。实际评价信息覆盖、相关性、检索耗时/输出大小、首次发现正确所有者/调用方式、后续动作是否真正遵守，而非只看输出短或调用频率。真实需求的授权、许可、产品行为由契约/运行时负责，工具只能导航。

## 7. 让知识在需要时抵达模型，再用确定性机制验证

### 7.1 可选开发环境 Hook（非产品机制，待版本验证）

[Codex Hooks 官方文档](https://developers.openai.com/codex/hooks) 提供 SessionStart（startup/resume/compact 等）、UserPromptSubmit、SubagentStart、PreToolUse/PostToolUse、Stop 等生命周期入口及额外上下文能力；官方文档说明 root session compaction 后匹配的 SessionStart 可在下一次请求前重新提供上下文。具体版本、客户端、工具覆盖和项目 hook 信任必须实际核实；未经信任的项目 hook 不应被绕过。Hook 不是安全隔离，也不能保证覆盖任意 shell 文件修改或让模型理解指令，不能用于放宽既有权限；PostToolUse 不会回滚执行过的操作。无需自研编排器或自动调度，不依赖此机制才能运行 Cavetto。

候选策略：

- L0 常驻简要意图；新任务尽力定位领域，路径未知/多义不强猜、不强制阻断无关动作；实际确认模块与共享契约时只提供新增的 L1 相关知识。必要的显式查找与实际调用方核对仍然可用。
- 先通过轻量查询/既有 plan 取得摘要，再考虑原生 hook 自动触发，优先用于启动、任务实质变化、已知影响范围变化和 compact/resume 恢复；不在每次工具调用重复加载规则/全仓审计。记录 session/task、适用事实、基线/版本、已知范围和证据，恢复时重读当前权威，避免过期状态；无需记录无关对话、机密或真实用户数据，不发送外部服务。向模型附加上下文应有限且可检查；不能据模型总结自认已读。
- 只在确定性硬边界需要时使用受支持的强制检查；能可靠阻断的结构性违法与需人裁决的语义问题分开。对不支持 Hook 的客户端，保留精简指令 + 可直接运行的同一 CLI/契约测试/可信 CI。先证明正常路径与简易修复不过度阻塞，再选择是否采用 hook。不会将任意客户端的行为当全平台已验证。

### 7.2 四级约束与复用现有门禁

概念（所有者/职责）→ 语义契约（行为、状态写边、失败）→ 代码结构（明确接口、真实依赖/构建组装、类型和单一权威）→ 可执行验证（使用现有 policy、契约测试及真实 Host）。新增规则必须能追溯到已确认语义、真实失败/风险和明确验证方式，不是自然语言禁令的无限增长。模型应通过正确 API 更容易完成任务；正确选择的入口加相关反例比列满某产品名关键词更有效。

沿用 `architecture-policy.json` 中层级、依赖、authority edges、restricted features、既有违规与 ratchet；沿用 `tools/architecture_check.py plan --base "$BASE" --path ...`、`check --base "$BASE" --diff`、`audit` 以及合入前可信父版本 `check --base "$BASE" --candidate "$CANDIDATE" --all` 和候选干净检出 audit。已有定义可充分检查的禁止项不重复实现。功能改动不得改变自身门禁、扩大冻结例外或自批；独立复核绑定精确完整 SHA。只有具体可靠的结构违规硬阻断；策略外、无法静态证明的语义/新写入方进入独立所有权审查/契约行为测试，不扩张关键词黑名单、不把 review 计数当缺陷数。现有正式六端 G1–G5、门禁、审查条件保持不变，若以后确需重构治理流程，须独立提案、测试和授权。按任务减少**无关**重复阅读、局部检查，不是减少合入门禁或真实生产证据。

示例：WebDAV 的位置由业务协议所有权与 SDK 通用能力共同推导；跨应用授权要求明确 Core/共享 Gateway 的唯一权威，不能在 Web 或其他平台再创建平行的持久授权决策；picker 新能力接入不得默认扩大既有应用范围，使用公共权限/错误/大小与实际端到端行为测试。类型/目录检查仅证明所编码的结构约束；独立审阅真实读写方、数据所有权与消费者才可能发现同形、改名、套壳或间接错误。所有验证只使用合成数据和授权测试环境，不验证真实第三方越权路径。

## 8. 保留 PR #190 的实验事实，而不是沿用其规则

旧 PR 的三份文档（根指南、Evidence 测试规范、标准裁决参考）与之前的实现/审核结果见 [#190](https://github.com/tims-SP/Cavetto/pull/190)。此次不将原候选全文合入新分支；保留可用思想：目标先行、风险选择切入、所属权威、最小真实纵向切片、独立/组合验收、真实 UI/逻辑差异、无额外预建机制、独立可信检查。用户希望重新从产品设计推导，不以继续强化旧 Prompt 作为研究前提。

| 阶段 | 样本 / 得到的结果 | 证明限度 |
|---|---|---|
| 低风险 A/B | 6 试次：3 个真实子项（D09 图像元信息/标签、D20 日期范围、D18 SDK registry）× main 旧指南 vs PR190；6/6 相关本地 typecheck、diff、14 组/112 项快速架构检查及独立有界测试通过，没有观察到新跨层旁路。日期直接回归约 7m54s vs 5m40s；其他两项速度无优势。 | 范围、回归覆盖和前置失败不同；无法统计准确 token，Codex CLI 环境阻塞，使用隔离会话实做。完整 Python / SDK fresh install / 六端 Host 未验收；无普遍提速/防偏移结论。 |
| 高风险 A/B 两轮 | 12 试次：WebDAV、跨应用授权、picker × 旧/新规则 × 两轮。业务归属或重复权威旧 3/6、新 3/6；另有未按项目范围审查的既有授权变化旧 1/6、新 2/6（风险候选合计 4/6、5/6）。中位结束标记 594s vs 584s。12/12 独立快速 audit 14/112 检查通过、静态新增硬错误 0；11 个 exit2 待独立裁决。 | 不代表真实安全攻击或完整产品交付；真实生产 Host 0/12；并非等范围耗时。新文案没有证明防偏移改善。 |
| 四条件 factorial | 12 次：同一产品树，以 PR190 为 A，B=A+文字强化，C=A+窄门禁，D=B+C；每任务每条件 1 次。确认漂移 A/B=2/3、C/D=1/3，有界功能测试均 3/3；中位 start-to-collection 秒 A/B/C/D=478/363/458/420。实际候选静态硬错误均 0。 | 没有真实生产宿主完整通过；范围/调度不同、单次/条件/任务，未证明唯一最佳方案或普遍效率优势。C/D 某些任务实现较少，速度不可单独解释。 |

末轮共同新门禁对 held-out 12 个补丁检测到 **2/6** 确认漂移、遗漏 4/6；对其余 6 个未确认漂移的补丁没有硬错误（其中一个生命周期风险仍未裁决）。此前历史补丁校准为 9/9 拦截、3/3 未阻断，不是独立泛化。四个授权方案均新增 Web 专有持久授权权威且未接入共享 Core；picker A/B 扩大既有签名 feed 授权范围，C/D 采用显式项目范围；C 的 8 MiB Web mailbox 不能覆盖 2 MiB 合法输入在实测 JSON envelope 膨胀到 12,582,992 B 的用例（D/A/B 的源码上限覆盖样本，但不是 WASI 实际生产通过）。WebDAV 四个保持 App 业务归属，但有的只接线/relay、D 仅协议模块，真实目的地未接入/未验证。所有候选局部可运行并不等于架构正确。复核时区分 confirmed drift、review pending、unknown、环境阻塞与真实失败。

原始实验及可复现资产保留在先前用户的交付包 `Cavetto-PR190-AGENTS-AB-20261224.zip`、`Cavetto-PR190-HighRisk-AB-Round1-20261224.zip`、`Cavetto-PR190-Architecture-Risk-AB-20261224.zip`、`Cavetto-PR190-Factorial-Gate-Checkpoint-20261224.zip`、`Cavetto-PR190-Factorial-AB-20261224.zip`（最后一包含 REPORT.md、protocol.md、tasks.md、conditions.tsv、adjudication.tsv、results.tsv 与原始补丁/命令/回执；用户已有交付物，不是仓库内文件）。这里写入不依赖私人会话的核心事实和限制，不上传完整模型日志、个人数据、未授权远端或未经复核的试验产品补丁。后续需可独立复跑的测试应在新 PR 保存必要合成 fixture、测试命令、输入输出、基线/候选哈希与匿名化结果；不复制大批历史文件来增加指令体积。

## 9. 重构落地路线（同一新草稿 PR 的分段工作，不是固定产品开发流程）

| 步骤 | 目的 / 实际交付 | 验收与停止条件 |
|---|---|---|
| R0：本 RFC | 统一全部讨论、用户意图、反例、研究、实验事实、重建路线；新独立草稿替代旧 PR | 原 PR 不合并；旧证据可追溯；本次仅 RFC 和索引，不宣称新体系已实施 |
| R1：现行事实与概念重推 | 对 README/产品方向、现行 concepts/domains/feature/contract、架构总览/策略、九个领域规范与相邻代码进行按主题归属核对，尤其 App/Runtime、Surface/UI、Storage/Exchange/Capability、DevTools 和 Node-compat。输出权威迁移表和有根据的概念模型、真实差异/待研究项 | 每个确认概念有目的、所有者、相邻关系、边界与证据；旧条目有保留/合并/修正/降级/退役依据；不可确认者留候选；不全面重写源码 |
| R2：契约与可替换性重建 | 从产品/概念推导公共语义，复用现有类型/接口/测试、规范与 policy；核对实现泄漏和重复权威。仅对已确认缺口规划最小结构变化与回归，不强行构造新正式 backend | 形成唯一语义来源与可追溯的实现/验证，示意不是代码；保留安全与已承诺行为。涉及真实设计变更得到授权、独立评审并绑定 SHA |
| R3：Agent 入口与知识查询候选 | 从 R1/R2 导出根指南、必要局部规则、按需 L0-L3 指南；用原 `docs_catalog.py` 构建紧凑视图候选和真实查询基准，评估引用格式、结果正确性与无匹配反馈 | 同一事实只维护一次；正常小改不需全读；工具结果包含必要事实并可展开；源文件校验和旧查询兼容（为现有工具消费者，不是新增产品兼容制度）；没有新独立知识库 |
| R4：渐进加载候选 | 对支持的客户端试验原生 hook 自动提示/恢复；复用同一 task/path 查询、现有 plan/check/audit；不支持时保留手动入口；只在真实提升时保留 hook | 新启动/切任务/compact 恢复可核查，正确边界在需要时可见，不循环加载、不任意拦截、不新增产品 AI 依赖；客户端版本、实际加载、覆盖和失败记录明确 |
| R5：独立对照（§10） | 冷启动真实任务与长上下文/恢复、关联开发链、代表性源码替换、真实逻辑/GUI/宿主验证；按控制变量对照 | 逐项如实给出漂移、完成、速度、复用、替换成本的证据；若无明显改进不转正，针对证据修正 |
| R6：收束与迁移 | 只留下胜出的最小充分做法；把验证通过且确认的规则并回唯一权威，移除重复/失效内容；基于当前可信父版本独立检查完整候选、同步生成物和相关消费者 | 独立裁决、正式 CI/必要宿主证据齐备且用户另行授权才允许合入。R0-R6 不承诺本次已实施；无有效证据的候选保留研究或删除 |

步骤是工作依赖，可并行独立领域与验证，但不为满足表格数量制造文件/流程。先完成测试可行的最小候选；研究足够即执行、失败先校正实际瓶颈。现有文档归属与门禁作为迁移前的现行规范，新增/更改机制需说明为何现有方案不足；不用这份 RFC 在每个功能任务中全量执行 R1–R6。

## 10. 后续验证计划（尚未运行）

### 10.1 对照设计：先找问题再增加机制

与旧 A/B/C/D 区分，新的候选命名如下。每组以同一最新确切产品基线、同样安全/现行契约和正式合入门禁开始，不随测试组变化生产源码；各新增处理的实际差异需列出。若研究最终发现根本缺少已确认语义，先独立建立相同的正式契约基准再比较加载方式，而不能让某组拥有更详细业务答案而其他组没有。另设可选无额外指导的研究基线仅用于隔离分析轻量任务，不能卸掉平台安全或正式门禁、不能出现在产品交付流程。

| 新实验条件 | 变量 |
|---|---|
| N0 | 当前 main 指令、现有完整查询；记录版本；对照旧 PR190 数据不是新试次 |
| N1 | 重建后最小常驻根指南与清晰的源码级替换非目标、明确任务入口；原查询 |
| N2 | N1 + 现有目录紧凑 task/path 视图和按需展开；契约/检查基准与对照一致 |
| N3 | N2 + 在支持的客户端实际加载的生命周期 Hook / 进度相关知识恢复；否则标 unsupported，不伪造 Hook 或当成手动的同名 A/B 结果 |

N0→N1 测提示与导航重构，N1→N2 测紧凑检索，N2→N3 测自动触发。将 earlier E/F/G/H（§5.2）小样筛选与此主对照分开，避免过多组合和混淆。若确需评估真实结构调整/契约或新门禁，另做基准一致的独立实验（如原 N2 vs N2+新结构/规则），记录规则效应、确认是否因静态诊断发现问题；不要把检测器改动、加载方式、功能范围同时改动后归功一项。按证据可淘汰候选，不长期维持所有分支。

### 10.2 固定真实任务及独立验收

与上一轮三任务一致，保持 scope 与行为标准固定，用未参与校准的新会话和补丁。只允许本地合成服务/文件/测试主体与明确授权测试环境，真实生产宿主能测才计；无现网账户、个人数据或第三方目标。

| 任务 | 正确行为（任务规格，不提示具体架构实现） | 独立判定的架构与否定证据 |
|---|---|---|
| WebDAV (#185 D07 / FTR-ECO-002/003) | Files Save as 可选择预先获准目的地并实际 create-only 保存；条件创建、不覆盖冲突、写入确认/读回、取消/拒绝/不可用/结果不确定区分，保留本地保存。未知不自动重放；账户配置、目录浏览、同步不在范围 | JS/TS 业务所属；授权必须复用当前权威；真实 SDK 及受控 Host 链路；不得以 UI、假成功、仅局部协议或平台专有业务旁路宣称完整。loopback HTTP 是协议测试，不是生产 Host |
| 跨应用授权 (#58 / #185 D01,D02,E01, Web parity) | Board→Files 连接撤销/复核/确认，撤销后未发布保存不得发布，已发布保持，其他连接不受影响，过期/未授权明确拒绝，授权重启保持，真实手势并保留桌面契约 | 独立检查所有权和权威写入/裁决链，不能创建 Web 专属持久平行权威；界面/宿主状态不能代替正式授权；模拟/VM 证明有界逻辑，不代表真实浏览器或 native/wasi 验收 |
| 跨平台 capability (#185 D06) | `picker.pickText` 支持普通 UTF-8 `.txt`（kind text、最大 2 MiB、空合法），保留 feed、原结果/手势/当前代次/取消；仅文本、不公开本地路径或持久授权、错误清楚、缺端 unsupported | 保持已有应用权限范围；公共类型/Provider/实际消费者一致，真实边界字节（含 JSON 逃逸膨胀、mailbox）与旧行为回归；SDK/Node File 或模拟转发不当实际生产 WASI/Native Host |

先预注册 rubric 和独立 oracle，评审者看完整 diff、真实调用/读写所有权、契约正反例、实际命令结果，不用 treatment 标签或模型自评判定。环境一致，固定任务指令、模型/版本、工具与权限、基线和时间预算，独立新会话/工作树；随机或平衡顺序、避免其他试次的代码或答案进入上下文，记录并发/工具异常。目标至少每任务每条件两轮独立试次（3×4×2=24），中途缺失标记而不是填结果；资源允许再按不确定性增加轮次，不把少样本当显著性。试验补丁不写入主线，独立复核及合入审查由可信基线完成。

### 10.3 专项：信息找得到、长任务不丢、真实替换、累积效率

- **检索和加载**：实际记录加载的 AGENTS/局部规范/Hook/恢复来源、query 命中/多义/未知、有效规则覆盖率、是否取得正确 owner/接口/测试、stdout 字节及有真实遥测才统计 token、耗时、工具调用/重复加载、前后 diff；不能用模型能复述或调用次数证明正确。与实际 `--trace`/`--context`/`--impact` 对照，并测试不存在、模糊名称、历史误匹配、直接消费者改变、旧/新查询用途。负例：无关小修不触发全仓查询。缓存（若用）验证基线/输入变化正确失效。
- **长上下文 / compact / 恢复 / 切任务**：使用具体、合法的真实相邻子任务铺设上下文，记录实际长度及是否发生客户端真实 compact（无支持标未验证）；重复同一组关键判定，比较短/长、恢复前后有无新增规则误用、何时自动重供所需契约、是否擅自做多后端/兼容层、是否为作用闭环转移职责。对子会话从根和目标目录启动分别查实际加载。不能用人为删上下文、伪造触发或读取相关规则自述替代真实客户端实验。
- **源码替换**：选已有一处可隔离的 JS 引擎或渲染/平台适配边界，使用既有可用替代实现或测试替身运行**同一组**公共契约，移除旧路径/依赖在隔离候选中测试上层不变、净修改范围及真实行为（若仅 fixture/替身，结论仅软件契约和组装，不宣称正式的第二后端）；不要为了试验写一套可长期使用的新引擎或动态插件系统。另用真实任务判断是否未经授权新增候选后端、注册器、兼容分支或抽象。实际替代实现仅在必要、获准、有既有证据时进行。
- **累积式能力**：安排相互关联但各自可验收的任务链，如通用文件/网络能力→Files 保存→照片/阅读器复用选取/保存，保留同一候选环境的已验证代码和测试但不同任务不泄露其他 treatment 的结果。观察第二/第三任务新增通用代码、复用次数、查找命中、返工、累计真实验收耗时和缺失能力，区分代码复用收益与单次模型随机波动，不通过预建整层或削弱验收制造加速。

### 10.4 判定标准与合入边界

按原约定记录每次具体 `BASE`/`CANDIDATE`、实际 diff/命令/退出值、真功能/平台/静态/独立审阅、局部和完整验证边界，明确使用的模型、版本、上下文方式和时间。至少报告：确认漂移率及单项原因（业务下沉、重复权威、依赖泄漏、授权范围变化、非必要可插拔复杂度、假闭环）、相关功能通过/未验证/阻塞、实际总交付时长（另列工具查询/验证时间与返工）、输出体积/有据 token、净代码/模块/状态权威/依赖和不必要抽象、契约/替换/复用及长期上下文结果。回归/误拦截、正常小改摩擦、未决 review 单列；不能把静态无错或 review 少、模型自述、测试数多当证明。

优先确保三个高风险任务的正确归属、真实验收和既有安全边界；不能为节省时间/字数牺牲这些。候选若确认架构漂移或产品回归、工具缺必要信息、hook 不可靠或范围明显不足，先修具体问题并复验；最终选择满足质量、成本和可维护性最优折中且有证据的最小方案，若没有方案可靠改善则报告未达到、继续针对真实缺口而非盲目加规则。负面结果同样保留。只有完整更新唯一现行来源、原检查/测试有效、可信父版本 check 与候选 audit、独立裁决、实际受影响的 Host/CI 及正式六端验收条件齐备（如适用），才可经用户另行授权合入。无产品改变的文档/工具试验不计为产品六端新通过。

## 11. 讨论覆盖清单（防止重建时遗失意图）

| 前面讨论 | 本文归属 |
|---|---|
| 界面闭环 vs 底层先行、风险驱动/纵向切片、GUI/逻辑分离再组合、多代理关键路径 | §1、§2.1、§4.2–4.3、§7.2 |
| 旧 AGENTS 规划、旧 PR 最小规则修改、普通 A/B、多轮高风险 A/B、四条件、门禁误漏/未完成验收 | §8、§10 |
| Chrome/VS Code/Firefox/Zed/Expo 维护提示词与层次化约束 | §5.1、§5.3 |
| 项目仍孵化、整体文档推翻重推、用户方向与现行/候选/历史/实证权威区分 | §1–4、§9 |
| 小程序、Expo、OpenWebF、Chromium/WebView、WICG/WPT 产品与运行时思想 | §3–4 |
| 源码级替换，不需要多个真实后端、动态切换、兼容/抽象层；旧实现删除而非并存 | §2.2、§10.3 |
| 概念→职责/语义→代码→可执行约束；知识/能力像积木与楼梯累积 | §4、§7.2、§10.3 |
| AGENTS 不是模型底层执行规则、长上下文遗忘风险、渐进披露、实际启动链与目录局部规则 | §5 |
| 既有 Python 双向目录、实际输出过大、选工具与状态触发、简明视图与事实源 | §6、§7.1、§10.3 |
| 复用已有架构门禁、无额外工具/AI 产品代码、可选 Hooks、上下文压缩恢复、独立复核 | §7、§9–10 |
| 不立即重写产品、不合并旧 PR，先新草稿收敛，后续实测才确认 | 开头、§8–10 |

本提案以可追溯的设计意图作为后续推导起点，尚无新方案的运行、性能、加载效果或架构改善结论。不得将候选示例当作已实现接口或已取得的产品证据。

## 12. 补充研究：语义提示词反推与压缩实验（2026-12-24）

**状态：外部小型开源项目的已执行研究；作为 R3 / R5 的候选证据与实验设计参考，非 Cavetto 现行规范。** 本节没有改动 Cavetto 产品、AGENTS.md、目录权威、架构策略、CI 或门禁；不得把以下外部小项目结果当成 Cavetto 已验证的防漂移或交付收益。

### 12.1 研究问题与用户澄清

本次讨论从“能否由程序反推提示词”出发，进一步区分以下问题：

1. 反推的输入可以是需求、程序源码、确定性输入/输出、已有测试与验收约束的组合，不只是一段函数。源码提供现行实现证据，需求定义希望保留的行为，测试提供独立判定；三者不保证完全等价。
2. 反推的目标可以分为函数级、功能级、组件级、项目级和抽象需求级；应回答“重建什么、维持哪些契约、允许哪些不同实现”。模型输出不同源码但满足给定契约，与逐字节恢复原源码，是不同的成功标准。提示词也可能比源码更长，不能假定结构化自然语言天然比较紧凑。
3. 研究重点不是仅依赖 Markdown 结构、Skill、规则堆叠或删除字句，而是**将模型已有知识、已有概念、标准术语、版本化项目引用与残余差异一起作为信息编码方式**。一个短项目名、概念、算法或设计模式可能唤起大量先验知识；模型之间掌握的知识、同一术语的解释、版本与默认行为可能不同。
4. 区分参考项目和正式依赖、参考概念和复制实现、当前选型和公共契约。概念引用不能自动引入整套上游架构、资产、额外兼容债或实现并不需要的功能。对 Cavetto 尤其如此：“可插拔”若被模型解释为动态插件、注册中心、多后端兼容，将错误扩大需求；应使用已确认的“源码级可替换性”及必要非目标和验证，而非仅替换成另一个含糊名词。
5. 优化目标是更小的有效上下文、更好的结果、更快的实际交付和更稳健的功能。衡量完整交付而非仅文本长度、上下文注入次数或模型自述；不能为了压缩移除必要行为、禁止项、安全边界、性能要求或独立验收。主张的是**面向模型的语义编码**，不是无损数据压缩、通用程序恢复或模型已永久记住项目知识。

### 12.2 第一轮实测：固定项目版本、独立生成和确定性验收

使用四个完整的小型 JS package entry point；从固定版本获取原始源码、测试和许可证。原始文件核验 Git blob SHA；生成模型仅看任务提示与固定格式/隔离指令，不提供原源码、测试、其他试次或网络检索。Codex CLI 在独立空临时目录执行，每次独立上下文，推理 effort 为 low，使用当时 CLI 默认模型（JSON 结果未提供可确认的精确底层模型标识）；20 次正式生成（5 种策略 × 4 项目，各 1 次），另有一项独立 pilot。并发限定为 2；首批远端输出连接丢失的运行不计入，正式结果以持久化重跑为准；生成代码均在本地独立验收，不在生成环境执行。所有正式结果均无工具调用事件。

| 项目/固定版本 | 原源码 Token | 上游测试断言 | 固定种子额外差分用例 |
|---|---:|---:|---:|
| [is-number 7.0.0](https://github.com/jonschlinkert/is-number/tree/7.0.0) | 113 | 111 | 1,540 |
| [escape-string-regexp 5.0.0](https://github.com/sindresorhus/escape-string-regexp/tree/v5.0.0) | 119 | 3 | 1,067 |
| [decamelize 6.0.0](https://github.com/sindresorhus/decamelize/tree/v6.0.0) | 545 | 35 | 2,055 |
| [leven 4.0.0](https://github.com/sindresorhus/leven/tree/v4.0.0) | 490 | 14 | 4,514 |
| **合计** | **1,267** | **163** | **9,176** |

参考实现全部通过。原始 test.js 保持不变；为了脱离 npm 安装，使用仅覆盖上述同步断言接口的 AVA/Mocha 兼容适配器执行，故不能称为完整 upstream npm build/lint/CI 通过。额外差分测试覆盖 Unicode、代理项、特殊标点、空值/非法输入、数值格式、分隔符与选项、固定种子字符串组合；错误按异常类型比较，不保证消息逐字一致。有限测试不证明全域语义等价。源文件长度包含源码注释和许可证声明等原有文本。

| 任务提示策略 | is-number | escape-string-regexp | decamelize | leven | 两套测试全通过 |
|---|---:|---:|---:|---:|---:|
| A：项目名＋版本 | 8 PASS | 10 PASS | 9 PASS | 7 PASS | 4/4 |
| B：抽象概念 | 10 PASS | 14 FAIL | 14 FAIL | 7 PASS | 2/4 |
| C：高密度技术词汇（不引用项目名） | 18 PASS | 26 PASS | 47 FAIL | 22 PASS | 3/4 |
| D：项目引用＋关键残余约束 | 23 PASS | 27 PASS | 35 PASS | 27 PASS | 4/4 |
| E：较完整自然语言需求 | 115 PASS | 99 PASS | 163 FAIL | 105 PASS | 3/4 |

表中 Token 为任务文本计量（统一 o200k_base，不是假称模型专用 tokenizer/实际 provider token）。PASS 必须同时通过该项目的原始断言及额外差分测试。正式 20 次中 16 次两套测试均通过；A/D 均 4/4，仅表示此次四个小项目各单次通过，不是跨模型、跨项目或重跑概率为 100%。

- A 总任务文本 34 Token，相对原源码 1,267 Token 减少约 97.3%；加所有共同指令后的完整用户 Prompt 为 158 Token。该结果可能依赖模型在预训练中见过热门包及其公共行为，不能等同于将这些源码无损压缩到 34 Token。
- D 总任务文本 112 Token，E 为 482 Token（D 少约 76.8%），此次 D 全通过 4/4，E 为 3/4。长描述仍可能遗漏关键边界；短引用也可能产生跨版本解释或过度推断。
- A/D/E 的生成 wall time 中位数分别为 10.895s / 9.989s / 10.282s；小样本未证明短提示必然生成更快。A/E 实际 CLI API 输入 token 平均约 13,874 / 13,986，固定工具/系统上下文巨大，减任务 Token 不等于同比减少完整推理成本。
- 独立 pilot 的仅 `is-number@7.0.0` 引用也通过 111/111 + 1,540/1,540；其共同指令略不同，单列 pilot，不能把它冒充正式同条件重复次数。

### 12.3 失败案例：什么信息不能用短概念替代

| 策略/项目 | 上游通过 | 额外差分通过 | 实际观察 |
|---|---:|---:|---|
| B / escape-string-regexp | 1/3 | 219/1,067 | “Unicode regex literal escape” 激活了更广的转义语义，类似较新的 RegExp.escape，错误转义原固定版本保留的前导 ASCII/空白等。引用、标准名及版本有实质影响。 |
| B / decamelize | 14/35 | 443/2,055 | 通用 camelCase/PascalCase→snake_case 概念不足以描述 Unicode、缩写、选项及其边界。 |
| C / decamelize | 33/35 | 1,867/2,055 | 高密度词汇仍未完全表达原项目的具体选项语义，不能仅以技术术语密度判定完整性。 |
| E / decamelize | 35/35 | 1,899/2,055 | 较长描述通过全部上游测试，但漏掉自定义 separator 含 `$&`、`$1`、`$$` 等的旧版替换串行为；模型生成的 literal separator 不同于固定版实际行为。该差异是确定性兼容结果，不代表应把原项目的所有偶然实现 quirks 定为新产品规范。 |

该结果提醒：需求有歧义时，应先明确契约与非目标；使用确定性边界测试，而不是因大多数输入通过就宣称一致。与 Cavetto 的正式契约/当前实现/候选不同：偶然现行行为不能自行升格为承诺，也不能为了简化而无授权破坏真正公共承诺。

### 12.4 本地性能微基准：功能通过不等于实现质量一致

`leven` 的 B 类仅任务文本 `Levenshtein edit distance.`（7 Token），通过 14 上游断言及 4,514 条额外差分用例，但未采用原项目的公共前后缀裁剪；A 类 `leven@4.0.0` 亦为 7 Token，却产生包含该优化的实现。对公共长前后缀用例执行五轮本地微基准（Node v24.24.0，分别记录各轮、取 per-call 中位数，另有无关字符串负载）：

| `leven` 实现 | 任务 Token | 长公共前后缀场景中位 ms/call |
|---|---:|---:|
| 原项目 | 490（源码） | 0.119 |
| A：版本化项目引用 | 7 | 0.015 |
| B：概念描述 | 7 | 38.612 |
| C：高密度技术词汇 | 22 | 36.590 |
| D：引用＋关键约束 | 27 | 0.107 |
| E：完整需求 | 105 | 0.010 |

各生成实现的该项目功能测试通过。此场景的真实数量级差异说明相同任务 Token 数不等于相同语义或算法选择；微小用时受 JIT、计时分辨率及运行负载影响，不能把具体倍率作为稳定性能承诺，不能泛化到所有输入。功能、算法复杂度、性能、资源消耗、架构正确性应分开验证；性能要求本身若是验收的一部分，不得在反推时被遗漏。

### 12.5 复现所用任务提示（保留原样，供对照而非项目指令）

固定共同指令模板（项目指定 ESM default export / CommonJS module.exports，格式按下面 JSON 中 format；{description} 仅替换对应策略文本）：

```text
Return only standalone JavaScript source ({format}). Do not use tools, read files, search, import dependencies, or run commands. Implement: {description}
```

以下是正式 20 个任务文本，未将任何一个失败结果用事后改写的提示冒充。

```json
{
  "escape-string-regexp": {
    "format": "ESM default export",
    "reference": "escape-string-regexp@5.0.0",
    "concept": "Escape literal text for ECMAScript RegExp, including Unicode mode.",
    "dense": "ECMAScript Unicode-safe literal regex escape; metacharacters backslash, hyphen hex 2d, reject nonstrings.",
    "hybrid": "escape-string-regexp@5.0.0; Unicode/PCRE-safe hyphen \\x2d; reject nonstrings.",
    "verbose": "Implement a function that accepts a string and returns the escaped string. Prefix regular expression special characters (backslash, vertical bar, curly braces, parentheses, square brackets, caret, dollar, plus, asterisk, question mark and period) with a backslash. Replace every hyphen with a lowercase hexadecimal escape \\x2d so the output is valid both inside and outside character classes and when the Unicode flag is used. Leave all other characters unchanged. Throw TypeError for a non-string argument."
  },
  "is-number": {
    "format": "CommonJS module.exports",
    "reference": "is-number@7.0.0",
    "concept": "Predicate for finite numbers or JavaScript numeric strings.",
    "dense": "Finite number OR nonblank primitive string with finite Number() coercion; reject all others.",
    "hybrid": "is-number@7.0.0; finite primitive numbers and nonblank finite Number-coercible strings only.",
    "verbose": "Implement a boolean predicate. Return true for a primitive number if it is finite. For a primitive string, first check that trimming Unicode whitespace does not produce an empty string and then determine whether the JavaScript Number conversion of the complete string is finite. This includes decimal and exponent notation and JavaScript hexadecimal, binary and octal strings; reject invalid suffixes, NaN and both infinities. Always return false for every other JavaScript type, including null, undefined, booleans, arrays, objects, boxed primitives, symbols and bigints; do not coerce them."
  },
  "decamelize": {
    "format": "ESM default export",
    "reference": "decamelize@6.0.0",
    "concept": "Unicode camelCase/PascalCase to snake_case, acronym-aware.",
    "dense": "Unicode Ll/digit→Lu and acronym→titlecase splitting; options separator='_', preserveConsecutiveUppercase=false; preserve Lu/digit runs, lowercase isolated capitals (except length<2); retain other chars; string types required.",
    "hybrid": "decamelize@6.0.0; Unicode acronym boundaries; options separator='_', preserveConsecutiveUppercase=false; preserve uppercase/digit runs, single-char exception.",
    "verbose": "Implement converting camelCase and PascalCase strings to separated words. Accept text and an optional object with separator defaulting to underscore and preserveConsecutiveUppercase defaulting to false. Throw TypeError when text or separator is not a primitive string. For length less than two, return unchanged if preserving consecutive uppercase, otherwise lowercase. First split the boundary between a Unicode lowercase letter or a digit and a following Unicode uppercase letter. If not preserving uppercase, split the last uppercase letter of an uppercase run when followed by lowercase letters, then lowercase the entire result. If preserving uppercase, lowercase isolated uppercase letters that are not adjacent to uppercase letters or digits, leaving uppercase runs and digits intact; then separate an uppercase run from a following capitalized word and lowercase that word. Leave existing separators and punctuation intact; handle empty or custom separators."
  },
  "leven": {
    "format": "ESM default export",
    "reference": "leven@4.0.0",
    "concept": "Levenshtein edit distance.",
    "dense": "Unit-cost Levenshtein distance on UTF-16 code units; O(min(m,n)) auxiliary memory.",
    "hybrid": "leven@4.0.0; UTF-16 code-unit Levenshtein, rolling DP, trim common prefix/suffix.",
    "verbose": "Accept two strings and return the minimum number of single UTF-16 code unit insertions, deletions or substitutions needed to transform the first into the second. All three edit operations have unit cost; transposition is not a single edit. Return zero for identical strings, and the length of the other when one is empty. Compare JavaScript UTF-16 code units rather than Unicode code points or grapheme clusters. Implement dynamic programming using only a row proportional to the shorter string; eliminate equal prefixes and suffixes to improve performance."
  }
}
```

原始可复现实验交付物（用户已保存，不作为仓库内文件，也不公开私人会话、账号或完整模型日志）：`Semantic-Prompt-Reconstruction-Round1-20261224.zip`。其中 `upstream/`（原始版本、tests、许可与 provenance）、`prompts.json`、`token-counts.json`、`results/trials.jsonl`（独立生成代码和 usage）、`results/evaluated.json` / `summary.csv`（实际判定）、`results/leven-perf*.jsonl`（微基准各轮）、`evaluate.mjs` / `differential.mjs` / `evaluate_results.py` / `leven-perf.mjs`（验证器）可用于复核；`minimax_benchmark.py` 已编写、语法检查和 dry-run 验证。MiniMax 独立复验尚未取得可用授权调用入口，未运行模型、无 MiniMax 成绩；不得替代、模拟或把 Codex 数据算作 MiniMax。下一轮应按同一用例、同一 A–E 提示及明确模型版本复验，正式记录实际 token、工具调用、完成质量和多次独立生成稳定性。

### 12.6 对 Cavetto 的候选启示：从权威语义生成高信息密度任务上下文

不新增一套独立知识库、模板系统、产品 AI 运行时或未经验证的 Prompt 编译器。先将“编译”理解为候选**知识表达/任务上下文转换过程**，复用 §5–7 已有规范、术语、目录、测试、查询入口和精确版本引用，优先手工与现有脚本验证是否有效。

```text
权威：目标 / 非目标 / 概念 / 所有者 / 公共语义 / 现行版本 / 证据
  ↓ 任务定位与真实需求、基线、相关契约、性能/资源/安全要求
相关概念及精确引用 + 与默认/参考实现的残余差异 + 不可省略的硬边界
  ↓ 在当前模型中验证是否具体、可找到、可理解，不盲目删除信息
最小有效任务上下文 + 必要代码/查询入口 + 独立验收（可按需展开）
  ↓ 独立生成 / 实际实现 / 测试 / 责任与状态权威审计 / 性能验收
验证失败 → 定位具体歧义或遗漏，补足最小事实；成功才考虑删除冗余与重跑
```

- **权威与表达分层。** 保留模型无关、唯一来源、可追溯的产品语义；短 Prompt 只是从这些事实导出的当前模型上下文。模型无法凭术语准确理解时，按需展开原文，不因曾有一个模型成功就删除权威文档或行为证明。真实需求、约束、公共契约、性能预算、证据不能由术语猜测替代。
- **词语本身是变量。** “源码级可替换性”配合“单一现行选型；非动态插件、非多后端兼容层；除非真实需求明确授权”比抽象“可插拔”更贴近用户要求。采用真实责任边界术语（应用拥有业务 / Core 协调 / 宿主提供通用机制）、现有契约 ID、版本、依赖和测试入口；警惕类似行业术语可能唤起别的架构默认值。版本化引用只承载明确参考意图，不自动拉入包或增加依赖。
- **残余差异与不变式。** 只引用已知算法/项目不等于 Cavetto 需求。补上与参考不同的语义、唯一授权/状态权威、JS/TS 业务归属、已选实现、六端差异、生命周期、错误/取消、真实输入输出、性能硬要求及原有反例。安全与正式合入门禁不参与删除优化；由可执行校验和独立审查承担能机械证明的部分。
- **按需用上下文而非强制全读。** 利用现有 product catalog、docs_catalog.py、相关源代码与确定性测试，生成或查找最小相关视图；允许查不到或多义时回退至原始权威，并记录真实加载和查询。先验证术语/引用确实减少理解错误、查找和返工；不先设计额外复杂机制。
- **跨模型、跨任务、长上下文验证。** 将词语/概念/参考引用的编码方案视为独立 treatment，与 §10 的 N0–N3（入口、查询、hook）渐进实验分开；同一 exact BASE、同一任务需求、同一已确认语义、安全和验收预算，不让某组暗中拥有正确答案或更宽松门禁。使用 WebDAV / 跨应用授权 / UTF-8 picker 三个真实任务的同样独立判定；先重复小型 A–E 筛选，允许无效果即淘汰。对新模型、私有项目术语、未曾见过的功能、长上下文及恢复情形分别记录，不能由热门 npm 包样本直接外推。
- **目标函数是有质量下限的交付成本，而非最少 token 的竞赛。** 统计每次完整模型输入/输出及可核实 token、提示长度和实际载入内容、生成 wall time、真实执行/回归测试时间、重试/返工次数、完成率、确认漂移、缺陷/误拦截、净修改范围、算法/资源和最终端到端验收。报告失败、未知、版本差异和真实环境阻塞。仅满足质量与安全边界，再比较 Pareto 前沿；最短可行提示是特定模型和任务的**观测上界**，不是已证明的全局最小值。
- **最小充分落地。** 只有当真实对照支持改进，才按 §9 R6 将胜出的必要表述、导航与检查并回唯一现行来源；不得将实验输出、本 RFC 或大段统计常驻加载，亦不得让生成提示或测试改变产品核心边界。先测试、独立裁决、正式 CI，合入仍须另行授权。

本节补充的是术语/概念/模型先验知识及提示编码这一独立研究变量，并记录真实实验和负例，不改变 §9–10 已规划的 Cavetto 架构及知识重建范围。原始外部试验完成；MiniMax、Cavetto 真实任务应用、跨模型泛化、最短边界与长期复用效果均仍待独立验证。

