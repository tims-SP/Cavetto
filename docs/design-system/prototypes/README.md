# PR #167 界面入口清单

打开 [Cavetto Core 交互原型](cavetto-core-gui.html)。在 Home 点应用卡片，或在 Apps 选择“打开”。按 Ctrl / ⌘ + K 可以按中文名、OPML、WebDAV 或 RPC 方法名查找。Esc 返回应用列表。原型中的修改只保留在当前标签页，刷新后重置。

[Core 身份与执行边界](../../../crates/cavetto-core/src/lib.rs) · [全局功能地图](../../FEATURE_MAP.zh-CN.md#workspace) · [Foundation 工作区规范](../../product/features/FTR-ECO-002-foundation-workspace.md) · [开发控制面规范](../../specs/dev-runtime-control-plane.md)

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
| [视频播放](../../../crates/cavetto-host-video/src/player.rs) | 本地 MP4 或 WebM、播放、暂停、拖动进度、上一条、下一条 | 选择浏览器可解码的本地文件。内置样片只展示封面和播放列表切换。 |
| [字幕与远程媒体](../../../crates/cavetto-host-video/src/remote.rs) | 本地 SRT 或 WebVTT、模拟库字幕、添加远程视频、下载远程字幕、移除字幕、下载 WebVTT | 远程样例不发起网络连接。加载有效字幕后再载入格式错误的文件，应保留原字幕。 |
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
