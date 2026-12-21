# Cavetto Interaction Model & Minimal Focus Contract (P2)

以[设计原则 §6](./PHILOSOPHY.md#6-unified-identity-adaptive-presentation)为准。[#169](https://github.com/tims-SP/Cavetto/issues/169) 的组件行为和平台差异沿用本页。下文的“必须”是 Cavetto 的验收要求，“惯例”用于选择默认行为，“可选”表示可按设备能力增强。实现与验证范围见最后两节。

## 1. Core Focus & Keyboard Semantics

- Button、Checkbox、Switch、Input 和 Textarea 默认可聚焦。普通容器按需显式声明 focusable。disabled 阻止聚焦、激活和编辑，readOnly 允许选区、复制和焦点。loading 按钮同时暴露 busy 和 disabled。只有已经聚焦的同一挂载按钮进入 loading 时，Rune 保留原焦点，同时将控件标为不可用。按空格、回车、菜单键或再次点击均不会重复触发。Tab 可移走焦点，焦点已转移、弹层接管、监听器重绑、组件移除或应用代次变化时不自动返回。
- Tab 正向、Shift+Tab 逆向遍历当前作用域。负 tabIndex 排除顺序访问，保留显式定位。默认以界面顺序为准。避免正 tabIndex 打乱阅读次序。键盘焦点可见，选中项、悬停项和焦点可以不同。
- 模态层打开时记住触发点。初始焦点优先放在唯一的、已启用且设置 autoFocus 的后代，通常选择取消或首个可编辑控件。未指定时由宿主选取可聚焦项。普通页面上的 autoFocus 不应抢焦点。
- Tab 在最上层模态范围内循环。背景不能收到激活事件。Esc 和外部点击分别按 dismissOnEscape 和 dismissOnOutside 发出 dismiss，由应用更新 open。禁止两种退出方式时，必须提供可达的关闭控件。
- 非模态 Tooltip 与 Popover 默认保留 6 和 12 个逻辑像素的内容内边距，不改变宿主锚点间距。由可点击的 anchorRef 控制时，主键再次点中触发器只交给它的 click 回调。应用在该回调中切换 open，宿主不会先发一次外部 dismiss。同位置覆盖的其他浮层、其他应用的同名按钮和锚点旁的空白仍按实际命中判断。
- 关闭后若原触发点仍可用，应恢复到触发点。菜单可用 anchorRef 指定返回目标。目标已移除时应选取下一逻辑步骤，不能恢复到其他应用或代次的同名节点。
- 按钮 Enter 激活，Space 按下后松开激活。失焦或取消未完成的按压不能提交。Checkbox、Switch 一次激活仅发一次变更，值由应用确认。

## 2. Reserved Extensible Attributes (Directional / TV Pre-Allocation)

[Scene 契约](../../crates/cavetto-scene-mutation/src/contract.rs)用 FocusProps 解析 focusable、autoFocus / auto_focus、tabIndex / tab_index、focusScope / focus_scope 和 restoreFocus / restore_focus。自动焦点只接受布尔值。通用 focusScope 的解析不等于每个容器都建立独立模态范围。

按[电视平台计划](../rfcs/TV_PLATFORM_SUPPORT_PLAN.md)保留 focusUp、focusDown、focusLeft、focusRight 四个公开 ID。菜单内部方向键使用现有的组件导航，电视遥控器几何寻焦仍未启用。

## 3. Platform & Accessibility Boundary

[UI Kit](../ui-kit/README.md) 的[组件](../../packages/ui-kit/solid/)提交角色、名称、描述、受控值、禁用状态和回调。[Scene](../specs/scene-and-host.md) 负责解析事件和弹层策略。[Rune 输入适配](../../crates/cavetto-rune-host-renderer/src/input.rs)将其交给真实控件。每个动作只对当前[代次](../../crates/cavetto-core/src/lib.rs)、应用和控件有效。存储、文件、网络等请求仍须经过能力网关。失败时保留用户草稿，显示可理解的原因与恢复途径。

键盘焦点环默认使用深色主题 #829D89 或浅色主题 #4E6B56。不能只用颜色表达开关、错误或选择。可见标题和可访问名称应匹配，图标按钮须给出用途。不要用悬停提示替代名称。输入法、系统剪贴板和辅助技术各有独立边界。键盘焦点和辅助技术焦点须分别测量。仅有角色、焦点环或自动化树不能证明读屏器可用。

## 4. Component Behavior Specification

| 组件 | 必须可观察的行为 | 惯例和可选增强 | 依据 |
| --- | --- | --- | --- |
| Radio Group / Tabs | Tab 只进入组中一个选项，优先已选项。方向键移动焦点并选择，跳过禁用项，下一次 Tab 离开组。点击已选项不重复提交。切换回来时保留缓存面板的值，恢复监听器，隐藏面板不接收输入。 | 自动激活适用于可以立即显示的内容。加载远程数据的应用应把耗时操作放到另一个明确入口。 | [单选组](https://www.w3.org/WAI/ARIA/apg/patterns/radio/)、[选项卡](https://www.w3.org/WAI/ARIA/apg/patterns/tabs/) |
| Select | 打开列表时定位当前选项。上下键移动焦点，确认前不修改选中值。Enter 提交，Esc 取消并返回触发器。无可选项时触发器停用。 | 选中状态除颜色外还需提供文字或图形标记。 | [选项列表](https://www.w3.org/WAI/ARIA/apg/patterns/listbox/) |
| Slider | 左、下键减小，右、上键增大。Home 和 End 到达两端。拖动时预览，释放后提交一次数值。Esc 取消拖动，禁用状态不提交。 | 按最小值和步长对齐。尾段不足一步时保留最大值，按减小键返回最后一个刻度。提供可点击的增减按钮和可读数值。 | [滑块](https://www.w3.org/WAI/ARIA/apg/patterns/slider/)、[数值契约](../specs/scene-and-host.md) |
| Calendar / DatePicker | 选中日期与显示月份独立。翻页、方向键、Esc 和取消不得写入日期。焦点在同月更新选择后保留。禁用项不得接收键盘或点击提交。 | [日历](../../packages/ui-kit/solid/calendar.tsx)采用 6 行 7 列月视图。周起点由 locale 或 weekStartsOn 指定。关闭选择器后恢复触发按钮焦点。 | [Date Picker Dialog](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/examples/datepicker-dialog/)、[Grid](https://www.w3.org/WAI/ARIA/apg/patterns/grid/) |
| Pagination / Carousel | 边界方向、空集合、禁用或只读状态不触发回调。每次成功激活只前进或后退一项。受控值由应用提交，切换后旧内容不能响应输入。 | [分页和轮播](../../packages/ui-kit/solid/navigation.tsx)分别从 1、0 开始。提供可聚焦的上一步、下一步按钮，停留在当前项，禁止默认自动播放。 | [Carousel](https://www.w3.org/WAI/ARIA/apg/patterns/carousel/)、[双端摘录用例](../../tools/e2e/run-project-excerpts.py) |
| Button / Link | 指针按下进入按压态，移出取消候选激活，释放命中才提交一次。取消、失焦、禁用和加载中不能误提交。链接应使用导航语义和 Enter，不能把 Space 滚动改成链接激活。 | 鼠标可显示悬停与合适光标，链接宜用手形。长任务提供文字进度。触觉、波纹按设备选择。 | [按钮](https://www.w3.org/WAI/ARIA/apg/patterns/button/)、[指针取消](https://www.w3.org/WAI/WCAG22/Understanding/pointer-cancellation.html)、[React Aria press](https://react-aria.adobe.com/usePress)、[Carbon](https://www.carbondesignsystem.com/building-blocks/core/components/button/guidelines) |
| Checkbox / Switch | 整个标签可操作。一次切换提交一次 checked。键盘和指针结果一致。焦点移动不改变值。 | 标记形状或旋钮位置表达状态，减弱动画时仍可辨认。 | [APG 键盘模型](https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/)、[Apple 按钮](https://developer.apple.com/design/human-interface-guidelines/buttons) |
| Drawer / Sheet | 提供可点击的开关和关闭路径。模态时阻止背景交互。不能抢系统返回手势。若支持拖拽，取消时回到原位，反向拖拽不应误提交。 | 平台允许时才启用边缘跟随。按距离与释放速度决定吸附，减弱动画时直接给出终态。 | [Android 抽屉](https://developer.android.com/develop/ui/compose/components/drawer)、[手势导航](https://developer.android.com/develop/ui/views/touch-and-input/gestures/gesturenav) |
| Scroll View | 内容和手势方向一致，嵌套到边界后仅把剩余位移交给允许滚动的祖先。滚动中不误点子控件。重进列表应恢复有效位置，尺寸变化后位置不得越界。 | 保留触控板细粒度增量。滚动条显隐、惯性、越界反馈优先服从平台偏好。 | [Apple 滚动视图](https://developer.apple.com/design/human-interface-guidelines/scroll-views) |
| Dropdown / Menu | 菜单触发后把焦点放到可用项。上下键、Home/End、字符定位只移动焦点。Enter 或 Space 选择，Esc 取消。关闭回到触发点。边缘定位保证目标可达。 | 上下文菜单按设备支持次键、键盘菜单键或长按，同时保留显式入口。不可触发禁用项。 | [菜单按钮](https://www.w3.org/WAI/ARIA/apg/patterns/menu-button/)、[菜单导航](https://www.w3.org/WAI/ARIA/apg/patterns/menubar/) |
| Dialog | 遵守第 1 节。嵌套时先退出最上层。危险操作须显式确认，取消、外部点击或输入法选词都不能确认。 | 初始焦点宜选最安全的操作。AlertDialog 默认拒绝外部点击关闭。 | [模态对话框](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/) |
| Text Input | 光标、选区和应用收到的值一致。组合文字无需提交，确认后再发 input。撤销、剪贴板和延迟回显不得丢字。单行 Enter 提交 change，多行 Enter 插入换行。 | 桌面双击选词，触摸设备长按与选择手柄按平台提供。复制、粘贴、撤销使用平台快捷键。 | [Apple 键盘](https://developer.apple.com/design/human-interface-guidelines/keyboards)、[GNOME 键盘](https://developer.gnome.org/hig/guidelines/keyboard.html) |
| Navigation | 历史、选中目的地和页面一致。优先关闭顶层弹层，再处理返回。取消返回手势不得改变历史或丢失草稿。 | 支持系统返回、前进和侧滑的设备可提供交互式过渡。避免以唯一手势隐藏功能。 | [Android 返回手势](https://developer.android.com/develop/ui/views/touch-and-input/gestures/gesturenav)、[Apple 手势](https://developer.apple.com/design/human-interface-guidelines/gestures) |

[上下文菜单](../../packages/ui-kit/solid/overlays.tsx::ContextMenu)保留可点按的显式入口。对另一个具有主操作的 Button，可用 onContextMenu 单独请求菜单。右键移出后松开不应打开菜单。焦点在按钮上时可使用菜单键或 Shift+F10，普通 F10 不触发。触屏使用平台提供的长按阈值，触摸取消不提交。处理成功后不得重复触发主操作。输入框、选区、其他应用挂载的内容和嵌套的可聚焦子控件应保留自身的操作。菜单关闭后焦点返回实际的触发按钮。参见[适配器](../../crates/cavetto-rune-host-renderer/src/input.rs::context_action)和[手势回归](../../crates/cavetto-rune-host-renderer/src/input/behavior/context.rs)。

[按钮网格](../../crates/cavetto-rune-host-renderer/src/input/grid.rs)使用 grid、row、gridcell 三层角色。等宽行中可用空白单元补齐，Tab 在整体只停一处。左右键依阅读方向移动，上下键沿同一列移动，跳过空位和禁用项。Home 与 End 到达本行首尾，配合主快捷键修饰符可到达整个网格首尾。边界处停留。方向键只移动焦点，Enter 或成功释放的空格键提交。编辑器、弹层、其他应用挂载的子树或非矩形行保留原来的键盘路径。该行为只覆盖日期等按钮矩阵，复杂表格的行编辑、排序与多选仍需各自验证。

按压、滑动和失焦共享同一条取消路径。控件从空闲进入候选按压后，滚动或系统手势一旦取得控制，就撤销按压并忽略后到的释放。业务提交后若进入等待态，先锁定重复提交入口，再开始异步工作。成功更新结果，失败展示原因，两种路径都要恢复用户可操作状态。隐藏或禁用控件时不得遗留组合文字或待激活状态。

编辑器以应用、代次和绑定区分控件。对同一绑定，inputEpoch 早于本地编辑序号时保留本地值。相同值回显须保留选区、撤销和组合状态。应用显式确认的不同值可替换编辑内容。卸载后旧回调不得修改新挂载的控件。

## 5. Platform Interaction Guidelines

按当前输入能力适配，不按系统名推断触摸、悬停或键盘。尺寸单位不能直接换算为截图像素。Web 的可访问性要求、平台的推荐尺寸与可选的视觉效果应分别记录。

| 平台 | 目标与参考 | 本次验收边界 |
| --- | --- | --- |
| Linux | 遵循 [GNOME HIG](https://developer.gnome.org/hig/guidelines/keyboard.html) 的双向 Tab、可见焦点、方向键和 Ctrl 快捷键惯例。完整测试中文输入、剪贴板、高 DPI。 | Rune Runtime 组件测试可在 Linux 运行。X11、Wayland、输入法服务和 AT-SPI 需分项记录。 |
| Windows | 遵循 [Windows 键盘交互](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions)的 Tab 组和组内方向键。键盘、鼠标和触屏可以并存。 | 触屏、触控板、IME、高对比度及 Narrator 待实机验证。 |
| macOS | 遵循 [Apple 键盘](https://developer.apple.com/design/human-interface-guidelines/keyboards)与[滚动](https://developer.apple.com/design/human-interface-guidelines/scroll-views)惯例。编辑优先 Command，服从系统键盘导航选项。 | 组合键、触控板、输入法及 VoiceOver 待实机验证。 |
| Android | [Android 无障碍指南](https://developer.android.com/guide/topics/ui/accessibility/apps)建议触摸目标至少 48 × 48 dp。为系统返回留出边缘，提供显式抽屉开关。水波纹可选。 | 触摸、硬键盘、预测返回、软键盘及 TalkBack 待实机验证。 |
| iOS | [Apple 按钮](https://developer.apple.com/design/human-interface-guidelines/buttons)建议触摸区域至少 44 × 44 pt，按压给予可见反馈。保留系统侧滑与选择行为。 | 选择手柄、侧滑、外接键盘及 VoiceOver 待实机验证。 |
| Web | 对照 [WCAG 2.2 的 2.5.8](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html) 检查至少 24 × 24 CSS px 或适用例外，按 APG 验证可操作角色。浏览器剪贴板权限失败要显式反馈。 | Web Preview 需用真实浏览器验证。桌面离屏测试不覆盖浏览器事件、权限、辅助技术或 Web 产品交付。 |

## 6. Interaction Test Cases

在仓库根目录运行下列检查。各层证据独立，记录当前提交、工具包摘要、目标、输入设备、窗口尺寸与缩放、事件、前后状态及渲染结果。只保存合成测试数据，移除凭据和私人文本。

1. 运行下列单元与组件测试。它们使用真实 Rune 运行时和记录事件的接收器。覆盖按压移出、Space 取消、回车、菜单跳项和字符定位、越过祖先裁剪的边缘上翻、弹层两种退出策略、焦点循环、组合确认、只读和延迟回显。Linux、Windows 和 macOS 的键盘策略在同一个 Runtime 中分别验证选择、复制、撤销和重做。抽屉用预测式返回事件检查取消，再单独验证提交后的 Esc 路径。两类测试均属组件级，未调用其他操作系统。
2. 运行 SDK 测试。它将 npm 包安装到空目录，编译[公开草稿和阅读偏好示例](../../packages/cavetto-sdk/README.md)，在 JS 测试环境检查受控值、菜单变更、危险操作取消、明确确认和选项卡回切。此处存储是测试替身。
3. 用同一份示例在两个宿主各做一遍 README 中的人工步骤。再测试拖出按钮释放、只读选择复制、取消组合输入、调整窗口后键盘定位。观察事件、焦点、可见结果和实际业务状态。模态层下方的操作计数必须保持不变。
4. 原生端按 SDK 指南运行 [Linux 独立应用验收](../../tools/e2e/run-native-project.py)。对照 CLI 读到的值、重启后的存储和截图。X11 的合成输入须标明 XTEST，不能登记为物理键盘。
5. [浏览器检查](../../tools/e2e/run-web-project.py)使用安装包内的同一份阅读偏好示例。两端都应从单选组和下拉列表共享同一选中值，检查字号倍率的 0.1 步进、1.55 上限、拖动中取消与松手提交。切到注释再切回，确认正文按所选字号重现，并检查源码双向定位。下面的浏览器命令需已安装 Playwright Python 包和 Chromium，使用独立的证据输出目录。
6. 用[源码定位验收](../../tools/e2e/run-project-sources.py)比较同一 SDK 项目在两端动态打开菜单、卸载和回切标签页的双向查询。用[日期与图表验收](../../tools/e2e/run-project-calendar.py)对照闰日、禁选、跨年翻页、弹层取消、键盘焦点与五根柱形的实际像素。用[摘录验收](../../tools/e2e/run-project-excerpts.py)核对跨片段拖选复制、翻页、链接键盘滚动和重挂后的当前标题。用[上下文菜单验收](../../tools/e2e/run-project-context.py)分别核对主操作、右键移出取消、键盘菜单、显式按钮、实际字号变化和焦点恢复。命令行参数沿用浏览器检查的 sdk、dev-home、executable 和 out，给每次执行独立的新输出目录。

   在 summary.json 中分开核对三种结果。created 是初始笔记模板的 release 构建。guide-built 是已换成 SDK 指南代码后重新构建的 release 文件。same-project-passed 中的 bundle_sha256 来自两个开发宿主实际使用的同一份调试包，release_sha256 必须仍与 guide-built 一致。这里仅核对指南的发布文件与清单，安装、签名和发布运行由应用分发流程单独验收。
7. 已构建宿主和展示应用后运行 [UI Kit CLI 套件](../../tools/e2e/run-uikit-cli-suite.py)。使用 [Xvfb 验收](../../tools/e2e/run-xvfb-e2e.py)检查事件轨迹和回放。比较目标、事件序列和结果状态，单独验证真实输入产生的结果。

~~~sh
cargo test --locked -p cavetto-scene-mutation --lib
cargo test --locked -p cavetto-rune-host-renderer --lib
npm pack --workspace=@cavetto/sdk
npm run test:app-sdk
node tools/test-protocol.mjs
python3 tools/e2e/run-web-project.py --preferences \
  --sdk "$PWD/cavetto-sdk-0.1.0.tgz" --dev-home "$CAVETTO_DEV_HOME" \
  --executable "$(command -v chromium)" --out "$(mktemp -d)/web-preferences"
python3 tools/e2e/run-uikit-cli-suite.py \
  --cli-bin target/debug/cavetto-dev \
  --native-host target/debug/cavetto-dev-host --expect-engine spidermonkey
~~~

**待补证据**包括系统级返回和取消、抽屉拖动吸附、滚动位置跨会话恢复、真窗口缩放后的浮层定位、系统菜单快捷键和长按的设备验证、跨应用链接导航、触摸选区、减弱动态效果及原生读屏器。当前 Drawer 和 Sheet 复用模态范围。ContextMenu 复用 DropdownMenu。两类复用都只覆盖基础控件语义。完整手势和跨端导航须在对应平台补齐并验证。
