# PR #167 界面入口清单

打开 [Cavetto Core 交互原型](cavetto-core-gui.html)。在 Home 点应用卡片，或在 Apps 选择“打开”。按 Ctrl / ⌘ + K 可以按中文名、OPML、WebDAV 或 RPC 方法名查找。Esc 返回应用列表。原型中的修改只保留在当前标签页，刷新后重置。

[Core 身份与执行边界](../../../crates/cavetto-core/src/lib.rs) · [全局功能地图](../../FEATURE_MAP.zh-CN.md#workspace) · [Foundation 工作区规范](../../product/features/FTR-ECO-002-foundation-workspace.md) · [开发控制面规范](../../specs/dev-runtime-control-plane.md)

[单一操作审查与字幕入口](#single-action) · [历史功能树](../../evidence/CAVETTO_FEATURE_TREE_PR167.zh-CN.md)

## 已接入 Foundation 的操作

这些入口也出现在交互原型中。正式界面沿用各应用的请求通道，修改结果以宿主回传的状态为准。

| 功能 | 界面入口 | 宿主请求或编辑值 |
| --- | --- | --- |
| 调亮图片 | 图片库 → Brighter | `images_edit.brightness_up` |
| 调暗图片 | 图片库 → Darker | `images_edit.brightness_down` |
| 隐藏图片 | 图片库 → Hide | `images_edit.hidden` |
| 查看和恢复隐藏图片 | 图片库 → Hidden images → Unhide | 按隐藏标记分组，再次调用 `images_edit.hidden` |
| 切换到上一条视频 | 视频 → Previous video | `video_previous` |
| 切换到下一条视频 | 视频 → Next video | `video_next` |

图片亮度每次变化 15，范围为 −90 到 90。隐藏不会加密或删除文件。切换视频会在列表两端循环并暂停。Previous item 和 Next item 只浏览候选项，Select 才选中候选视频。两组操作独立。

[图库界面](../../../apps/foundation/images.tsx) · [视频界面](../../../apps/foundation/video.tsx) · [宿主状态机](../../../crates/cavetto-foundation-host/src/providers.rs) · [Web 桥接](../../../platforms/web/cavetto-foundation.js) · [按钮协议测试](../../../tests/ts/run-contract-and-parity.ts)

## 单文件原型中的其他入口

浏览器可以处理本地文件。远程库、设备与控制服务只使用示例数据，页面不会申请系统授权、提交真实网络写入或更改调试会话。下列链接说明对应服务的实现范围。

| 页面 | 可操作的入口 | 验证方法 |
| --- | --- | --- |
| [图片库](../../../crates/cavetto-host-images/src/lib.rs) | 导入、缩略图切换、大图预览、亮度滑杆、还原、PNG 导出 | 调亮后导出，打开下载的 PNG 查看。浏览器预览与原生图像处理的像素结果可能不同。 |
| [订阅管理](../../../crates/cavetto-host-feeds/src/lib.rs) | OPML 文件选择、预览、去重、取消、确认合并、导出 | 导出后再导入，重复地址应被跳过。保留最近一层分组，最多 32 个订阅。 |
| [文件与 WebDAV](../../../crates/cavetto-host-files/src/dav.rs) | 浏览列表、进入目录、返回上级、新建目录、预览、上传、下载、复制、移动、删除 | 先上传到模拟库，复制到 Archive，尝试移回原位置。应拒绝覆盖同名文件。只能删除空目录。 |
| [视频播放](../../../crates/cavetto-host-video/src/player.rs) | 本地 MP4 或 WebM、播放、暂停、拖动进度、上一条、下一条、添加远程视频样例 | 选择浏览器可解码的本地文件。内置样片只展示封面和播放列表切换。 |
| [选择字幕](#single-action) | 视频播放 → 选择字幕 → 本地文件或模拟库中的 SRT、WebVTT 文件 | 播放本地视频时加载、更换、移除字幕，播放应持续。加载后可导出 WebVTT。无效时间轴应保留已有字幕。 |
| [投屏](../../../crates/cavetto-host-video/src/remote.rs) | 发现设备、选择接收端、开始、停止、重新发现 | 仅显示模拟连接状态，不传输本地媒体。 |

## Control → 平台与调试

[运行时方法分发](../../../crates/cavetto-dev-runtime/src/lib.rs)的以下入口使用独立的演示结果。可在 Server 关闭示例服务，确认执行按钮禁用。

| 操作 | RPC 方法 | 在原型中查看 |
| --- | --- | --- |
| 平台提供方 | `platform.providers` | 已声明的服务 |
| 环境快照 | `platform.environment` | 当前设备预设、存储和输入方式 |
| 权限同步 | `platform.permission.sync` | 选择能力后读取权限状态 |
| 调试状态 | `debug.status` | 运行或暂停状态 |
| 作用域 | `debug.scopes` | 暂停原生示例后查看作用域 |
| 变量 | `debug.variables` | 暂停后查看变量及敏感字段脱敏 |
| 渲染统计 | `render.stats` | 渲染器、图层与示例帧耗时 |
| 模糊算法 | `render.set_blur_override` | 切换算法后重新读取统计 |
| 等量基准 | `bench.run_matched` | 输入 1 到 240 步，查看示例工作量，未测的显示时延保留为空 |

<a id="single-action"></a>
## 单一操作审查

### 已调整的字幕入口

**视频播放 → 选择字幕 → 选一个文件**。有字幕时同一个按钮显示「更换字幕」。只有当前视频接收结果。按 Esc 收起选择器，取消选择或切换视频后，先前未完成的读取不会生效。更换字幕不会切换视频、跳到文件管理器或另存一份文件。

本地和 WebDAV 模拟库提供文件。文件页只做通用文件操作，远程视频区只添加视频。旧版功能树第 3、5 节中的反向流程不适用于当前设计。[文件服务](../../../crates/cavetto-host-files/src/dav.rs)的 `can_send_subtitles` 检查扩展名、大小与版本标识，`subtitles` 按版本读取字节。两者都不选择播放会话。

[交互原型](cavetto-core-gui.html)可为浏览器实际播放的本地视频加载字幕，模拟库不连接服务器。内置视频样片仅展示封面。[Foundation 视频界面](../../../apps/foundation/video.tsx)的 `video-subtitle` 仍只提交示例文本供校验。

### 其他发现，待评审

检查标准是用户点了一次后，实际改变了哪个对象、是否还做了未要求的事，以及其他页面是否也能独立执行同一操作。以下建议尚未改动界面。原型的开关和权限都是模拟状态。

| 范围 | 当前行为 | 建议保留的操作 |
| --- | --- | --- |
| [正式文件管理器](../../../apps/foundation/file-manager.tsx) | 「Clean caches」要求[宿主](../../../crates/cavetto-foundation-host/src/lib.rs)按 `CleanupScope::AllCaches` 清理系统和应用缓存，范围超出文件页。 | 全局清理放在设置 → 存储，应用详情只清理本应用。 |
| [正式阅读器](../../../apps/foundation/feed-reader.tsx) | 新增收藏后，[原生宿主](../../../crates/cavetto-foundation-host/src/lib.rs)和 [Web 桥接](../../../platforms/web/cavetto-foundation.js)在非双面板布局都会自动切换到暂存板。 | 收藏只提示结果，保留阅读位置。 |
| [正式暂存板](../../../apps/foundation/staging-board.tsx) | 「另存为」把活动应用切到文件管理器，取消再跳回。 | 暂存板发起一次保存，宿主就地弹出目的地选择器，继续沿用受控保存。 |
| [正式电子书](../../../apps/foundation/books.tsx) | 正文显示当前书，删除却使用书架候选项。移动候选后两本书可能不同，删除按钮也未显示书名。 | 只在明确显示书名的书架条目上删除。 |
| [正式电子书](../../../apps/foundation/books.tsx) | 正文下的导出书摘固定提交 `index: 0`，可能导出其他章节或书籍的内容。 | 在选定书摘上导出这一条。 |
| [正式视频](../../../apps/foundation/video.tsx) | 两组前后切换分别改变候选和当前视频。用户切换播放后，删除仍针对候选。 | 播放列表直接选择，条目内删除，播放区只保留一组上一条、下一条。 |
| [正式图库](../../../apps/foundation/images.tsx) | 浏览和编辑操作都指向当前显示的图片，另有一个 Select 写入 `selected`，界面未显示该选择。 | 以正在查看的图片为编辑对象，去掉另一次选中。 |
| 原型 · 投屏 | `scan` 和 `receiver` 会把 `casting` 清空，重新搜索或点一下设备就会停止投屏。 | 扫描只更新设备列表。连接中由「停止投屏」结束连接。 |
| 原型 · 添加视频 | 添加本地或远程视频都调用 `switchVideo`，立即换片并停止模拟投屏。 | 「添加」只加入播放列表，由用户选择播放。 |
| 原型 · 保存任务 | Activity 和 Mini Tasks 都可为虚构条目发起保存。`startControlledSave` 还会替换正在进行的模拟任务。 | 只从具体内容发起保存，任务页查看进度、取消和查回执。 |
| 原型 · Control Server | Control 和 Mini Quick Control 均直接改 `controlServerRunning`。 | 只在 Control → Server 启停，Mini 显示状态。 |
| 原型 · MCP | Control 和 Mini Quick Control 均直接改 `mcpEnabled`。 | 只在 Control → MCP 开关传输，Mini 显示状态。 |
| 原型 · 主题 | 外层演示工具栏、命令面板和外观设置都能改同一主题。 | 设置 → 外观修改，搜索只定位。演示工具与产品入口分开。 |
| 原型 · 权限 | 工具栏和命令面板都能凭空触发示例授权。`grantPermissionResult` 又把仅本次允许、允许当前代次都写为 `granted`。 | 由实际请求触发一次授权，仅本次决定在请求结束后失效。 |

仅打开同一页面的导航不重复计算。按次调节和滑杆共用同一亮度值，属于同一组控件。服务自启动策略与本次运行状态、保存目的地与保存回执也分别有独立含义。
