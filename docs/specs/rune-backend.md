# Cavetto 的 Rune 宿主

本规范对应 `CTR-UI-BACKEND-ARCH`、`CTR-RUNE-UPSTREAM-PLAN`、`FTR-SCN-002`、`FTR-SCN-006` 和 `FTR-PLT-006`。迁移从 `7a5f19c` 开始，依据 [#172](https://github.com/tims-SP/Cavetto/pull/172)。当前处于集成和验证阶段。运行 [目录工具](../../tools/docs_catalog.py) 的 `python3 tools/docs_catalog.py --queue` 查看各项真实验收状态。

## 分层与依赖

[工作区](../../Cargo.toml) 和锁文件统一固定 [anomalyco/rune 的 fbcf2e9d4fd99d3c7bbe2f68c279b703e91f33f1](https://github.com/anomalyco/rune/tree/fbcf2e9d4fd99d3c7bbe2f68c279b703e91f33f1)。只调用上游公开 API。升级依赖须评估输入、文本、绘制、CI、许可证及设备支持，禁止私有补丁、并行旧后端和运行时切换开关。

升级时在干净目录重建 Web Host 和浏览器基准的 wasm-bindgen 产物。[打包工具](../../tools/rune_web_assets.py) 与 SDK 共用[模块遍历](../../tools/project-dev.mjs)和[语法解析](../../tools/web-abi.mjs)，只复制实际引用的脚本。校验含生成绑定的目录前先用 Node.js 22.12 以上执行 `npm ci`。只追踪生成器的相对路径字面量导入和重导出，不执行脚本。正式目录、暂存和回退副本分别解析，注释和字符串不能让额外脚本通过。生成器可能保留被链接器裁掉的功能模块。用固定提交下的 `git show <提交>:crates/<crate>/src/…` 与生成文件分别计算 SHA-256，复核用途后同步[架构检查](../../tools/architecture_check.py)的 `RUNE_UNUSED_REVISION` 和 `RUNE_UNUSED_MODULES`。仅允许同一已导入目录下路径与摘要均匹配的副本。未知脚本、旧目录和内容变动须调查，不能豁免整个 `pkg/snippets`。

- L1 的 [Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene) 提供不可变修订。[UiBackendHost](../../crates/cavetto-scene-mutation/src/ui_backend.rs::UiBackendHost) 定义窗口与截图边界。[UiEventSink](../../crates/cavetto-scene-mutation/src/ui_backend.rs::UiEventSink) 连接应用的 JS 所有者。Core 和应用只依赖产品契约。
- L4 的 [RuneView](../../crates/cavetto-rune-host-renderer/src/lib.rs::RuneView) 为每个表面维护输入、视口与 [Motion](motion.md) 的消费进度。原生窗口使用 [RuneUiBackend](../../crates/cavetto-rune-host-renderer/src/backend.rs::RuneUiBackend)。[view](../../crates/cavetto-rune-host-renderer/src/lib.rs::view) 把同一 Scene 映射到 Rune 元素。
- L6 组装 [桌面宿主](../../crates/cavetto-dev-host)、[Web 宿主](../../crates/cavetto-rune-web-host)、移动端与基准入口。浏览器主线程负责 UI，Worker 运行 JavaScript 并提交 Scene，见 [Scene 与 Host](scene-and-host.md)。原生正式程序不连接开发控制服务。

## 渲染和事件

[UI Kit](../../packages/ui-kit/solid/base.tsx::Separator) 的 `Separator` 对应 Scene 的 `divider`。与同类节点 `separator`、`hr` 一样，默认占满父容器内容宽度，高一逻辑像素，颜色为 `#444741`。显式尺寸、背景色、收缩和隐藏属性优先。

L4 可以使用同一上游提交的 `rune-headless` 公共行为组件。该依赖提供无样式的键盘、指针和辅助功能行为，视觉与受控值仍来自 Solid UI Kit 和 Scene。工作区校验会阻止它与 Rune 主库的版本发生偏离。

应用代次与节点 ID 共同标识元素。挂载的应用通过 Core 分配的命名空间隔离。输入法预编辑、选区、撤销和焦点由 Rune 管理。已认可的值与未确认的本地编辑独立，重新挂载后不可继承旧输入。按钮的右键菜单和触摸长按从实际按下时开始跟踪，独立于主键点击。无关刷新保留手势，替换菜单监听器或挂载槽后取消。普通控件和弹层的行为见 [交互规范](../design-system/INTERACTION_MODEL.md)。

普通单行输入框沿用 [Rune 的纯文本规则](https://github.com/anomalyco/rune/commit/898e7b00f56d7ea2664b703281cf81718863f72b)。粘贴、输入法提交或受控输入时，Rune 去掉本次文本首尾的换行，把内部连续的 CR、LF、U+2028 和 U+2029 合成一个 ASCII 空格。相邻一侧已有 ASCII 空格时不再补空格。原有空格和制表符保留。输入法预编辑期间不发出 `input`。多行输入框保留空行，交给应用的 CRLF 和单独的 CR 统一为 LF。宿主使用 Rune 默认的纯文本粘贴路径，避免向系统剪贴板请求图片、文件和富文本。

接收系统返回手势的宿主必须接入 `RuneView::poll`。手势提交后，轮询先刷新场景，再向仍有效的原抽屉发送关闭事件。手动创建 `Runtime` 的离屏交互测试也要注册轮询，仅调用 `frame` 无法代替它。

桌面窗口通过 [Rune 窗口命令](../../crates/cavetto-rune-host-renderer/src/backend/shortcut.rs) 接收系统主修饰键与 K 的组合。编辑框、输入法组合、菜单和对话框优先，按键重复、额外修饰键及控制接口注入不触发搜索。[UiEventSink](../../crates/cavetto-scene-mutation/src/ui_backend.rs::UiEventSink) 默认拒绝。仅工作台会话可接收“打开查找”请求，执行前再次验证窗口代次与已绘制的同一份场景。键值和修饰键留在窗口。命令不生成点击事件或授权凭据，不能确认应用权限、文件选择或启动附加应用。浏览器保留自身快捷键，使用 [工作台](../../apps/foundation/README.md) 的 Find 按钮。

未指定绘制背景时，宿主提供与默认深色文字匹配的白色衬底。程序可以绘制自己的主题。图片组件只接收应用通过正式能力获得的内联资源，不直接读取主机路径或请求网络。[图片适配器](../../crates/cavetto-rune-host-renderer/src/images.rs) 在解码前比对 MIME 和光栅头。PNG、JPEG、WebP、GIF、BMP 和 ICO 只显示首帧，每张上限 8 MiB、边长 4096、8388608 像素。每个 Rune 视图最多保留 128 个条目，共 16 MiB 编码数据、16777216 像素。无效或不支持的源显示替代文字。

发布绘制范围时，宿主将祖先裁剪后的矩形再与当前窗口的逻辑视口相交。局部布局仍保留完整尺寸，供滚动定位和聚焦使用。只显示一部分的控件按这部分区域接受命名点击，最终仍要通过 Rune 的命中检查。窗口外的节点没有可点击的绘制范围。

缓存饱和时，宿主等整帧布局结束再回收离开可见区域的条目，优先为当前可见的缺图留位。虚拟列表只为 Rune 实际请求的行准备图片，不遍历整份列表。范围监听重新挂接或应用提供者更换后，即使没有滚动，下一次布局也向当前监听者补发一次可见范围。若可见图片本身就超过上限，超额项保持替代文字，宿主不会反复请求重绘。切换应用代次或场景生产者会清除旧条目和预留。原生与浏览器窗口由同一唤醒和轮询接口刷新。即使持续发布新场景，每次刷新也处理已完成的解码，及时释放失败项的预算。两帧之间若曾更换图源并回收条目，即使图源已经恢复，也要重新检查可见缺图。只有独立 CPU 截图会在虚拟行完成布局后等待解码，截图不推进窗口绘制证据。

Cavetto Motion 持有唯一的时间线和通道求值。已应用的修订不能重复回放。根切换和卸载会回收对应轨道。确定性测试必须显式推进时钟。合成能力以节点实际属性、截图、命中测试和对应设备验证为准。后端不暴露私有模糊算法选择器。

Rune 自动选择绘制路径，启动及设备切换期也会重新评估。Linux 和 Web 窗口由 CPU 绘制时，平移、等比缩放和直角旋转通常沿用常规路径。启用 `ClipRect` 的锚定菜单优先使用下述共享仿射图层。包含一般仿射图层或嵌套背景模糊的帧通过 [Rune 软件效果](../../crates/cavetto-rune-host-renderer/src/compositor/software.rs) 合成。以当帧实际图层为准，即使 CPU 临时接管为 GPU 构建的视图也须处理其中的矩阵。GPU 接手后从原始 Scene 恢复请求，使用 Rune 的图层模糊。软件 Vulkan 和物理 GPU 分别记载。

[子树变换](../../crates/cavetto-rune-host-renderer/src/renderer.rs)对当前采样的剪切角按 180° 周期归约，保留 Motion 原始轨迹。任一归约角为 ±90°，或两角之和为 ±90° 时，子树不绘制、不接收指针或键盘焦点。其他角度仍按矩阵可逆性判断。CPU 降级前也使用同一规则。旋转恰好为 90° 的整数倍时，仿射矩阵和像素原点补偿使用精确的轴向系数，邻近角度不吸附。共享元素投影也检查来源和祖先的当帧变换。矩阵退化或支点补偿溢出时，即使仍保留端点几何，也不绘制该投影。

软件效果按窗口实际缩放绘制。窗口帧缓冲最多容纳 8,388,608 个设备像素，所有图层包围框的累计面积也受此限制，每边至多 8192 像素。额外的预乘 BGRA 帧缓冲最多 32 MiB，整帧完成后才写入窗口。只需嵌套背景模糊时，软件效果失败可直接退回常规绘制。一般仿射不可用时，绘制和命中共同保留 CPU 能表示的变换。独立 CPU 截图也使用这种降级几何。

若实际提交的矩阵无法合成，窗口请求按降级几何重建视图。预检失败时，只有在同一应用代次、Scene 快照、视口、设备缩放和帧尺寸下，且没有关联媒体时，才可沿用缓冲中上一次完整的软件画面。其他情况显示安全底色。过渡画面不记作新绘制，新交互暂停到重建后的绘制回执。已捕获且绑定仍有效的拖动可接收取消通知，虚拟列表仍可按新布局请求数据。持续的 Motion 采样不会逐帧重试失败的矩阵。Scene、视口、缩放或绘制后端变化后可重新评估。

Linux 窗口在 Rune 报告 `SoftwareGpu` 且当前绘制路径为 GPU 时，对自身没有变换的 Multiply 和 Screen 图层显式指定 `LayerFilter::Nearest`。这些图层未启用图层缓存，沿用原来的整像素取样，可避免首次露出时编译通用混合着色器。变换图层、硬件 GPU、CPU 和尚未判定的设备保留 Rune 的默认选择。调整图层缓存或采样规则时，须重新对照混合颜色、嵌套变换和裁剪边界。

Linux WebKit 的 WebGL2 上传可能让窗口停在上一帧。仅在该环境的 [Web Preview](../../platforms/web/cavetto-web-runtime.js) 中，CPU 帧默认通过 Canvas 2D 呈现。宿主显式指定的 `globalThis.RUNE_CPU_GL` 优先，WebGPU 的选择不变。用[浏览器渲染验收](../../tools/e2e/run-web-rendering.py)的 `--browser` 分别选择 `chromium`、`firefox` 或 `webkit`。滑块操作前后均先截页面，再读回 Rune 帧，逐像素核对轨道和数值区域，并确认两处分别发生变化。

原生及浏览器窗口通过 [同一合成器](../../crates/cavetto-rune-host-renderer/src/compositor.rs) 处理 CPU 内容模糊。容器、行、列、按钮及画布使用 `layer_isolated(true)` 显式隔离子树，保留应用的组透明度和 Motion 快照。子树绘完后，合成器在隔离层的裁剪区内读取滤镜矩形及边缘的预乘色和透明度，完整读取后才写回。以三次可分离均值滤波近似高斯，较小的亚像素半径用三点核。边界外补透明像素。

CPU 内容模糊另有独立预算，每帧每个窗口累计处理至多 2,097,152 个设备像素，含滤镜边缘。逻辑和设备标准差都须在 0 以上且不超过 64。遇到预算不足、缺少隔离层、滚动区、编辑器、叶节点或未接入合成器的离屏环境时保留原内容。

开发时检查 `render.stats` 的 `render_path`。其中 `adapted_transforms` 记录构建视图时降级的变换，`cpu_software_effects` 表示本次 CPU 软件效果绘制成功，`cpu_software_failure` 记录软件绘制失败或仍在沿用的仿射降级原因。降级后仍可单独绘制嵌套背景模糊，`omitted_nested_backdrop_blurs` 记录未由软件效果处理的嵌套背景模糊实例数。`cpu_content_blurs` 只计实际完成的 CPU 内容模糊回调，`omitted_content_blurs` 记录本次视图中未完成的 CPU 内容模糊请求，包含未进入可见绘制区的节点。仍需用窗口或浏览器截帧复核像素。模糊不承担敏感信息遮蔽，应用须移除无查看权限的节点。

原生输入携带来源 Scene 和代次，事件经过活动挂载核验后才转给 JS。控制请求按已绘制布局解析目标，并走严格修订校验，不产生真实用户授权。应用身份与存储许可仍由 [Core](runtime-and-core.md) 和[能力网关](capability-and-platform.md) 决定。

[Skeleton 和 Spinner](../../packages/ui-kit/solid/base.tsx)、[Animated 和 Transition](../../packages/ui-kit/solid/motion.tsx) 未指定标识时，由 Scene 按节点和通道生成动效轨道名，避免同屏实例替换彼此的轨道。显式指定的名称继续生效。若节点在批次结束时已改名，Scene 只撤销批次开始时已登记且仍归该节点的原公开名称。重新挂载时，重用该名称的新节点不会继承旧轨道。批次中途短暂使用的显式别名、新插入节点的声明、同批重新登记或重新提交普通轨道的名称均保留。

### 画布和图表

[Chart](../../packages/ui-kit/solid/data_content.tsx::Chart) 与 `custom_paint`、`custom-paint`、`canvas`、`chart` 共用 [PaintCommand](../../crates/cavetto-scene-mutation/src/contract.rs::PaintCommand)。默认宽度占满父容器，高度 160 逻辑像素。显式尺寸优先。Chart 将 `width`、`height` 转发给同一个画布节点，不按尺寸重排柱状图元。所有图元坐标相对于画布左上角，超出部分由宿主裁剪，点击归属于画布节点；Chart 的 `onClick` 接收该节点每次派发的一次点击。缺省或空数据不生成柱，非有限、零和负值不生成柱，保留其数据槽位。有效正值的柱高至少为 1 逻辑像素，数据点标签保留原值。`node --test tools/tests/test_uik_chart.mjs` 验证正式 Solid 挂载、尺寸属性和生产事件派发；该实现级专项不验证真实布局、裁剪像素或物理命中。

[绘制适配](../../crates/cavetto-rune-host-renderer/src/renderer/custom_paint.rs) 按声明顺序绘制圆角矩形、直线、单行文字及路径，文字可被后续图元遮挡。路径支持直线、二次与三次贝塞尔曲线、闭合、非零和奇偶填充，以及端帽、连接、斜接限制和虚线。仅描边时默认线宽为 2，填充时须显式传入正线宽才叠加描边。画布文字换行符按空格处理，字号限于 8 至 512 逻辑像素。`PathProgress` 使用 Motion 采样后的同拓扑路径替换路径段。其他图元与描边样式不变。

每块画布上限为 1024 条命令、累计 4096 个路径操作、65536 字节 UTF-8 文本。坐标绝对值最多为 65536。虚线数组按奇数长度补成两份后最多 64 项。路径替换会对每条路径分别计入操作数。格式错误或超过预算时整块画布显示 `Invalid or oversized paintCommands`，避免局部内容被误认为完整结果。

### Linux 和 Web 的 `ClipRect` 裁剪

[Motion](../../crates/cavetto-rune-host-renderer/src/motion.rs) 按当前场景中唯一的动画标识绑定目标。每次发布场景时重新检查归属和布局，目标改名、标识重复或布局不再支持裁剪时，撤销对应轨道。

非滚动容器、行、列、普通列表、分隔线、间隔元素、按钮、复选框、开关、画布（含 Chart）、独立图片、媒体表面和独立排版的文本可直接裁剪。[媒体纹理](../../crates/cavetto-rune-host-renderer/src/media.rs)与表面背景使用同一带键元素，解码帧更新保留裁剪。裁剪不复制纹理或改变显示授权。文本元素（`label`、`text`、`span`、`paragraph`、`p`）的裁剪作用于整个绘制子树，子元素保持原有布局和点击归属。非空裸文本独立排版时可单独裁剪。[合并到父元素的匿名内联片段](../../crates/cavetto-rune-host-renderer/src/renderer.rs::joined_text)没有独立的命中框，只随父元素裁剪。

`scroll` 和上述元素的 `overflow="scroll"` 形式支持[固定视口裁剪](../../crates/cavetto-rune-host-renderer/src/renderer/rounded_clip.rs)。滚动内容保留原来的节点键、偏移和阅读锚点，遮罩不参与内容高度计算。动态矩形在外层视口的局部坐标中判断命中，滚动元素的边界和圆角在内层单独检查。未指定高度时，滚动内容、内边距和间距共同决定视口固有高度，再应用外框的尺寸约束。图片省略宽高时的 40 × 40 尺寸和间隔元素的默认伸展均由外框保留。[虚拟列表](../../crates/cavetto-rune-host-renderer/src/virtual_list.rs)在行数上限内使用同一视口机制，未指定尺寸时仍占满可用宽度、高度为 260 逻辑像素。固定行、测量行及按需加载的行共用同一视口，裁剪不改变可见行和 `rangechange` 请求范围。

[虚拟列表](../../crates/cavetto-rune-host-renderer/src/virtual_list.rs)分别记录实测可见范围与数据提供方需要准备的范围。视口静止时，只改 `overscan` 也会重新计算请求。跳转或运动结束后，等当前场景画出列表、可见区首尾行挂载并与列表局部视口相交，再提交对应的范围变化。Linux 的 JS 队列满时，首次拒绝会请求一帧，队列重新可写后再合并唤醒。Linux 和 Web 在消费前发现同一代次的场景已过期，会通知仍在订阅的列表重新计算。重算使用当前场景的范围和监听器，不回放旧事件。换代、解绑及较新的请求会淘汰旧通知。已失效的代次和相同的重复请求不会交给应用。固定行的滚动边界取布局尺寸。

[`OverlayScope`](../../crates/cavetto-rune-host-renderer/src/input/overlay.rs) 解析出 `OverlaySpec` 时，裁剪目标是根图层中的真实滚动面板。原位置的零尺寸占位元素和面板外的背景不参与裁剪。命中检查从面板处停止向逻辑父级追溯。未配置弹层属性的同名容器仍按原位行列排版，继承父级裁剪。

- [面板外框](../../crates/cavetto-rune-host-renderer/src/renderer/rounded_clip.rs::PanelClip)接受根图层的尺寸、定位和可用空间约束。任一轴依赖内容时，仅在遮罩生效期间使用[透明测量子树](../../crates/cavetto-rune-host-renderer/src/renderer.rs::measure_panel)，沿用原有排版、换行和间距。测量不挂接编辑、事件、媒体、虚拟行或嵌套弹层。抽屉拖动时，裁剪窗口与面板一同移动。
- 锚定菜单的外框和真实滚动菜单按同一触发器、拟合尺寸和对齐方式定位。真实菜单保留原有键、焦点、键盘导航、模态行为和无障碍触发器关联。指定的锚点无法解析时，菜单本身不接受 `ClipRect`。
- 菜单的 `transform2d` 和 `Transform2D` 轨道可与 `ClipRect` 同时使用。Rune 再次锚定内层时会重算位移和缩放，但保留外框的变换图层和层内裁剪。GPU 或允许[软件仿射](../../crates/cavetto-rune-host-renderer/src/compositor.rs::begin_view)的 CPU 在[外框](../../crates/cavetto-rune-host-renderer/src/renderer.rs::subtree_transform)上只应用一次 `transform_matrix`，纯平移和等比缩放也走该路径。命中按同一图层逆变换到局部坐标。
- 软件仿射未启用、超出预算或失败后回退时，CPU 保留菜单裁剪和可表示的直角旋转，像素旋转原点按拟合后的外框尺寸换算。此时绘制和命中一同舍弃无法跨两次锚定传递的独立平移、缩放及其他不可表示的分量，降级记入 `adapted_transforms`。奇异变换仍折叠子树。
- 使用 [`on_any_press` 处理外部关闭](../../crates/cavetto-rune-host-renderer/src/input/overlay.rs::behavior)的弹层在指针按下当帧按面板局部坐标检查矩形和静态圆角。被遮罩裁掉的圆角按面板外部处理，原有触发器豁免仍然生效。

[`input` 和 `textarea` 的裁剪](../../crates/cavetto-rune-host-renderer/src/renderer/rounded_clip.rs)支持固定尺寸、按父级分配和由内容撑开的布局。不参与伸缩的固定像素尺寸可直接使用。普通流中的单行输入框沿用 Rune 的 `single_line` 默认收缩系数 1，即使指定像素宽高，兄弟元素也可能挤压它。此时与相对尺寸一样，通过 `memo::layout_size` 读取带键外框实际分配的宽高。绝对定位不参与主轴伸缩，显式 `flexShrink={0}` 仍禁止收缩。外框保留布局内边距，遮罩同时限制绘制和指针命中。内层编辑器保留原坐标、编辑绑定、键盘焦点和输入法组合。[实时共享过渡](motion.md)的只读绘制代理不复制编辑器。原场景的编辑器独占输入和焦点，仍可独立裁剪。

- 同一轴的[最小和最大尺寸](../../crates/cavetto-rune-host-renderer/src/renderer/rounded_clip.rs::fixed_limit)若是相等、有限且非负的像素值，例如 `minWidth` 和 `maxWidth` 均为 160 或 `minHeight` 和 `maxHeight` 均为 48，则这一轴即使省略尺寸、指定 `auto`、`full` 或百分比，也可由上下限确定。内边距总和仍是尺寸下限。另一轴须单独确定。若非像素尺寸还受 `aspectRatio` 影响，则读取实际布局。
- 未被等值像素上下限固定的 `full` 和百分比尺寸，以及相对的最小或最大尺寸，可在父级有对应基准时直接取分配结果。滚动内容不提供纵向基准。任一轴缺少基准或依赖内容时，使用下述固有尺寸测量。
- `position="absolute"` 的编辑器可通过[双侧定位](../../crates/cavetto-rune-host-renderer/src/renderer/rounded_clip.rs::independent_axes)确定省略或设为 `auto` 的尺寸。父级对应轴必须已知，宽度需同时给出 `left` 和 `right`，高度同理需要 `top` 和 `bottom`。两侧可混用像素和百分比，`100%` 与 `full` 均按完整父轴处理。Rune 按父级内边距框分配空间。仅指定一侧或父轴未知时，不能据此确定该轴。
- 非换行容器的主轴尺寸已知时，正值 `flex` 或 `flexGrow` 可分配剩余空间，交叉轴仍需独立确定。需要按主轴伸缩时，等值像素上下限也不能替代父级的尺寸基准。纵向伸缩的单行输入框若已声明高度且自动最小高度仍依赖文本，也走固有尺寸测量。使用 `flex` 简写且省略 `minHeight` 时，[布局适配](../../crates/cavetto-rune-host-renderer/src/renderer.rs::place)将其下限设为零。
- [虚拟行](../../crates/cavetto-rune-host-renderer/src/virtual_list.rs)由独立的纵向容器承载，[弹层](../../crates/cavetto-rune-host-renderer/src/input/overlay.rs)在根节点的独立滚动面板中布局。[判定尺寸来源](../../crates/cavetto-rune-host-renderer/src/renderer/rounded_clip.rs::measured_editor)时不跨越这两处边界推算原父级的尺寸。直接子元素可按内容测量，内层容器仍可建立新的尺寸基准。

依赖固有尺寸的输入框在没有遮罩时直接参与父级排版。激活遮罩后，[测量元素](../../crates/cavetto-rune-host-renderer/src/input/fields.rs::measure_field)在正常流中按原编辑模型的只读快照排版，计入正在组合的文本、占位符和多行换行。它保持透明，标记为 `inert`，没有节点键、编辑绑定或事件回调，不能获得焦点或进入无障碍树。实际输入框始终是同一路径上的第一个子树，裁剪窗口在布局完成后按局部矩形定位并反向抵消内容位移。取消遮罩会移除测量元素。[编辑器裁剪用例](../../crates/cavetto-rune-host-renderer/src/input/behavior/clipped_fields.rs)覆盖内容变化、单次输入回调和组合文本跨裁剪状态保留。

普通容器、滚动视口和虚拟列表的 `ClipRect` 也约束其子树内的原生编辑器。[编辑器祖先](../../crates/cavetto-rune-host-renderer/src/input/fields.rs::sync_fields)在弹层边界停止追溯。遮罩启用时，[原生裁剪窗口](../../crates/cavetto-rune-host-renderer/src/renderer/rounded_clip.rs::editor_ancestor)同时限制绘制和原生指针按下，滚动内容与编辑器保持原有键和输入绑定。虚拟列表仅由真实视口挂接行与请求数据，测量不重复创建行。

子树绘制与[指针命中](../../crates/cavetto-rune-host-renderer/src/renderer/rounded_clip.rs)共用目标局部坐标下的采样矩形。遮罩生效时，采样矩形与目标边界及已有的静态裁剪区域取交集，宽或高非正时裁剪区域为空。撤销后恢复原来的溢出策略。画布保留原始绘制坐标。可点击容器、按钮、切换控件、画布、独立图片、媒体表面和独立文本的按下和释放分别按各自画面的局部矩形判定。按住时，无关场景更新保留原手势，替换监听器或重新挂载会取消手势。按下时落在裁剪区域外，之后移除遮罩也不会触发点击。

片段（`fragment`）、注释、空裸文本、未知节点和已并入父文本的匿名片段不作为独立裁剪目标。虚拟列表超过 1,000,000 行时只显示诊断文本，列表及其行不接受裁剪。脱离当前根、超出渲染深度或位于不渲染子节点的叶元素之下的目标同样不接受轨道。

## 帧和测量

1. JS 操作成功、Scene 发布与构建元素树分别计时。任何一步都不能确认一个可用窗口。
2. Rune 的 `App::on_frame_drawn` 调用 [frame_drawn](../../crates/cavetto-rune-host-renderer/src/lib.rs::frame_drawn)。用 `visit_layout` 观察可见布局，按 `elements` 的键关联真实节点和焦点。几何为窗口逻辑点，另记缩放因子。只记录当前代次，跨修订不能借用后来的输入时序。
3. `Tx::capture_frame` 取得真实窗口像素。离屏截图由独立 Runtime 绘制，不能用于窗口成功、桌面输入或安装后运行的判定。系统合成器呈现时间不可测时保留空值。见[证据语义](evidence-replay-and-testing.md)。
4. 正式更新要在有效可见内容和必要控件出现后确认。无窗口、空白帧、代次过期和启动失败必须可恢复。
5. 桌面在启动前调用 `rune::orderly_exit()`。正常关窗后窗口循环返回，VM、工作线程及安装租约必须能完成清理。仅有进程退出码不足以证明清理发生。

### 安装确认中的应用名称

窗口启动时的系统字体预热是异步的。安装管理器在工作线程上准备已验证的应用名，先用 [RuneUiBackend](../../crates/cavetto-rune-host-renderer/src/backend.rs::RuneUiBackend) 对含非 ASCII 字符的名称做同步测量，再发布带操作按钮的场景。Core 限制名称为 80 个字符。该查询使用 Rune 公开接口及系统字体缓存，不在绘制回调或持有共享状态锁时等待字体，也不执行包内代码。

验收时用[标题采样](../../tools/e2e/manager_title.py)对同一签名包记录首次可见标题、采样间隔和稳定后的字形，同时核对完整公钥指纹和未确认时的安装状态。多次冷进程复验，另用损坏副本验证拒绝路径。缺少相应系统字体的环境仍需单独处理。首个可观察样本与物理显示器实际首帧的时间可能不同。

## 验收与留档

在没有旧源码副本的检出上运行以下检查。完整交付另需正式包、真实交互、用户数据重启恢复及独立开发者流程。

```sh
python3 tools/verify_rune_dependencies.py
cargo metadata --locked --format-version 1 > /dev/null
cargo tree --workspace --target all --locked > /dev/null
cargo test --locked -p cavetto-scene-mutation -p cavetto-rune-host-renderer
npm run test:protocol
npm run test:ts
python3 tools/docs_catalog.py --check
```

Linux 验证 X11 与 Wayland、中文字体和输入法、滚动与虚拟列表、缩放、黑白主题切换、点击和动画中命中。Web 分别验证可用及不可用 WebGPU 的实际图形路径。Android 的 Vulkan 可用性、iOS 的输入与生命周期、Windows 和 macOS 的桌面集成需各自实测。模拟器和物理设备分开留档。缺少设备或无法确认覆盖时保留阻塞，不合入主线。

[X11 合成页滚动验收](../../tools/e2e/compositor_scroll.py)在同一代场景逐次核对目标、布局和绘制回执、子节点位移和实际窗口像素。首次滚动时，只有视口固定、参照与模糊样本完全移出上边界、节点仍可查但无绘制范围，且背板和透明组按同一距离移动，才接受 GPU 对该模糊层的零次绘制。还要核对新露出的 Multiply、Screen 和两侧底色，禁止把省略滤镜计作裁剪。CPU 仍须报告已处理的模糊。回程重新采样模糊、透明组和旋转控件，并确认混合卡片再次没有绘制范围。保留原 5 秒输入期限，结果未知时不重放输入。实测和复跑方法见[软件 Vulkan 首次滚动对照](../evidence/rune-linux-2026-12-28/scroll/README.md)。

[虚拟图片列表验收](../../tools/e2e/run-image-gallery.py)在一个独立 SDK 工程里验证原生窗口和 Web Preview。先将 Linux 开发套件解压到 `CAVETTO_DEV_HOME`，将 `CAVETTO_SDK_TGZ` 指向开发套件对应的 SDK 压缩包，并指定一个尚不存在的输出目录 `EVIDENCE_DIR`。需要 Xvfb、xfwm4、xdotool、ImageMagick、Pillow、Playwright 和 Chromium。以下命令强制 Linux 原生窗口使用软件光栅，浏览器按实际绘制路径记录。首次联网安装依赖时去掉 `--offline`。

```sh
RUNE_CPU_FIRST=1 VK_DRIVER_FILES=/dev/null \
  python3 tools/e2e/run-image-gallery.py --dev-home "$CAVETTO_DEV_HOME" \
    --sdk "$CAVETTO_SDK_TGZ" --out "$EVIDENCE_DIR" --executable /usr/bin/chromium --offline
```

滚动前后以 `render.stats.virtual_lists` 获取已经绘制的范围。每次滚动均核对缩略图区域 48 × 192 个实际像素。沿用原采样列的 RGB 摘要定位行序与偏移，再核对纯色图片的其余列。历史摘要只能证明原采样列。必须依次显示 160 张不同的 PNG、返回开头，并在调整窗口大小后点中仅显示一半的按钮。缺少测量字段的旧版 WebAssembly 无法通过这项检查。只运行桌面时可加 `--native-only`，此时没有浏览器验收结果。

[2026-12-20 的 Xvfb 与 Chromium 记录](../evidence/rune-linux-2026-12-19/images/summary.json)使用同一个调试包。Linux 和浏览器均为 CPU 绘制，每端各采 63 次。两份 `wheel.json` 保留可见行、实际图像序号、像素偏移、RGB 摘要和绘制序号，起点、终点、回程及调整窗口后的原图留在同目录。[修前对照](../evidence/rune-linux-2026-12-19/images/before.json)分别记录了 X11 的范围误报与隔离 CPU 帧中的图片失败。该次运行有并发编译负载，不能用于判定发布版性能、硬件 GPU、Wayland 或移动端。

[迁移前目录](https://github.com/tims-SP/Cavetto/pull/172)中的建议与当前验收分开管理。旧版结果留在原文件，回放时使用对应提交的工具。当前版本独立收集验证、基准和截图，保留原 PR、Issue 及历史 ID。
