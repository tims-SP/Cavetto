# Motion 引擎与 DevTools 动效规范

> **Status:** 现行架构与契约（精炼自原 87 KB `MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md`，对应 `CTR-MOTION-ARCH` / [`FTR-SCN-005`](../product/feature-catalog.md#ftr-scn-005) / [`FTR-DEV-006`](../product/feature-catalog.md#ftr-dev-006) / [`FTR-TST-006`](../product/feature-catalog.md#ftr-tst-006) / [`FTR-IFC-007`](../product/feature-catalog.md#ftr-ifc-007) / [`FTR-OBS-006`](../product/feature-catalog.md#ftr-obs-006)）。

## 系统位置与跨域耦合

- **分层归属**：`cavetto-motion`（L1 平台无关求解器、时钟、域与属性混合器）、`cavetto-scene-mutation`（L1 动效指令承载）、`cavetto-rune-host-renderer`（L4 Host 逐帧采样与呈现快照）、`packages/ui-kit/solid/motion.tsx`（L3 Solid 组件原语）、`cavetto-runtime`（L5 检查/时钟控制/评估）。
- **必须联检的邻居**：
  - 改属性通道或渲染变换 → 必须联检 [Scene & Host](scene-and-host.md) 与 [Rune 后端规范](rune-backend.md)（确保物理像素/合成与命中测试同帧对齐）。
  - 改时钟/采样/快照格式 → 必须联检 [Evidence、回放与测试](evidence-replay-and-testing.md)（虚拟时钟确定性与 [`MotionTrace`](../../crates/cavetto-motion/src/clock.rs::MotionClock::advance_us)/[`PresentationSnapshot`](../../crates/cavetto-motion/src/inspector.rs::PresentationSnapshot) 关联）。
  - 视觉令牌定义 → 见 [Design System Motion](../design-system/MOTION.md)。
- **核心代码符号**：[`MotionClock`](../../crates/cavetto-motion/src/clock.rs::MotionClock)、[`PresentationProxy`](../../crates/cavetto-motion/src/domain.rs::PresentationProxy)、[`MotionIdentity`](../../crates/cavetto-motion/src/graph.rs::MotionIdentity)、[`PropertyMixer`](../../crates/cavetto-motion/src/mixer.rs::PropertyMixer)、[`step_analytical_spring`](../../crates/cavetto-motion/src/solver.rs::step_analytical_spring)、[`MotionGraphView`](../../crates/cavetto-motion/src/inspector.rs::MotionGraphView)、[`MotionGroup`](../../packages/ui-kit/solid/motion.tsx#MotionGroup)、[`SharedElement`](../../packages/ui-kit/solid/motion.tsx#SharedElement)。

---

## 1. 三分离模型与所有权硬约束

1. **三棵分离的场景/数据边界**：应用框架声明 `MotionDescriptor` / `MotionIR`（语义意图），`cavetto-motion` 拥有运行时轨道状态（[`MotionSnapshot`](../../crates/cavetto-motion/src/inspector.rs::MotionSnapshot) / `MotionGraphView`），`cavetto-rune-host-renderer` 将求解结果（`PresentationSnapshot`）映射到实际绘制。绘制回调与系统呈现时间分别记录。**预期规则（[`MotionSpec`](../../crates/cavetto-motion/src/clock.rs::MotionClock::advance_us)）绝不能复用被测对象自身作为通过证明**。
2. **不每帧往返 JS**：实时动画由 Host 在渲染帧中直接驱动 [`MotionClock`](../../crates/cavetto-motion/src/clock.rs::MotionClock) 与求解器（解析弹簧/缓动/惯性衰减）逐帧采样；JS 只在声明、打断、手势接管或终态提交时参与。
3. **稳定身份**：动效目标使用[代次](runtime-and-core.md)安全的 `MotionIdentity`（含应用 `generation`、稳定公共 ID、源映射位置），禁止跨代次裸用内部数字 `node_id`。

---

## 2. 四条正交轴与核心模型

- **Control（控制）**：Timeline Controller、State Machine Controller（仅持有动效/交互状态，**不持有应用业务状态**）、Signal/Interactive Drivers（手势、滚动、平台进度如预测性返回）。关键帧只是数据轨道，不是第四种控制器。
- **Evaluation（求解）**：[`step_analytical_spring`](../../crates/cavetto-motion/src/solver.rs::step_analytical_spring)、[`step_inertial_decay`](../../crates/cavetto-motion/src/solver.rs::step_inertial_decay)、[`sample_easing`](../../crates/cavetto-motion/src/solver.rs::sample_easing)、布局快照 FLIP/lookahead 与路径/数值插值。
- **Target Binding（绑定）**：强类型属性通道（位置/尺寸/2D-3D 变换/不透明度/圆角/阴影/模糊/裁切），通过 `PresentationProxy` 支持组件卸载或虚拟列表回收时的共享元素交接。
- **Composition（合成）**：[`PropertyMixer`](../../crates/cavetto-motion/src/mixer.rs::PropertyMixer) 裁决多轨道同时写入同一属性（替换/叠加/中断速度继承），产生诊断与确定性结果。

---

## 3. 架构硬场景校验矩阵（H01–H20）

任何动效架构或接口演化不得退化成简单 Tween 模型，必须可覆盖 H01–H20（详细验证记录在 `cavetto-motion` 测试与 `FTR-SCN-005`）：

| 编号组 | 涵盖场景 | 必须守住的架构要求 |
|---|---|---|
| H01–H03 | 跨无关组件 / 跨页面切换共享元素、多元素协同展开 | 窗口级 [Motion](../../crates/cavetto-motion/src/domain.rs::PresentationProxy) Domain、Transition Session 生命周期、源/目标快照代理 |
| H04–H06 | iOS 边缘侧滑返回、Android 预测性返回、Bottom Sheet 拖拽嵌套 | 交互手势驱动器、OS 进度所有权边界、嵌套滚动速度交接与仲裁 |
| H07–H09 | 列表重排/虚拟化、折叠顶栏嵌套滚动、多指缩放旋转 | 布局前/后快照、增量消费与多点手势仲裁 |
| H10–H12 | 飞行中改变 Spring 目标、多动画同写关联属性、路径/遮罩揭露 | 中断速度连续性、[`PropertyMixer`](../../crates/cavetto-motion/src/mixer.rs::PropertyMixer) 类型化混合、形状裁切通道 |
| H13–H16 | 3D 卡片空间变换、模糊/玻璃材质、文本重排过渡、过渡中改窗口尺寸 | 透视深度与命中对齐、材质通道与渲染器契约、排版与呈现分离、环境重锚定 |
| H17–H20 | 虚拟列表源元素卸载、并发新过渡打断旧过渡、多控制器共驱、减弱动态效果 | Proxy 生命周期、Session 抢占交接、统一图混合、保留语义导航结果 |

### Rune 的实时共享过渡

[SharedElement](../../packages/ui-kit/solid/motion.tsx#SharedElement) 两端须在同一根 Scene、同一代次内同时可见，分别使用唯一公开 ID，并声明相同的非空 `sharedId`。发起 `live_proxy` 后保留两个端点直到过渡完成。源与目标互换时继续使用相同的 `sessionId`，以继承上次的位置与速度。

自动过渡按提交批次结束时的实际挂载关系配对。同一批内移动节点保留身份。源节点已卸载时，仅挂载相同 `sharedId` 的新节点不会触发过渡。缓存的 JSX 再次挂载时重新登记其声明，显式卸载或切换代次后旧声明失效。设置 `autoTransition={false}` 的端点只供显式发起的过渡使用。

[Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene::apply_mutations) 按登记节点的数值 ID 回收动效。同一批替换同名节点时，先逐出原节点的姿态、填充值与控制归属，再登记新节点。旧节点迟到的逐出、暂停或取消操作不会影响已移交的轨道。显式全局控制仍可按轨道 ID 操作。共享过渡仅引用两端，不能取得端点所有权。批次校验失败时，归属与事件日志一并回滚。

[MotionGroup](../../packages/ui-kit/solid/motion.tsx#MotionGroup) 由面板节点持有。节点同批移动保留组，改名和卸载只回收仍归该节点的组。另一个节点或全局命令已经接手同名组时，旧节点的清理不会影响新组。缓存面板重新挂载时恢复最新声明。无节点的显式全局注册保留到根场景退役或动效域重置。组回收事件由 Scene 生成，应用不能直接发送。

每次 `motion.snapshot` 按请求顺序列出共享会话，最新请求排在最前。同一个 `sharedId` 发起多次过渡时，`motion.evaluate` 的 `shared_transition` 断言检查当前保留的最新请求。检查指定的早期请求时，按 `snapshot.sessions[].session_id` 查找。绘制层顺序独立于快照。

检查器保留最近结束的 200 个共享会话和最近 200 条代理拒绝诊断，对应 `motion.trace` 默认读取窗口。按会话结束的处理顺序回收，同帧使用稳定的处理顺序。活动、等待捕获和正在收敛的过渡不占用历史额度。会话结束即释放两端布局快照。已完成过渡保留最后的边界数据供检查，已逐出过渡移除代理。清理过期的共享能力记录时保留仍有其他会话或属性轨道使用的键。原有追踪缓冲区独立记录事件与溢出数。

属性轨道在所属节点卸载后使用独立的同等额度。已完成的填充值立即移除，最近 200 个已取消或不支持的轨道可继续检查。保留期间再次取消同一轨道不重复发送事件，超过额度后按未知轨道处理。复用轨道 ID 时清除旧的回收位置。保留最近 200 条已卸载对象的轨道诊断，同一请求重复失败只保留最新一次。已挂载对象的轨道和诊断不受这两个上限影响。路径形状验证失败不会登记无效轨道及其能力。

- [MotionDomain](../../crates/cavetto-motion/src/domain.rs::MotionDomain) 负责时间、弹簧、边界与中断。Rune 在完成绘制后记录真实布局。[实时代理](../../crates/cavetto-rune-host-renderer/src/shared_proxy.rs) 用当前源子树重新布局绘制，源内容变化随帧可见。副本不接收指针、焦点或键盘事件，原 Scene 保留输入所有权。根场景和代次变化会清除旧代理。
- 代理不能复制其他挂载应用的内容。编辑器、滚动或虚拟列表、浮层、自定义绘制与原生表面不支持复制。同帧一个节点最多参与一次源内容复制。过渡中出现不受支持的内容、失去共享声明或端点冲突时，[拒绝该会话](../../crates/cavetto-motion/src/domain.rs::MotionDomain::reject_proxy)，留下 `MOTION_PROXY_UNSUPPORTED` 诊断和 `SessionEvicted` 轨迹。已有独立属性动画继续运行。未获布局的会话沿用一次捕获机会，超时或卸载后不会因迟到的帧恢复。
- `render stats` 中的 `render_path.drawn_live_proxies` 只计上一帧实际可见的代理层。时钟返回的 `presentation.proxies` 用于检查求解结果，验收还要比对绘制、像素和点击归属。CPU 与 GPU 仍遵循 [Rune 的渲染路径约束](rune-backend.md)。资源代理、快照代理和独占输入交接尚未支持。

---

## 4. DevTools 动效观测与评估

连续性评估逐次检查保留轨迹中的每个中断，不能用较早一次通过掩盖后续跳变。每次中断只使用同一轨道、同一通道且不跨越相邻中断的前后样本；轨道身份或边界样本缺失时报告证据不足，不判通过。

- **虚拟时钟（[`ClockMode`](../../crates/cavetto-motion/src/clock.rs::ClockMode)）**：测试/回放可显式切换确定性虚拟步进时钟，固定帧与 `PresentationSnapshot` 对齐后再截帧比对，不得靠随机 sleep 测动画。
- **可观测面**：通过 [`CavettoRuntime`](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime::new) 与 `cavetto-dev motion` 暴露 `MotionGraphView`、轨道生命周期事件（`MotionTrace`）与实时属性覆盖，但所有干预必须留痕且不绕过 Host 呈现边界。

`motion.compare` 按 `track_id` 对称比较轨道的完整状态，报告新增、移除及字段变化；快照的帧号和时钟元数据变化不算轨道差异。基线可使用含 `tracks` 的快照、含 `snapshot` 的宿主结果，或成功 RPC 回执的 `data`。CLI 的 `motion compare --file` 可直接消费 `motion snapshot` 保存的成功回执。失败回执、缺失或非法的轨道数组、空轨道身份与重复 ID 必须报错。当前宿主读取失败也必须报错，不能当成空快照并报告零差异。

选轨比较在三入口使用同一 `trackId`，同时限制基线和当前快照；省略时保留全量比较。成功选轨回执的顶层 `tracks` 是基线轨道，附带的完整 `snapshot` 不扩大选择范围。选中轨道真实消失时返回 `removed`，不能把其他轨道报告为新增。校验仍检查完整输入中的非法轨道和失败回执；比较保留 Controller/Owner 权限与有效租约要求。

- CLI：先保存 `cavetto-dev motion snapshot card-x` 的成功 JSON 回执，再用 `cavetto-dev motion compare card-x --file baseline.json`；全量比较省略两处 `card-x`。
- TS SDK：`client.motionSnapshot({ trackId: "card-x" })` 的原始成功回执可直接传给 `client.motionCompare(baseline, { trackId: "card-x" })`。Rust SDK 对应 `call("motion.snapshot", ...)` 与 `motion_compare(baseline, Some("card-x"))`。
- MCP：`tools/call` 的工具名为 `motion.compare`，`arguments` 包含原始成功回执 `baseline`、相同 `trackId` 及有效 `leaseEpoch`。失败以 `isError` 和 `structuredContent.error` 返回。CLI 的基准预读错误在发请求前返回；SDK/MCP 保留 Runtime 错误回执。失败当前快照或非法基准均不能作为零差异通过。

### 持续观察

`motion.watch` 是只读游标页，CLI、MCP、Rust/TS Test SDK 共用同一方法。可按 `trackId` 选择轨道，返回选中轨道状态、游标之后的新追踪事件、原追踪溢出统计及 `missedEvents`（全局序号窗口已不可读取的事件数）。重用返回的 `cursor` 后，相同事件不会重复；无事件的轨道移除也由完整轨道状态变化识别。当前状态和轨迹分别采样，不表示原子绘制帧。读取失败不能伪装成空轨道。

游标绑定运行时代次和选轨范围，包含十进制字符串 `sequence`，避免 JavaScript 丢失 u64 精度。换代、换选轨范围或序号重置必须重新取初始页。无游标时读取初始页；CLI `motion watch card-x --after '<cursor JSON>' --timeout-ms 30000` 等待下一次变化，超时返回 `WATCH_TIMEOUT` 和可续用游标。`limit` 为 1–4096，默认 200；截断窗口会明确报告缺失事件，不能声称追踪完整。该入口不改变时钟、源文件、轨道或授权。
