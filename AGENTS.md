# Cavetto — Agent 指南

## 项目方向

Cavetto 是一个轻量、可扩展的应用环境，覆盖 Windows、Linux、macOS、Android、iOS 和 Web。它致力于降低 Cavetto 应用的创建、交付与演进成本，包括可复用的应用界面与用户可自定义的 Shell。它的价值在于用户和开发者能用它完成什么：应用运行经济、易于开发与分发、可组合，并能使用有意义的原生平台能力。

- **运行时与可移植性：** 共享各平台真正语义一致的部分，不把原生能力降到最低公分母，也不付出不必要的运行时成本。当前技术栈是达成这一目标的手段，而非目标本身。GPUI 是当前 UI 后端；[UI 后端架构](docs/UI_BACKEND_ARCHITECTURE.md)定义长期扩展边界，而非强制要求实现另一个后端。
- **图形与 UI 后端演进：** 遵循统一绘制语义、共享计算、原生渲染、后端自治与可插拔演进。让每个后端复用自身成熟的计算、渲染、缓存与资源管理能力，而不是强迫它们采用完全相同的内部算法/数据结构，或把 GPUI 当作唯一的计算提供者与渲染标准。只有在官方公开 API 允许且确有收益时，才允许共享计算与后端之间按需双向交换计算结果与资源引用。对第三方引擎与库，只使用官方公开 API 或经确认的公开扩展点，禁止依赖私有 API，禁止 fork 或维护第三方引擎分支，禁止引入侵入式补丁——所有适配与优化都应建立在 Cavetto 自身边界内的官方公开 API 之上，优先采用公开 API 组合、非侵入式扩展与优雅降级，而不是修改引擎。**唯一获批例外是当前 GPUI UI 后端**：Cavetto 在固定版本的 Zed GPUI v1.30.2 上维护下游补丁集（范围与记录见 [architecture-policy.json](docs/architecture-policy.json)），用于提供上游尚未暴露的合成层、2D 变换与滤镜能力。该例外仅限 L4 UI 后端适配器，不得将 GPUI 类型泄漏到 L1–L3、Core 或应用；进一步扩展补丁集须经显式架构评审；当上游或替代后端覆盖这些能力后，应缩减或退出该例外。按真实功能、性能、稳定性、跨平台兼容性与长期维护成本决策（开闭原则 + 最小充分实现），而非理论零拷贝或局部微优化。
- **应用生态：** 使用户能够选择、组织、个性化与组合应用，以及可复用的资源、服务和界面。将宿主能力与应用自有行为分离；默认视觉风格不限制渲染引擎或第三方创造力。
- **Agent 优先开发：** 让应用行为、状态、交互、错误与性能可观测、可控、可验证。开发工具既是产品，也是我们构建 Cavetto 所使用的工具。
- **工程经济学：** 优先选择正确、有用的结果、短反馈回路、低运行时与维护成本，以及有意义的未来演进。针对具体问题选择恰当的权衡，而不是固定的全局排序。

JavaScript 引擎相关工作使用已接受的 [SpiderMonkey 目标架构](docs/SPIDERMONKEY_RUNTIME_DESIGN.md)与[迁移门禁](docs/SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md)。现有 Hermes 证据仅适用于当前实现，不能验证目标架构。

## 工程意图

把代码、工具、接口、架构、文档和工作流都视为可改变的手段。使用当下最好的方法，包括外部工具、实验与临时诊断。当某种方法缓慢、重复、盲目或不足时，先调查原因并考虑更好的方法，而不是机械重复。如果对工具或工作流的可复用改进对任务有实质帮助，在范围内实施并验证，再用它解决原始问题。一次性脚本可能成本更低；不要只为展示主动性而构建基础设施或抽象。

Cavetto 处于活跃开发中。替换内部设计时，优先只保留一个正确的现行实现，并同步更新其实际消费者、测试与契约；移除过时路径，而不是维护推测性的历史兼容。保留必需的外部契约、用户数据和有价值的历史证据。用户当前明确的指示可以改变已接受的设计；仅凭研究不能授权无关实现或改变公共/安全契约。

**架构可演进性：** 有策略地应用开闭原则。将代码、依赖、库、模块和架构子系统设计为可扩展、可移除、可替换、可重构，且对系统无关部分的影响最小。把实现特有的假设限制在其所属边界内。没有内部实现或架构决策是永久的。实现可替换性时，不引入推测性抽象、不必要的兼容层或无根据的性能与维护成本。

**架构文档：** 维护[架构总览](docs/ARCHITECTURE_MAP.zh-CN.md)，作为 Cavetto 架构统一且持续更新的总览。当变更实质影响架构职责、依赖、执行流、归属、平台边界或扩展与替换边界时，作为变更的一部分更新受影响的架构描述。让图表和描述立足于当前实现与权威契约；区分已实现架构、已接受方向与探索性提案。移除过时描述，而不是累积相互竞争的架构叙事。

架构文档用于解释系统并支持其演进；不得冻结实现选择、复制所属契约，或对局部变更施加不必要的文档工作。

**架构变更审查：** 变更模块归属、依赖、执行流或边界时，必须同时检查其上下层单元与横向关联模块，确认 [architecture-policy.json](docs/architecture-policy.json) 的声明、[catalog.json](docs/product/catalog.json) 的归属与实现无关的描述仍然成立；局部跨域关系变化必须向上检查全局影响，并从全局入口反向追溯到实际实现与测试证据。新增模块、抽象或兼容层必须说明实际必要性，不能仅以“依赖合规”代替架构合理性与最小充分实现。

**Rust Host 功能复用：** 在 Rust Host 侧（`crates/cavetto-core`、`cavetto-foundation-host`、`cavetto-capability-gateway`、`cavetto-dev-host`、`cavetto-host-*` 及各平台适配 crate）新增功能、特性或能力前，必须先检索并阅读相关现有实现与调用链，检查是否已有可复用的接口、类型、Provider、存储/缓存、权限、任务、Exchange 或平台适配路径；优先复用或在原归属边界内扩展现有实现，禁止平行造第二套抽象或绕过既有三空间/能力网关边界。确认无法复用时，必须在变更说明中写明已检查的现有实现及不复用的原因，再添加最小充分的新代码，并按“架构变更审查”同步契约、文档与测试。

## 工作位置

| 领域 | 入口 |
|---|---|
| 运行时、Scene、Host、Motion、能力与 DevTools | [crates/](crates/) |
| 应用框架与示例 | [apps/](apps/)、[renderers/](renderers/)、[shared/](shared/) |
| UI Kit 与 SDK | [packages/](packages/) |
| 构建、平台准备与验证 | [tools/](tools/)、[CI workflows](.github/workflows/) |
| 测试与证据 | [tests/](tests/)、[benchmarks/](benchmarks/) |
| 产品需求与当前设计 | [产品指南](docs/product/README.md)、[文档地图](docs/README.md) |

功能或契约相关工作，先在 [catalog.json](docs/product/catalog.json) 中定位相关 ID。使用 `python3 tools/docs_catalog.py --context ID` 查询其所属方（owner）、直接依赖、源码与测试。修改公共契约时，使用 `--impact ID` 找出直接消费者，只在契约确实变化时才继续向下追踪。局部缺陷或研究任务无需遍历无关文档。所属领域与当前契约定义行为；计划与证据用于解释顺序和历史，不是新的约束。

## 开发、诊断与验证

选择最短的可靠反馈回路。[开发工作流指南](docs/DEVELOPMENT_WORKFLOWS.md)把真实问题映射到可用工具和详细操作手册。

| 情况 | 起点 |
|---|---|
| 平台特定失败、缺少本地目标、CI 试错缓慢 | [交互式 CI runner SSH](docs/SSH_DEBUG_GUIDE.md)、`.github/workflows/ssh-debug.yml`。复用环境做增量构建和聚焦诊断；干净 CI 才是独立验收。 |
| GUI/状态/输入失败、流程漫长脆弱 | [DevTools 迭代指南](docs/ITERATIVE_TESTING_AND_DEBUGGING.md)；检查活动目标，保留第一个失败步骤，并选择信息量最大的控制路径。 |
| 需要实时 JS/状态/hook/mock 或故障探索 | [实时开发](docs/LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md)与[覆盖率/测试](docs/TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)。可信开发权限与普通生产权限不同。 |
| 原生 GUI 或视觉证据 | [测试标准](docs/DEBUG_FIRST_TESTING_STANDARD.md)、[视觉测试](docs/product/features/FTR-TST-009-visual-regression-testing.md)。声称完成时必须使用真实的 Host 输入/渲染。 |
| 基准或跨平台结果 | [验收](docs/ACCEPTANCE.md)；区分已测量阶段、运行时集成与物理呈现。 |

快速检查（选取能证明被改动边界的那几项）：
- `npm run test:protocol` — Scene 协议。
- `npm run test:ts` — TS 契约、Redux 与 SDK 测试。
- `cargo test --manifest-path crates/cavetto-scene-mutation/Cargo.toml` — mutation 引擎。
- `python3 -m unittest discover -s tools/tests -v` — Python 工具链。
- `python3 tools/docs_catalog.py --generate` 再 `--check` — 目录变更后；仅文档修改只需 `--check`。

根据当前源码与目标能力选择实际命令。区分实现、已验证与不支持的路径；成功的 mock 或基准不能证明原生产品行为。把可复用的回归保留在所属测试套件中。报告通过了什么、哪些仍未验证以及原因。

## 仓库约定

- 使用 [命名规范](docs/PROJECT_NAMING_AND_REBRANDING_PLAN.md)中的 Cavetto 自有词汇；上游技术名称保持原样。
- 代码风格遵循仓库内的 [Rust Style](docs/RUST_STYLE.md) 与 [TypeScript / JavaScript Style](docs/TYPESCRIPT_STYLE.md)；两者按本项目实际取舍，新增与修改代码优先执行，存量按清理计划收敛。
- **按需自动读取规范：** 修改 Rust 代码前自动读取 `docs/RUST_STYLE.md`；修改 TS/TSX/JS/JSX 或 Solid 代码、公共 API 文档前自动读取 `docs/TYPESCRIPT_STYLE.md`，无需等待用户提醒。需要在规范归档中核对上游原文或取舍理由时，再读取 `docs/references/` 下对应 README 与归档；参考归档本身不是自动生效的规则。
- 功能元数据保存在 `catalog.json`；生成的功能目录是只读的。只更新本次变更实际影响的元数据或行为契约。
- 安全、协议与平台语义遵循所属契约。不要通过向本文件添加全局例外来解决设计冲突。
- 当出现稳定且普遍有用的导航缺口时，改进本指南。工具限制在 tools 中修复，含混契约由其所属方澄清，重复出现的失败在测试中修复，详细操作知识放进 runbook。