# Scene & Framework Host 契约规范

> **Status:** 现行契约（整合原 `FRAMEWORK_HOST_CONTRACT.md` 与 `GUI_CONTRACT_SPEC.md`），对应 `CTR-HOST-CONTRACT-0.1`、`CTR-GCP-0.1` 及 `schemas/gcp/0.1/`。

## 系统位置与跨域耦合

- **分层归属**：`cavetto-scene-mutation`（L1 协议与事务型 Scene 图）、`cavetto-rune-host-renderer`（L4 [Rune](rune-backend.md) 宿主渲染器）、`shared/scene.js` + `renderers/solid.ts`（L3 JS 侧适配器）。
- **必须联检的邻居**：
  - 改 `Mutation` / 节点属性 / [`HostEvent`](../../crates/cavetto-scene-mutation/src/contract.rs::HostEvent) → 必须联检 [Runtime & Core](runtime-and-core.md)（[`makeNode`](../../shared/scene.js#makeNode) / JS listener 生命周期）与 [Motion 规范](motion.md)（属性通道混合）。
  - 改几何投影、语义查询或快照格式 → 必须联检 [DevTools 控制面](dev-runtime-control-plane.md)（[`ObserveOptions`](../../crates/cavetto-runtime/src/lib.rs::ObserveOptions) / [`QueryCriteria`](../../crates/cavetto-runtime/src/lib.rs::QueryCriteria)）与 [`schemas/gcp/0.1/`](../../schemas/gcp/0.1/snapshot.schema.json)。
  - 改图层合成/2D 变换/模糊效果 → 必须联检 [Rune 后端规范](rune-backend.md)。
- **核心代码符号**：[`Mutation`](../../crates/cavetto-scene-mutation/src/lib.rs::Mutation)、[`Scene`](../../crates/cavetto-scene-mutation/src/lib.rs::Scene)、[`NodeCategory`](../../crates/cavetto-scene-mutation/src/contract.rs::NodeCategory)、[`InteractionState`](../../crates/cavetto-scene-mutation/src/contract.rs::InteractionState)、[`EventPhase`](../../crates/cavetto-scene-mutation/src/contract.rs::EventPhase)、[`RuneView`](../../crates/cavetto-rune-host-renderer/src/lib.rs::RuneView)、[`UiHostState`](../../crates/cavetto-scene-mutation/src/ui_backend.rs::UiHostState)、[`frame_drawn`](../../crates/cavetto-rune-host-renderer/src/lib.rs::frame_drawn)、[`element.schema.json`](../../schemas/gcp/0.1/element.schema.json#/$defs/bounds)、[`event.schema.json`](../../schemas/gcp/0.1/event.schema.json#/properties/type)、[`snapshot.schema.json`](../../schemas/gcp/0.1/snapshot.schema.json#/properties/revision)。

---

## 1. Scene 与事务提交契约

- **非浏览器 DOM**：Scene 是 Cavetto 自有保留式（Retained）UI 模型，不承诺完整 HTML/CSS 级联或浏览器默认样式；未知元素或属性必须生成结构化诊断，**禁止静默近似降级**。
- **原子提交与 Revision**：[`apply_batch`](../../crates/cavetto-scene-mutation/src/lib.rs::Scene::apply_batch) 整体成功才递增单调 `revision` 并唤醒窗口重绘（单帧合批）；任意解码或结构错误回退至上一已提交 `revision`（注意：JS 侧副作用不自动回滚）。Rune 读取已提交的不可变场景快照。不得在布局或绘制回调中直接调用应用 JS 监听器。
- **Web 外壳切换**由宿主工作区协调器发起。应用 VM 只提交本地 Mutation 数组。仅在已有工作区内，协调器可对分组包设置 `replaceShell: true`，要求 [`WebSurfaces::commit`](../../crates/cavetto-scene-mutation/src/surface.rs::WebSurfaces::commit) 在空的外壳根上依次应用新 VM 的初始化与状态批次。Provider 私有场景、命名空间与工作区代次保持不变。候选根、各 Provider 更新与所有插槽挂载须一起通过校验，成功后只递增一次可见 revision。失败时仍使用原有根、输入目标与私有场景。
- **Web 工作区管理页**仅发布 Shell。仅当分组包显式包含 `shellOnly: true`、`active: 0` 和 `mounts: []` 时，允许不挂载应用。Provider 保留私有场景和命名空间，隐藏节点退出查询和输入路由。回到首页后再按新挂载关系恢复输入。其他空挂载、无效的替换根和过期输入仍须拒绝。
- **外壳和应用的状态归属**由 Scene 生产者身份决定。外壳替换后，新根从自己的首条 Motion 命令开始，清除旧根的动画填充、输入、焦点、指针捕获和命中几何。仍在挂载的同一生产者保持自己的进度。重复使用数字节点或插槽编号不能继承其他生产者的状态。宿主按同一工作区代次的可见 revision 丢弃迟到的旧快照。
- **缓存界面的重新挂载**以[场景树](../../shared/scene.js)的根为准。离开树的节点在这一批提交后释放，不能再接收输入。Solid 保留的 JSX 可在隐藏期间继续修改。重新挂载时先发布子树的当前文本、属性和有效监听器，再连接到已有父节点。同一批内移动的节点仅发送移除和插入。引用节点的 Motion 命令等待该节点在本批创建，未挂载的节点不能在下一批补发旧动作。调试构建的[组件归属](../../renderers/solid.ts)按当前树生成，保留缓存组件最初的源码位置。Solid 的 Show、For、Repeat、Match 和 Context 提供者延后读取子项时，保留调用者链。即使外层 Show 仍在读取，动画节点也能追溯至[声明 MotionGroup 的位置](../../apps/uikit-showcase/App.tsx::UIKitShowcaseApp)。从该位置反查时只返回当前挂载的节点。展开菜单后能从选项回到应用中声明 Select 的位置，收起后已卸载的选项不再出现在结果里。[SDK 打包](../../tools/package-sdk.mjs)和最终应用的 release 模块均移除这些调试记录与读取入口。
- **浮层锚点**使用 [当前应用内的引用](../../crates/cavetto-scene-mutation/src/surface.rs)。`anchorRef` 接受本地数字节点号或唯一的公开 ID。请求节点和锚点都须仍在同一个根挂载。相同公开 ID 可以在不同应用中复用。未挂载、在同一根中重名、指向自身或由应用拼接跨根数字的引用均无效，不用于定位和焦点恢复。
- **宿主保留前缀** `@surface/` 用于合成场景中的私有 Motion 元素和轨道。应用和外壳提交的 `id`、`testId`、`testid`、`sharedId`、Motion 身份及轨道和组引用不得以此开头，包括状态机中的引用。违反约束时整个批次失败，原场景仍然有效。文本、标签和标识中间出现该字符串不受影响。调试器可读取合成后的私有名称，应用在自己的场景中继续使用本地名称。
- **节点类别（[`NodeCategory`](../../crates/cavetto-scene-mutation/src/contract.rs::NodeCategory)）**：Container (`panel/div/section/container`)、Text (`label/text/span/p`)、Button、Input、Textarea、Checkbox、Switch、Image (`image/img`)、List、Row、Column、Scroll、Divider (`divider/hr`)、Spacer、Fragment、Comment。
- **身份优先级**：对外/测试选择器优先使用显式 `id`，其次 `testId`；内部数字 `node_id` 仅在单根/单[代次](runtime-and-core.md)内有效，**禁止作为跨代次持久标识**。多根场景必须按活体根（[`MountId`](../../crates/cavetto-core/src/presentation.rs::MountId) / `Root`）限定节点路由与焦点捕获，卸载根时立即使旧目标失效。

---

## 2. 属性、控制流与事件契约

- **标题和实时区域**沿用 Scene 的显式角色。[Rune 渲染器](../../crates/cavetto-rune-host-renderer/src/input.rs::accessible)将 `heading`、`paragraph`、`status` 和 `alert` 分别投射为标题、段落、礼貌播报和即时警报。只有 `role="heading"` 接受可选的 [`aria-level`](../../crates/cavetto-scene-mutation/src/contract.rs::parse_heading_level)，其值为 1 至 6 的 JSON 整数。无效值产生诊断并保留 Rune 的默认层级。层级与字号独立。这些属性不会增加焦点、点击监听器或系统权限。

- **结构和分组**按显式角色映射 `banner`、`region`、`form`、`group`、`toolbar`、`menubar` 和 `tree`。树中的 `treeitem` 使用现有按钮及其选择、展开状态。静态表格由 `table`、`row`、`columnheader` 和 `cell` 表达。普通布局行不自动变成表格行，静态表格也不启用交互网格的焦点导航。

- **表格行列**按[显式角色和属性](../../crates/cavetto-scene-mutation/src/contract.rs::parse_table_attribute)描述整张表。`table` 和 `grid` 可用 `aria-rowcount`、`aria-colcount` 声明行列总数，最小为 0。`row`、`cell`、`gridcell` 和 `columnheader` 可用 `aria-rowindex`、`aria-colindex` 声明从 1 开始的逻辑位置。四项均为 JSON 整数，Linux 和 Web 统一采用 AT-SPI 表格接口的上限 2147483647。角色不符、类型错误或越界时，宿主诊断并忽略该项。只有显式设置 `role="rowgroup"` 的 `virtual_list` 映射为行组。宿主不从已挂载的行推算总数。表头占第一行时，首条数据的行号为 2，滚动后仍按整表顺序编号。行列属性不改变网格导航或按钮事件。

- **只读进度条**在 `panel` 等容器上声明 `role="progressbar"`，并通过 `name` 或 `label` 提供非空白的可读名称。[可选的 `value`](../../crates/cavetto-scene-mutation/src/contract.rs::parse_progress_value) 是 0 至 100 的有限 JSON 数字，允许小数。缺值表示进度未知。越界或类型错误会产生诊断，宿主不报告具体进度。进度条不接收滑块的步进或赋值动作。

- **上下文操作**。带直接 contextmenu 监听器的可用 button 使用 [Rune 的次键手势](../../crates/cavetto-rune-host-renderer/src/input.rs::context_action)。完成后沿当前根的正常派发链发送 contextmenu，point 是窗口逻辑坐标。键盘请求可使用焦点元素的边缘坐标。菜单应使用同根 anchorRef 定位并恢复焦点。事件不授予系统权限。编辑器、独立选区、内嵌可聚焦控件或跨应用的子树保留平台原有路径。见[交互规范](../design-system/INTERACTION_MODEL.md)。

- **数值滑块**使用没有子节点的 `row` 作为轨道，设置 `role="slider"`、`min`、`max`、`step` 和 `value`。四个数值均须为有限 JSON 数字，范围宽度须为正且有限，当前值须在闭区间内，步进须为正且在两个端点可表示。无效配置产生诊断并拒绝操作。轨道的 `change` 监听器接收数值型 `event.value`。按压和拖动只改变本地预览，取消不提交。释放、键盘步进或辅助功能调整完成后，宿主向当前应用提交变化，应用回写新的受控值。名为 `slider` 的角色不赋予应用任何系统权限。参见[属性校验](../../crates/cavetto-scene-mutation/src/contract.rs::parse_slider_props)和[Rune 轨道](../../crates/cavetto-rune-host-renderer/src/input/slider.rs)。

- **捕获拖动**。有效节点以 `data-drag-axis="horizontal"` 或 `"vertical"` 配合直接 `drag` 监听器声明触摸轴竞争，Rune 负责实际捕获和焦点行为。现有 HostEvent 的 `pointer_capture` 为 true，`value` 包含同一次捕获共用的 `gesture` 和 `phase`（`start`、`move`、`end`、`cancel`）。有效采样附带从按下位置累计的 `delta`、释放速度采样 `velocity` 和捕获范围 `size`，均为两个逻辑坐标分量，速度以逻辑像素每秒计。无效几何只结束捕获。相同捕获的连续 `move` 可合并，终止阶段不得替换。原生输入仅在生产者、挂载、目标和监听路径仍有效时可跟进新 Scene 修订，CLI 与回放沿原有精确修订校验。组件自行决定距离、速度阈值、预览与选中状态。

- **开发态 JSX 定位**沿用[调试器的组件归属](dev-runtime-control-plane.md)。[应用编译器](../../tools/app-build.mjs::componentLocations)保留原生 JSX 开始标签的行与列。[Solid 适配器](../../renderers/solid.ts::createComponent)优先保留创建控件的组件。只有缺少组件归属、编译器记录了确切位置且调用栈可用的元素才使用标签自身的位置。ID 动态生成或被其他应用复用时，仍按当前挂载的节点对象查找。卸载时不返回该节点，重新挂载后使用原有来源。手动创建的元素和匿名文字不据邻近行推测位置。发布构建省略这条路径。见[源码回归](../../tools/tests/test_sdk_build.mjs)。

- **内插文本**。同一宿主表面内，标签或按钮中的直接匿名文字由[场景](../../crates/cavetto-scene-mutation/src/text.rs)拼接成一段。注释不显示，单独的空格和换行保留。部分文字更新仍由整个标签测量和换行。源码定位、可访问名称和真实边界归属于标签，检查器可以读取匿名片段的数据，但不为未单独排版的片段编造边界。带属性、监听器或显式元素的子树保留各自节点。
- **静态文本复制**。label、text、span、p 和 paragraph 允许布尔属性 selectable，默认关闭。设为 true 时允许选择整段普通文字中的一部分并复制，不增加 Tab 停留点，也不授予应用读取剪贴板的权限。包含独立子节点的父容器不能合并选择。控件和非布尔参数由[适配器](../../renderers/solid.ts)拒绝。直接提交给宿主的错误类型由[契约](../../crates/cavetto-scene-mutation/src/contract.rs)报告 invalid_property_type，不支持的元素报告 unsupported_property，仍绘制原有内容。Input 和 Textarea 的选择与复制跟随编辑器策略。
- **类型化属性投影**：布局（flex/direction/gap/padding/align/justify/overflow/clip，逻辑像素显式解析）、视觉（background/color/border/radius/opacity/fontSize/fontWeight/textAlign/lineHeight/fit）、语义（`role/name/label/disabled/hidden/selected/checked/expanded/value`）。详细枚举与坐标模型以 [`contract.rs`](../../crates/cavetto-scene-mutation/src/contract.rs) 与 [`element.schema.json`](../../schemas/gcp/0.1/element.schema.json) 为准。
- [颜色解析](../../crates/cavetto-scene-mutation/src/contract.rs::parse_color) 支持 3、4、6、8 位 ASCII 十六进制颜色以及有限数值的 `rgb` 和 `rgba`。短写展开每个数字，透明度位于末尾。超出范围的有限通道会截到合法范围。无效的 `background`、`color` 或 `borderColor` 产生字段诊断，同一节点的其他有效属性仍正常显示。
- **单向受控值流**：状态变更走 `框架 → Mutation 批次 → Scene → Host Renderer`；用户输入走 `Rune 命中测试 → HostEvent → JS 事件回调 → 框架状态 → 新 Mutation 批次`。**禁止把直接篡改 Scene 节点值当作真实用户输入**。
- **监听器注册**以节点、事件类型和函数对象的身份区分。[注册](../../shared/scene.js#setListener)和[替换](../../shared/scene.js#swapListener)均不写入回调对象，允许冻结函数。同一函数可以独立绑定到不同控件。重复注册只派发一次。宿主只接收该节点第一次启用和最后一次停用的变化。
- **监听目标与冒泡**通过 [`build_dispatch_chain`](../../crates/cavetto-scene-mutation/src/ui_backend.rs::build_dispatch_chain) 构造。`target_node_id` 与 `public_id` 标识当前监听节点。冒泡时可选字段 `origin_node_id` 标识原始节点。原始节点可以没有直接监听器。[事件入口](../../shared/scene.js#dispatchHostEvent) 将原始节点传给 `target`，将监听节点传给 `currentTarget`。目标、祖先和监听器必须仍在同一挂载根的有效路径上。跨 Surface、过期、已禁用、隐藏和解绑的调用均不得触发回调。旧数据省略原始节点时，可沿用同一派发链中已解析的直接目标，缺失时只知道监听节点。
- **授权边界**由宿主验证。冒泡来源仅用于事件委托。受控桌面操作和文件选择要求宿主在当前工作区核对直接目标、事件类型和实际按钮。冒泡、应用消息或调试器提供的字符串均不能替代用户授权。
- **逻辑调用**经桌面和 Web 共用的 [`resolve`](../../crates/cavetto-dev-host/src/framework_events.rs::resolve) 查找唯一目标并构造 `framework.invoke` 派发链。缺少有效监听器时返回明确错误。此路径不验证屏幕命中，不能充当真实窗口输入的验收证据。
- **文本事件序号**由宿主分配。调试接口仅对文本目标用 [`next_input_epoch`](../../crates/cavetto-scene-mutation/src/ui_backend.rs::next_input_epoch) 递增序号。真实编辑队列可在完整链上携带源字段的序号，以便复核排队期间的绑定。只有直接输入目标能向自身的受控值回写确认。
- **Web 编辑期间的取点**。本地文本事件通过原画面校验并交给应用后，[页面快照](../../crates/cavetto-rune-web-host/src/page.rs::cavetto_web_snapshot) 的 `editPending` 为 true。同代编辑仍在处理时，GCP 节点不提供操作坐标，`boundsByNode`、`collapsedBounds` 和 `scrollViewports` 暂为空。观察者仍可读取实际修订号、帧号、焦点和媒体位置。当前请求完成或取消后，还须等到对应修订实际绘制，才能重新取点。此前已取得的坐标和普通点击仍受原画面约束，禁止自动重放。
- **Web 预览的文字自动化**通过 [`checked_editor`](../../crates/cavetto-dev-host/src/bin/cavetto-web-bridge.rs::checked_editor) 校验已绘制的可写受控字段。`act note-input --action type --value "CLI 笔记"` 在该字段取得 Rune 焦点后，发送只携带内存文本的 [粘贴事件](../../platforms/web/cavetto-web-runtime.js::insertEditorText)，不读取或写入系统剪贴板。省略目标时必须已有焦点，纯坐标请求须先点击聚焦。单次上限为 64 KiB UTF-8。字段禁用、只读、输入法组合未结束或场景已更新时拒绝操作。自动化回执和真实键盘输入在 [Web 项目验收](../../tools/e2e/run-web-project.py) 中分开检查。
- **Web 预览的滚动回执**按 Rune 的逻辑坐标解释增量。向下翻阅可用 `act showcase-scroll-body --action scroll --anchor left --value=-195`。浏览器将画布内的目标点换算为客户区坐标，随反号的 DOM 像素增量派发单个 `WheelEvent`。Rune 按该事件的坐标命中视口，指针锁定时沿用锁定位置。滚动命令不合成指针移动，避免改变悬停状态或干扰拖动。宿主按[真实绘制的视口](../../crates/cavetto-rune-host-renderer/src/lib.rs::frame_drawn_with_viewports)校验滚动前后的代次、节点、公开 ID 和偏移方向。只有[同一视口确实移动](../../platforms/web/cavetto-web-runtime.js::confirmWheel)后才报告成功。滚动可以没有应用监听器。触及边缘无法继续时返回不可操作，旧宿主无法提供测量时提示重新构建。[浏览器实测](../../tools/e2e/run-web-rendering.py)分别使用真实滚轮、按 ID 操作、坐标操作和边缘请求。
- **监听器与闭包边界**：JS 侧持有回调闭包，Rust 不序列化或持有 JS 函数指针。反桥通过明确定义的 JS 入口按 `node_id` + `generation` 派发，派发前校验监听器是否仍有效。

---

## 3. 几何投影、语义查询与 GCP 边界

- **布局宽高比**。元素的 `aspectRatio` 是宽除以高，解析后必须是有限正数。显式指定两边时以指定值为准，一边自动时由 Rune 的公开布局接口推导并受最小和最大尺寸约束。省略或传入无效值时取消比例。布局、命中、裁剪以及 Web 媒体槽复用同一几何结果。画面自身按源比例适配，不能被槽位拉伸。
- **内嵌媒体绑定**。应用只声明 `media_surface` 的布局和同名 `id`、`surfaceId`。受信宿主先校验主体、资源权限和当前挂载，再在每次场景发布时调用 [`UiHostState::bind_media`](../../crates/cavetto-scene-mutation/src/ui_backend/media.rs::UiHostState::bind_media)。当前每个宿主状态最多绑定一个显示槽。首次绑定确定代次、应用生产者、挂载命名空间和槽名，未合成的独立应用使用命名空间零。槽名在所属根内必须唯一。同名的其他应用、旧代和只含 Scene 的离屏渲染均不能取得帧。换源、重新开播或换代需新建流，停播或撤权时立即解除绑定并停止生产。
- **原生进度与单击**。工作区轮询更新进度时，画面可能还停在前一版。只有原生窗口刚绘制、同一代的单个暂停、快进或后退按钮，在画面绑定未换、时钟或字幕更新且只相差一次发布时，才允许把原点击送给同一目标一次。仍检查原命中或焦点、上下文和监听器，禁止转移用户手势授权。稳态播放行必须紧邻进度和字幕区并位于其上方。变长字幕只能在该区内更新。输入记录沿用事件标识和实际分发的修订。CLI、RPC、冒泡、跨应用、非稳态控制和多次发布仍走原有过期保护。
- **原生媒体撤权**。宿主持有 [`UiMediaStream::revoke_on_drop`](../../crates/cavetto-scene-mutation/src/ui_backend/media.rs::UiMediaStream::revoke_on_drop) 返回的守卫，生命周期与本次媒体授权相同。释放守卫会同步清空最后一帧、停用当前显示槽，并拒绝旧生产者、延迟订阅和再次绑定。显示适配器收到退役通知后须丢弃已在途的帧。撤权后重新播放须重新审查权限并创建新流。此守卫仅控制画面，宿主还须同步发出解码、音频的取消请求。回归入口见[媒体绑定测试](../../crates/cavetto-scene-mutation/src/ui_backend/media/tests.rs)。
- **视频画面**。[`UiMediaStream`](../../crates/cavetto-scene-mutation/src/ui_backend/media.rs::UiMediaStream) 只保留最新完整帧。输入为自上而下紧密排列的直通 alpha、sRGB RGBA8，每边 1–8192 像素，总像素不超过 3840 × 2160。拒绝的帧保留上一幅有效画面。使用 [Rune 媒体适配器](../../crates/cavetto-rune-host-renderer/src/media.rs) 的窗口通过 `Pixels::set_shared` 直接更新纹理，按完整布局等比居中，随后服从祖先裁剪。日常界面刷新复用纹理，解除绑定或释放最后一个生产者时清空画面。帧不随 Mutation、Scene 或状态查询传输。真实窗口截图仍可包含可见画面。成功接收一帧只说明输入有效，解码、窗口绘制、显示和声音各自验收。

- **Web 媒体平面**。宿主的 [`cavetto_web_snapshot`](../../crates/cavetto-rune-web-host/src/page.rs::cavetto_web_snapshot) 在 `mediaSlots` 中给出当前已绘制的 `media_surface`。每个已挂载应用只允许一个可见槽，`surfaceId` 必须与应用内唯一的公共 ID 一致。宿主按 Surface 编号和绘制代次复核归属。[`media_slots`](../../crates/cavetto-rune-web-host/src/lib.rs::media_slots) 同时给出完整逻辑矩形 `bounds` 和实际可见矩形 `clip`，滚动时只裁剪可见区域。帧代次过期、槽位有歧义或 Rune 弹层可见时隐藏媒体。此投影不授予文件访问权限，也不包含源文件、帧数据或音频。

- **真实布局观测**：几何边界采用窗口内容区逻辑坐标（附 `scale_factor`、`window_dimensions`、`scene_revision`、`frame_id` 及可见/裁剪状态）。共享的 [`frame_drawn`](../../crates/cavetto-rune-host-renderer/src/lib.rs::frame_drawn) 从 Rune 已绘制的元素读取裁剪后可见区域。布局之外、退出中、虚拟占位和无可见面积的节点没有可点击边界。Web 预览的工具栏位于内容窗口顶部，其高度由 Rune 布局预留，调试工具直接使用窗口坐标。
- **绘制回执**由 Rune 的帧回调产生。一次成功的 Scene 提交、一次查询或一次 requestAnimationFrame 回调都不能单独证明已绘制。宿主同时记录绘制时的代次、Scene 和可见边界。当前快照尚未被绘制时，Web 的 [`cavetto_web_snapshot`](../../crates/cavetto-rune-web-host/src/page.rs::cavetto_web_snapshot) 不套用旧场景的坐标或焦点。省略参数可读取完整 GCP 和 Scene 树，传入 `false` 只取当前帧元数据、几何、焦点和 Motion，避免轮询重复序列化应用内容。首帧计时仅采纳有可见内容的应用帧。该回执不证明系统合成器已呈现该帧。
- **Revision 过期保护**：在 `revision N` 解析的定位器不得盲目复用于 `N+1`；过期或歧义查询（多节点命中）必须显式报错，不得静默挑第一个。
- **连续文本输入**。原生窗口与 Web Preview 在投递真实输入时一并保留绘制该字段的 Scene。若排队期间前一次按键已经提交，只有 [`Scene::accept_local_edit`](../../crates/cavetto-scene-mutation/src/edit.rs::Scene::accept_local_edit) 确认同一生产者、字段、输入绑定、完整冒泡链和更新的输入序号后，才可将后一次编辑交给当前 revision。CLI 定位、录制回放、点击、重挂及重载均不享有这一例外。
- **与 [Dev Runtime](dev-runtime-control-plane.md) 的边界（`CTR-GCP-0.1`）**：DevTools 通过 [`HostDriver`](../../crates/cavetto-runtime/src/protocol.rs::HostDriver) 观测真实 Rune 渲染快照与真实窗口输入结果，区分「已分发（dispatched）」「已提交（committed）」与「已绘制（rendered）」，不建立平行影子渲染树。
