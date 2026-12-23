# Cavetto — 规范采纳、适用与冲突裁决

- **Status:** 现行全局工程治理规范；适用于本仓库的设计、实现、评审与文档维护。
- **上位方向：** [AGENTS.md](../AGENTS.md) 的宏观架构、工程意图与项目方向；本文件解释如何裁决规范，不重新定义项目方向、架构边界或子系统行为。
- **现行入口：** [文档总索引](README.md)、[Rust Style](RUST_STYLE.md)、[TypeScript / JavaScript Style](TYPESCRIPT_STYLE.md)、[架构策略](architecture-policy.json)、[子系统契约](specs/)。
- **参考来源：** [上游参考资料](references/)；引用、归档、研究优先级均不等于采纳。

## 1. 目标与基本原则

规范服务于 Cavetto 的产品目标、真实功能、正确性、性能、稳定性、跨平台兼容性及长期维护成本，而不是为了满足外部项目的全部规则。保留原始参考资料及其版本、来源和许可证；仅将适合本项目的必要规则采纳为现行规范。不得将多个上游指南整体合并、把其中的所有 MUST/SHOULD 当作 Cavetto 的命令，或仅因存量代码采用了某种写法就认为它已获认可。

遵循单一权威来源：每项项目规则在所属规范中维护，其他位置使用引用。现有规范不足以处理新场景时，允许结合证据进行独立判断，不因未找到外部规则而停止正常工程工作。规则的理由和适用条件必须得到理解；不能以“遵守规范”为由破坏其本来要保护的性质。

## 2. 权威来源与规则性质

| 权威来源 | 职责 |
| --- | --- |
| 项目目标与技术方向（AGENTS.md） | 指导整体选择及价值取舍 |
| 现行架构不变式与安全边界（[宏观架构](../AGENTS.md#宏观架构)、architecture-policy.json） | 约束系统组成、依赖和安全正确性 |
| 所属子系统、产品或公共接口契约 | 保证明确范围内的行为；按 docs/README.md 与 Catalog 定位 |
| 项目工程规范（语言、测试、文档等） | 规定实现方式及工程默认实践 |
| 上游参考、RFC、Research、Evidence、Archive | 提供知识、候选方向或历史证据；不独立产生现行约束 |

这不是机械的线性覆盖关系。目标不能作为违反现行硬约束的豁免；若方向与现行契约确有冲突，应经授权的架构决策同步修订契约、策略、实现和验证。编译器、实际平台语义、依赖版本及可复现实验是判断可行性和现状的证据，不能自行替代已生效的产品契约。适用的法律、许可证、安全要求及真实平台限制不能通过本政策豁免。

判断规则时同时区分其性质：

| 性质 | 执行方式 |
| --- | --- |
| Invariant（不变式） | 必须保持；变更须通过相应的架构决策，不得局部绕过 |
| Requirement（要求） | 在规定范围内必须执行；只有明确授权且不破坏上位约束的例外才有效 |
| Recommendation（推荐） | 优先采用；可基于具体场景和证据选择更合适的方案 |
| Default（默认） | 没有实际特殊需求时使用；允许有理由且一致的替代 |

规则性质、适用范围、资料研究优先级和 API 稳定性是不同维度。实验性接口也必须满足安全契约。本分类不要求给所有旧规则新增标签，也不自动降低现有明确的强制要求；无法判定时阅读原文及所属契约，不擅自将硬约束降为建议。

## 3. 适用范围

先判断规则针对的对象、层级、平台、技术栈及版本，区分公共 API 与内部实现、应用与宿主、通用语言语义与框架特定语义。只有在同一场景中无法同时满足的规则才构成实际冲突。

依赖的真实版本和公开契约优先用于确认如何正确使用该依赖；通用工程建议不能改变其运行语义。例如 Solid 的响应式读取规则不能用其他 JSX 框架的习惯替代，Node.js 服务端部署建议也不能直接套用到 Cavetto 的嵌入式运行时。兼容目标由所属兼容契约确定，不因参考上游文档就承诺完整实现其 API。

## 4. 采纳与冲突裁决

遇到实际冲突时，按以下顺序处理：

1. **确认问题与范围。** 定位具体代码、行为、规则原文和版本，明确双方保护的性质；不同作用域的规则分别适用，避免制造伪冲突。
2. **查现行决策。** 通过 AGENTS.md、所属规范、架构策略及现有追溯工具确认有效约束。已有明确裁决时遵循它；不因另一份参考指南更流行或更新而覆盖。
3. **分析设计理由。** 判断候选规则解决的实际问题、适用前提、失败后果和引入成本。首先寻找能够同时满足双方目的的简单方案，不强行二选一。
4. **选择最小充分方案。** 按[工程意图](../AGENTS.md#工程意图)和[项目方向](../AGENTS.md#项目方向)比较真实功能、正确性、性能、稳定性、跨端能力与全系统熵。没有固定的上游项目优先顺序；涉及性能或运行行为的不确定判断应通过实际验证解决。
5. **执行与验证。** 不破坏现行硬约束的局部实现取舍可直接完成并运行相关检查。若需要改变不变式、公共契约、已明确的强制规则或接受实质风险，应提交有依据的修订方案，经项目授权后执行；在此之前不得以临时兼容层、配置开关或局部绕行掩盖冲突。
6. **收束知识。** 有长期、重复适用价值的结论写入所属现行规范，附必要的来源及适用条件；一次性判断留在对应 PR/Issue，实验数据留在 Evidence，尚未接受的方案留在 RFC/Research。不重复维护一个全仓冲突对照表。

对未采纳的外部建议，没有逐条获得批准的要求；只要符合现行契约，开发者和 Agent 应依据实际问题自主选择实现。对尚无法解决且影响正确性、权限或架构边界的冲突，应明确阻塞及所需决策，不猜测、不静默降低要求。发现现行规范内部矛盾时，核对权威来源及历史决策，提出最小修订，不用新增平行规范掩盖问题。

## 5. 外部规范采纳与执行

新增规则至少满足以下条件：解决真实或可合理预见的实质问题；与 Cavetto 的方向和现行契约一致；适用范围明确；预期收益超过认知、实施与维护成本；可通过工具、测试或评审验证。已有等价规则则引用或完善，不重复新增。

采纳时在所属规范中记录必要的规则正文、设计理由、适用范围和来源；涉及例外时说明其边界。引用优先使用仓库中已登记的固定版本或官方原文链接，核对所用依赖的实际版本。不得修改上游归档来制造本项目的裁决，也不要求为每条候选规则建立审批记录。

可机械执行的要求优先使用现有编译器、格式化器、Clippy、TypeScript、ESLint、架构检查或测试。仅当现有工具不能覆盖反复出现的实际问题时才考虑新增工具。工具配置与现行规范冲突时核实并同步修正，不能仅凭工具通过宣称契约满足；原生、视觉和跨端行为仍按 AGENTS.md 规定取得真实证据。

## 6. 已有裁决与典型场景

下表用于说明裁决方式，不是独立规则来源。具体要求、例外和最新状态以右列所属规范为准。

| 场景 | 裁决思路 | 权威入口 |
| --- | --- | --- |
| Google Chromium 限制 async/await 与 Microsoft 异步 API 指南 | Chromium 专属限制不自动适用；根据执行器、线程归属、任务所有权及取消要求选择 | [Rust Style](RUST_STYLE.md) §1、§3 |
| VS Code 控制注释长度与 Rust 公共 API 文档要求 | 区分实现注释与公共契约文档；命名表达实现，文档解释契约及非显而易见的理由 | [Rust Style](RUST_STYLE.md) §6、[TS Style](TYPESCRIPT_STYLE.md) |
| Node Best Practices 的依赖封装建议与减法原则 | 有真实替换边界或隔离需求才建立适配，不为每个第三方库预建包装 | [工程意图](../AGENTS.md#工程意图) |
| Node.js 稳定性价值与 Cavetto 早期破坏式演进 | 现行外部承诺与内部实现区别处理；按已明确契约及项目授权决定兼容义务，不默认维护双轨 | [核心执行流与边界不变式](../AGENTS.md#核心执行流与边界不变式)、[Node 兼容规范](specs/node-compat.md) |
| 通用 JSX/Redux 建议与 Solid 2 响应式语义 | 区分状态所有权及真实运行语义，不将另一框架的示例当作通用接口契约 | [TS Style](TYPESCRIPT_STYLE.md) |

## 7. 例外、更新与废弃

例外限制在必要的对象、场景和期限或退出条件内，记录原因、影响及验证方式；不建立无期限、无责任边界的全局例外。已有架构例外仍由 architecture-policy.json 与 AGENTS.md 管理，本文件不授予新的例外。

外部资料升级不自动修改项目规范。出现新的实际证据、上游行为变化或规则维护成本超过收益时，复核并修订或删除对应规则；同步清除失效引用和不再需要的检查，不为历史决策保留多套现行版本。保持项目规范、源码、工具配置与验收证据一致。遵循文档职责分离：解释、契约、实现、机器门禁与证据各有权威来源。

## 8. 设计参考与原文链接（非规范性）

以下是本政策所借鉴的方法及来源，并非额外强制规则。完整参考清单及许可证见 [Rust 参考索引](references/rust/README.md)、[TS/JS 参考索引](references/typescript/README.md)、[Solid 参考索引](references/solid/README.md)。

| 参考来源 | 借鉴内容 |
| --- | --- |
| [Google Rust Style Guide（固定版本）](https://github.com/google/styleguide/blob/9a3286a5333c7d3b215e02f56e83ba7b977a5e0c/rustguide.md) | 规则目标、作用域、与公共生态规范的关系及自动化重构 |
| [Microsoft Pragmatic Rust Guidelines — About（固定版本）](https://github.com/microsoft/rust-guidelines/blob/28f83063c12243ff21247bf19f7d746328b5c293/src/guidelines/README.md) | 规则准入、实践收益、理解规则目的与避免机械执行 |
| [Rust API Guidelines（固定版本）](https://github.com/rust-lang/api-guidelines/blob/97a0969cb07fe4cabb0eed8a56234053f47d83dc/src/about.md) | 建议性质、公共 API 语境与检查表 |
| [Redux Style Guide（固定版本）](https://github.com/reduxjs/redux/blob/82edd722b27385c2a42713d4ce4b30c8cf512b5b/docs/style-guide/style-guide.md) | 规则强度分级及有理由的偏离 |
| [VS Code Coding Guidelines（固定版本）](https://github.com/microsoft/vscode/blob/5c6958af0a7f476e35087488e2eb2f1e61f4c89f/.github/instructions/coding-guidelines.instructions.md) | 工程指令的适用路径、代码自解释及依赖可见性 |
| [Node.js v24.24.0 — Technical Values](references/node/node-v24.24.0/doc/contributing/technical-values.md) | 项目价值观、冲突目标的情境化权衡 |
| [Node.js v24.24.0 — API Stability](references/node/node-v24.24.0/doc/api/documentation.md) | 稳定性与兼容承诺的独立语义 |
| [Node.js Best Practices — Writing Guidelines（固定版本）](https://github.com/goldbergyoni/nodebestpractices/blob/dc3d60c29d5483d9ea99cf261bbd6203516a2ba7/.operations/writing-guidelines.md) | 基于证据、知识职责互斥与覆盖、限制无关规则 |
| [Solid 2 — Solid for AI Tools（固定版本）](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%285%29guides/%2817%29ai-tools.mdx) | 版本匹配的知识、运行时诊断与实际验证 |
| [Martin Fowler — Mocks Aren't Stubs](https://martinfowler.com/articles/mocksArentStubs.html) | Outside-in 与 Middle-out 的外部行为、领域逻辑及按功能迭代；不强制某一种 TDD 或 Mock 策略 |
| [Barry Boehm — A Spiral Model of Software Development and Enhancement](https://faculty.washington.edu/hazeline/misc/reserve/boehm_spiralmodel.pdf) | 风险驱动决定研究与实现先后，不照搬螺旋模型全部流程 |
| [Tom Hume — Walking with skeletons（引述 Alistair Cockburn）](https://www.tomhume.org/walking-with-sk/) · [Jimmy Bogard — Vertical Slice Architecture](https://www.jimmybogard.com/vertical-slice-architecture/) | 最小真实集成链路、按功能增量交付，不以切片为由改变已有分层与权威边界 |
| [OpenAI — Harness Engineering](https://openai.com/index/harness-engineering/) | Agent 开发的可验证边界与反馈回路，复用现有架构门禁而非新增编排系统 |
| [Cavetto PR #63](https://github.com/tims-SP/Cavetto/pull/63) | 现有方向推导、单一权威来源、分层及机器门禁的历史设计依据 |
