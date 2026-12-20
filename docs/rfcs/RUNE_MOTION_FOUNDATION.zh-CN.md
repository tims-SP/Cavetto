# Rune Motion 作为 Cavetto 动画底座（RFC）

> 状态：候选方案，待评审、实验和验收；不改变现行契约，不代表已经实现或确认性能收益。

## 1. 目标与前置关系

在 [PR #172](https://github.com/tims-SP/Cavetto/pull/172) 的 Rune 后端迁移基础上，将通用动画执行交给上游 `rune-motion`，Cavetto 作为高级动画控制与产品语义层。目标不是仅使用 Rune 绘制，也不是把两个动画引擎串联，而是让经验证可替代的原有动画执行代码退出生产路径，降低维护成本且不损失现有动画行为。

本 RFC 独立评审；实施在 #172 建立可运行 Rune Host 基线后进行，也可在 Lab 先做独立验证。#172 第二批保留 Cavetto Motion 的约束仍适用其自身迁移过程；本 RFC 不要求其同时替换动画，不保留 GPUI 回退或永久双引擎。未验收的候选不覆盖 [现行动画契约](../specs/motion.md)。兼容性基线以现行契约 H01–H20 为准，同时核对已有实现、实际用户行为和历史证据；现行尚未完成的场景不得伪装为已支持。

**非目标**：新增完整 3D 引擎、Three.js/WebGPU JS API、修改 Rune 私有 API、fork Rune、重写 Solid SDK、权限或业务运行时。完整三维场景/外部 GPU Surface 另案；本次仍需覆盖 H13 已定义的 3D UI 变换，不以独立 3D 引擎代替。

## 2. 职责与单一所有权

```mermaid
flowchart TD
    A["Solid 2 / TS：MotionDescriptor、MotionIR"]
    B["Cavetto：身份、控制、策略、会话、观测"]
    C["L4 Rune 适配：翻译命令、绑定属性、统一帧时钟"]
    D["rune-motion：轨道、物理求解、曲线、编排"]
    E["Rune Host：布局、呈现、合成、命中"]
    F["DevTools / Evidence：统一契约与回放"]
    A --> B --> C --> D --> E
    E -->|"布局快照、输入、帧回执"| B
    B --> F
    E --> F
```

| 层 | 归属 | 不承担 |
|---|---|---|
| L1 / Cavetto 自有契约 | Motion IR、属性/控制语义、稳定身份、可序列化快照、能力声明、验证标准 | 不暴露 Rune 类型，不引入第二个通用求解器 |
| Cavetto 上层控制 | Timeline、State Machine、Interactive Driver；共享元素/TransitionSession、Surface 生命周期、手势与 OS 进度仲裁、属性优先级/冲突策略、Reduce Motion、诊断与证据 | 不重复求解、存储同一执行轨道，不接管业务状态 |
| L4 Rune 适配与 rune-motion | 通过公开接口调用 AnimationStore、Spring、Curve、Keyframes、Choreography、Scene 等；一处绑定属性与采样输出 | 不承担跨应用授权，不维护应用状态，不 fork 上游 |
| Rune Host / L6 组装 | 布局、原生帧调度、绘制、合成、输入命中、资源管理；原生与 Web 采用各自经验证的执行路径 | 不为同一属性另启隐式动画，不把结果逐帧发回 JS |

- 现有 `cavetto-motion` 名称可保留为 Cavetto 自有上层契约与控制实现；具体 crate 拆分由真实依赖图决定。遵循 [AGENTS.md](../../AGENTS.md) L1–L6：外部实现隔离在 L4，通过自有契约注入，L6 组装；不要仅为转发调用预建通用插件系统。
- 每窗口/呈现域仅一份权威执行轨道及一条帧时钟；上层保存语义身份、控制意图、会话和可观察元数据，而非逐帧复制 Rune 轨道。按应用主体、generation、Surface、节点与轨道绑定稳定 ID，卸载、热重载、命令序列缺失时清理旧状态，挂载不改变授权。
- 现有 Scene 事务提交动画命令；Host 在同一帧处理布局、采样、绘制和命中，反馈携带 revision/generation/frame ID。不能以每帧 JSON/Patch 或 JS 回调模拟复杂动画，也不能把测试的 CPU 采样冒充实际呈现。
- 优先复用 Rune 本身的布局与呈现能力；仅当公开 API 和真实测试证明现有路径不能满足契约时引入最小适配。上层的属性仲裁决定谁拥有属性/如何合成；底层负责实际轨道求解与可复用的混合，避免双重混合。
- 复用既有 DevTools、Evidence Store 与确定性时钟接口。内部快照允许映射；历史原始证据不覆盖。实现变更确实改变公开格式时，明确版本及消费者迁移，不维护永久双格式。

## 3. 初步源码依据和待验证边界

已审阅 [rune-motion 导出](https://github.com/anomalyco/rune/blob/dev/crates/rune-motion/src/lib.rs)、[AnimationStore](https://github.com/anomalyco/rune/blob/dev/crates/rune-motion/src/store.rs)、[属性](https://github.com/anomalyco/rune/blob/dev/crates/rune-motion/src/props.rs)、[值](https://github.com/anomalyco/rune/blob/dev/crates/rune-motion/src/value.rs)、[场景](https://github.com/anomalyco/rune/blob/dev/crates/rune-motion/src/scene.rs)、[手势](https://github.com/anomalyco/rune/blob/dev/crates/rune-motion/src/gesture.rs)、[编排](https://github.com/anomalyco/rune/blob/dev/crates/rune-motion/src/choreo.rs)、[外部嵌入属性](https://github.com/anomalyco/rune/blob/dev/crates/rune-embed/src/props.rs) 与 [独立呈现](https://github.com/anomalyco/rune/blob/dev/crates/rune-present/src/lib.rs)。这些是 dev 分支阅读入口，并非已冻结的实验版本。实验首先对齐 #172 候选提交 `dbc123fea7ed079d32b496bfdcfea5623bf8735a`，核对所需 API；若需变更须记录新完整 SHA、版本差异、许可证与依赖。rune-motion 当前包声明 publish=false，不假定有稳定 crates.io 发布或稳定 ABI；通过固定 Git revision 验证可构建性。

| 能力 | 计划 |
|---|---|
| Spring、Tween、Decay、Keyframes、延迟、循环、速度继承 | 首选 Rune 公开求解与轨道 API，校准时钟单位、参数、速度、完成阈值和中断语义 |
| 活跃轨道、连续数组、复用缓冲 | 使用 Rune AnimationStore，实测分配数、内存、时间和完成后休眠；零分配只在容量已满足等条件成立，不预判收益 |
| Presence、布局过渡、Matched Geometry、Choreography、Stagger | 优先复用 Rune Scene 与编排；Cavetto 保持会话和身份策略，避免两棵独立权威呈现树 |
| 多轨道优先级、叠加、取消、外部进度 | 核对 Rune Blend、控制与自定义属性接口是否能表达既有策略；无法无损映射则由最小控制适配补足 |
| 任意路径、透视、阴影、材质 | Rune 内置 Transform 为二维分解变换，Animatable 每值固定最多 16 个标量；自定义属性可表达部分值，不能据此宣称渲染器支持任意路径或 3D。分别验证属性求解、绘制与命中；需要额外图形能力时按公开合成接口实现最小扩展 |
| 嵌入与独立呈现 | rune-embed 的 NodeProps/PropsPatch 未呈现完整动画控制和变换属性；先验证 Rune 原生公开 API/组合入口能否接入，禁止依赖私有字段。rune-present 有 InlinePresenter/ThreadedPresenter，存在独立执行能力不等于所有动画默认走独立线程；实测阻塞期间帧与命中 |
| 调试 | ManualClock、MotionTrace、MotionEvent 与现有虚拟时钟/Graph/Trace/PresentationSnapshot/Evidence 对齐；保留独立预期规则和可重复输入轨迹 |

现有 Cavetto 代码中的 `MotionDomain::step_at_clock` 会遍历轨道并分配 ID/标量缓冲；`step_vector_spring` 返回新 Vec，`resolve_frame_channels` 重建属性提交。Rune 的活跃轨道及连续数组设计是值得验证的替换动机，而不是已经测得的性能优势。

## 4. 实施阶段（按门禁推进，不并行维护两套生产引擎）

| 阶段 | 问题与交付 | 退出条件 |
|---|---|---|
| M0 基线和 API 核对 | 锁定实际 Cavetto/Rune SHA、工具链、许可证与最小依赖；沿 Cargo metadata、docs catalog 与代码确认 Motion 消费者；复用 Lab Q05/动画相关证据，不重复已有实验；逐项标记已有、缺口、待验证 | 有可复现基线、API 映射表与阻塞列表；在实际 pin 上确认编译能力 |
| M1 核心替换实验 | Lab 中用 Rune Motion 公共 API 实现独立轨道实验，与现有实现及独立数学预期对照；覆盖 Spring/Tween/Decay/Keyframes、delay/repeat/reverse、pause/resume/cancel/seek、retarget、组合、多属性与时钟 | 轨道正确性、生命周期、速度连续性、静止后无无谓采样；输出原始数据和同条件性能 |
| M2 上层控制与 Rune Host 接通 | 在迁移实施分支中复用 Scene/MotionIR、身份、会话、仲裁与 DevTools；引入最小 L4 适配、使用真实 Rune Host 的布局、绘制和命中，覆盖上层语义与 H01–H20 | 关键真实场景可操作；无逐帧 JS、无同属性双重执行；未支持项显式报告并处理 |
| M3 六端和证据 | Windows/Linux/macOS/Android/iOS/Web 同一动画语义，分别记录实际路径；真实输入、帧证据、虚拟时钟回放、生命周期、环境变化、性能与资源；真机和模拟器分别记录 | H01–H20 每项有明确证据及适用平台，未验证不算通过；性能不得以平均值掩盖尾延迟 |
| M4 删除与收束 | 删除已被 Rune 完整替代的求解器、轨道运行时/重复混合器、旧路径及无用配置；保留仍属于 Cavetto 的控制、契约、用户数据和历史证据；同步规范、架构策略、目录、测试和消费者 | 干净检出、CI 与六端门禁，确认无双引擎、无上游私有补丁，无原有行为退化 |

如果 M1/M2 证明关键契约无法在公开 API 上满足，先定位是求解、属性表达、生命周期、输入或图形接口问题；能用现有公开原语补足则继续，否则报告缺口和维护代价，优先上游接口贡献或维持现行实现至问题解决，不因已有投入强行迁移。实验对照仅限 Lab/测试，不成为产品开关或长期双维护路径。

## 5. 需求验收：H01–H20（逐项，不以功能名称推定通过）

以下均为待验收，沿用 [Motion 现行硬场景](../specs/motion.md#3-架构硬场景校验矩阵h01h20)；实际用例以现有测试和产品目录为准。

| ID | 场景 | 最小可观察证据 |
|---|---|---|
| H01 | 无关组件共享元素 | 稳定共享 ID、起止真实几何、交接无跳变 |
| H02 | 跨页面共享元素 | 源/目标切换及卸载时仍正确呈现，焦点/输入归属正确 |
| H03 | Apple Music 式多元素展开 | 同步进度驱动容器与子轨，反向与中断连续 |
| H04 | iOS 侧滑返回 | 手指跟随、取消/提交、速度继承；系统保留边缘手势不被抢占 |
| H05 | Android 预测性返回 | 真实平台进度、取消/提交及系统所有权；模拟与真机分列 |
| H06 | Bottom Sheet 与嵌套滚动 | 拖拽/滚动仲裁、边界交接、释放轨迹、命中一致 |
| H07 | 列表重排/虚拟化 | 前后布局和增量呈现，复用节点不串轨 |
| H08 | 折叠顶栏与嵌套滚动 | 同步滚动进度、反向连续、滚动所有权 |
| H09 | 多指缩放旋转 | 真实多点轨迹、手势竞争和可见命中 |
| H10 | 飞行中改 Spring 目标 | 改目标瞬间位置/速度连续及终点正确 |
| H11 | 多轨道写同一属性 | 优先级、替换、叠加、冲突诊断与独立预期一致 |
| H12 | 路径/遮罩揭露 | 真实裁切像素、路径拓扑约束及裁切后命中 |
| H13 | 3D 卡片空间变换 | 透视/深度/变换前后命中；不得以二维缩放伪装 |
| H14 | 模糊和玻璃 | 区分内容模糊/背景模糊，真实合成像素和裁切 |
| H15 | 文本重排过渡 | 排版与呈现几何一致，真实文字和换行可见 |
| H16 | 过渡中窗口尺寸改变 | 重新锚定、位置/速度连续与输入一致 |
| H17 | 虚拟列表源卸载 | Proxy/资源生命周期及清理，回收后无残留 |
| H18 | 新过渡打断旧过渡 | Session 抢占/取消、速度/位置交接和回执 |
| H19 | 多控制器共同驱动 | 时间、手势与外部驱动的唯一所有权，确定性混合 |
| H20 | Reduce Motion | 动画降级但导航/业务终态及可访问性语义不变 |

同时验证跨 Surface 主体/generation 隔离、卸载、热重载、命令丢失、挂载权限不变化。每个用例记录：实际版本、平台、输入、独立预期、帧/轨道/命中数据、截图/录制、结果与失败原因。以实际绘制为准，物理呈现延迟缺独立测量时保留空值。允许合理数值误差，但阈值在实验前声明并由现有契约或独立参考支持；不能为通过而事后放宽。

### 性能与最终合入

- 同一设备、编译配置、工作负载、场景、动画曲线/初终状态和采样时间；报告活跃轨道规模 1/100/1000/10000 等可复现负载，包含大量已完成/静止轨道、连续 retarget、共享元素和手势。记录 CPU 采样、分配次数/字节、峰值与常驻内存、帧耗时 P50/P95/P99、输入到绘制、丢帧与空闲唤醒；区分求解与完整 Host。
- 真实六端按仓库 [DevTools 与 CI 手册](../specs/devtools-and-ci-runbook.md) 的门禁实施；不把 headless 或模拟器当真机证据，不把预期/文档当运行结果。
- 使用现有 `cargo test -p cavetto-motion`（若改名同步测试入口）、`npm run test:protocol`、`npm run test:ts`、Host 动画/回放用例、相应六端工作流；架构改动运行 `python3 tools/docs_catalog.py --generate`、`python3 tools/docs_catalog.py --check`、`python3 -m unittest discover -s tools/tests -v`，并核查 Cargo 依赖图、消费者和历史证据。
- 合入要求：完整需求与验收门禁满足、相同场景不发生未批准的行为/资源退化、通用执行层不再双维护；性能结论限定到实测数据。如关键能力存在缺口，不合入执行层替换。

## 6. 架构取舍

归属：Cavetto 拥有动画语义、系统控制、授权与证据；Rune 拥有通用动画执行和实际呈现。  
否决：将两个完整动画引擎串联；保留长期 GPUI/旧 Motion 回退；为实现高级特效而二开 Rune 或引入完整 3D 引擎。  
净变化：预期删除重复求解、轨道与帧混合实现，新增必要类型/身份/时钟映射；不增加双时钟、每帧状态同步、无依据的平台分支。净收益由 M0–M4 的功能和性能证据决定。
