# PR #167 界面入口与验收

[单文件交互原型](cavetto-core-gui.html) · [全局功能地图](../../FEATURE_MAP.zh-CN.md#workspace) · [Foundation 工作区](../../product/features/FTR-ECO-002-foundation-workspace.md) · [开发控制面](../../specs/dev-runtime-control-plane.md) · [旧版快照](../../evidence/CAVETTO_FEATURE_TREE_PR167.zh-CN.md)

下载 HTML 后用浏览器打开。页面不依赖 CDN。使用本机文件时，内容只在本标签页处理，刷新即重置。需要留存的编辑结果、书摘、回执文件和日志请先导出。浏览器可能限制剪贴板访问。

[平台导航与中央画布](#navigation) · [独立 MCP 页面与日志](#mcp) · [工作区](#workspace) · [单一操作与字幕](#single-action) · [控制台](#control) · [设计和来源](#references)

<a id="navigation"></a>
## 平台导航与中央画布

在右上角选择设备图标，可在同一次会话中切换平台。打开文件时也可在地址末尾加 `#mobile`、`#macos` 或 `#windows`。未指定时根据浏览器提供的系统信息选择预设，无法识别时宽屏使用 Web，600 CSS 像素以内使用手机。桌面缩窄时保留顶栏。

| 平台 | 导航与输入 | 如何验证 |
| --- | --- | --- |
| iPhone · iOS 18 风格 | 底部五个图文标签，顶部显示当前页面可用的返回或编辑操作。大标题、分组列表、底部弹窗及安全区留白。 | 从「控制」打开 MCP，切去「设置」后再点「控制」，应回到 MCP。点左上角返回开发控制台。再点当前标签可回到该标签首页。 |
| macOS 15 风格 | 居中分段顶栏，左侧前进和后退，右侧搜索。 | 用 `⌘ ,` 打开设置，`⌘ [` 后退，`⌘ ]` 前进，`⌘ K` 搜索。 |
| Windows 风格 | 左上返回，顶栏以短线标出选中项，使用矩形按钮、开关和键盘焦点框。 | 用 `Alt + ←` 后退，`Alt + →` 前进，`Ctrl + K` 搜索。 |
| iPadOS、Web、电视、迷你窗口 | 平板沿用顶栏并扩大触控区域。Web 和迷你窗口按可用宽度排列。电视保留可见焦点。 | 在平板横竖屏之间切换。电视用方向键移动焦点、Enter 确认、Esc 返回。 |

桌面使用跨页面历史。iPhone 单独保存各标签的页面与滚动位置。两者共享工作画布、应用数据和 MCP 日志。系统标题栏、窗口管理、浏览器保留快捷键及手势由宿主处理。HTML 里的尺寸和操作测试仅覆盖原型，真实设备上的触控、辅助技术及系统快捷键仍需单独验收。

原型暂用以下五项来验证页面分工，一级页面数量仍可讨论。

| 一级页面 | 画布内容 |
| --- | --- |
| Home | 常用应用、继续阅读、暂存板摘要、最近打开。可编辑首页模块。 |
| Apps | 从已安装列表直接打开应用，或进入管理页查看授权、更新和资源配额。 |
| Activity | 查看跨应用的任务进度、回执、异常与权限审计。 |
| Control | 管理当前服务、检查运行时、录制与回放。进入 [MCP 独立页](#mcp) 查看连接、工具与调用日志。 |
| Settings | 管理主题、资源、隐私、存储和服务自启动等偏好。 |

<a id="mcp"></a>
## MCP 页面与日志

桌面从顶栏 **Control → MCP** 进入独立页面。iPhone 在底部选择 **控制**，再点 **MCP**。所有 MCP 管理操作都在这个页面。还有一个共享的 Server 生命周期，归开发控制台管理。设置、迷你窗口和开发控制台中没有第二套 MCP 开关。搜索只定位页面。

| 区域 | 可以做什么 | 怎么验证 |
| --- | --- | --- |
| 连接状态 | 启停本地演示、测试连接 | 测试后出现 `initialize` 和 `tools/list`。关闭 Server 后 HTTP 测试产生失败记录，本地 stdio 仍可单独演示。 |
| 连接配置 | 切换本地 stdio 和 Streamable HTTP、查看和复制命令或端点、选择远程角色上限 | stdio 显示 `cavetto-dev mcp-stdio`。HTTP 地址跟随 Server 的示例端口。 |
| 工具目录 | 按组或名称查找工具，查看说明、角色要求和请求结构 | 选择 `app.reload`，在 HTTP Observer 下模拟权限检查。日志应显示缺少 Controller 权限。 |
| 连接与调用日志 | 在本次演示和导入文件之间切换、暂停列表更新、搜索、按结果筛选、打开详情 | 暂停更新后测试连接，继续更新时应看到新增记录。清空只影响选定来源，清空前需确认。 |
| 导入与导出 | 读取 JSON 数组或逐行 JSON，导出当前筛选结果 | 只导出可见记录，不带请求正文、令牌或原始参数。导入格式出错时保留上一次结果。 |

原型提供真实的本地文件解析与查询。连接测试、角色判断和日志中的演示数据均在页面内生成，不监听真实服务、不执行工具。工具注册、目标可用性与调用权限各有独立条件。真实执行由 [MCP 适配器](../../../crates/cavetto-dev-mcp/src/lib.rs)和 [Dev Runtime](../../../crates/cavetto-dev-runtime/src/lib.rs)负责。

### 导入示例

下面的三行可存成 UTF-8 `.jsonl`。也接受数组形式的 `.json`。每个文件最多 2 MiB、2,000 条。来源为本次演示时最多保留最近 500 条。

~~~jsonl
{"time":"10:24:08","method":"session.status","status":"ok","duration":12,"transport":"http"}
{"time":"10:24:12","method":"app.reload","status":"warn","transport":"http"}
{"time":"10:24:17","method":"ui.observe","status":"error","transport":"stdio"}
~~~

`time` 支持时分秒或 ISO 日期时间，`duration` 单位为毫秒。方法只保留已注册名称和已知协议事件，未知方法统一显示为「未识别的方法」。只带请求的 JSON-RPC 记录不能证明调用成功。缺失或无法判断的状态会标记为警告。

工具清单来自 [Rust 注册表](../../../crates/cavetto-dev-mcp/src/lib.rs)的 `mcp_tools_manifest` 与 `handle_mcp_jsonrpc` 中的 Controller 判断。[生成器](../../../tools/feature_map.py)与[现行目录](../../FEATURE_MAP.zh-CN.md#registry-ftr-ifc-003)共用解析结果。[目录命令](../../../tools/docs_catalog.py) `python3 tools/docs_catalog.py --generate` 会同步 HTML 内的工具数组，`--check` 会阻止过期清单。查归属可用 `python3 tools/docs_catalog.py --trace "MCP 日志"`。

<a id="workspace"></a>
## 工作区操作清单

以下路径对应本 PR 的 HTML。正式应用由 [Foundation TSX](../../../apps/foundation/) 和 [宿主](../../../crates/cavetto-foundation-host/src/lib.rs)提供。正式控件与请求名称见[工作区操作](../../FEATURE_MAP.zh-CN.md#workspace)。

| 入口 | 操作 | 验收重点 |
| --- | --- | --- |
| 首页 → 编辑首页（iPhone 为「编辑」） | 添加新闻、文件、运行概况面板，移动、放大、缩小、复制、显示、隐藏、移除、还原布局 | 隐藏后可以在编辑列表中恢复。还原布局保留应用数据。 |
| 首页 → 继续阅读 | 回到上次打开的书与页码 | 翻页后回到首页，进度随之更新。 |
| 应用管理 → 已安装 | 打开、挂起、启动、查看身份与代次、激活更新、回滚、授权、撤销、设置内存和 CPU 配额、清理单应用缓存、分级卸载、重装 | 模拟状态和用量。切换代次使原授权失效。不会安装或删除真实文件。 |
| 应用管理 → 签名与更新、布局 | 查看发布者和签名示例、管理安装代次，切换标准、双面板、大字布局 | 宽屏双面板复用暂存板摘要。签名展示不产生真实验证结论。 |
| [订阅阅读](../../../apps/foundation/feed-reader.tsx) | 打开本地 RSS、Atom、JSON Feed，查看阅读进度、前后篇、翻页、加入暂存板、导入 OPML、预览、取消、去重合并、导出 | 本地文档限 2 MiB、64 篇，单篇导出文本限 256 KiB。收藏保留阅读位置。订阅按 HTTPS 地址去重，最多 32 项，示例文章不依赖在线抓取。 |
| [图书](../../../apps/foundation/books.tsx) | 导入 TXT、Markdown，选择图书、翻页、添加或取消书签、跳转书签、保存选区或整页、逐条导出 Markdown 书摘、移除指定图书 | 导出第二条时检查正文。书架移除前核对书名。HTML 不解析 EPUB。 |
| [图片库](../../../apps/foundation/images.tsx) | 导入、选图、旋转、镜像、黑白、方形裁剪、亮度、还原亮度、收藏、筛选、标记 picked、隐藏、恢复、移除、PNG 导出 | 预览即编辑对象。导出包含编辑，原文件不变。 |
| [视频播放](../../../apps/foundation/video.tsx) | 追加本地 MP4、WebM 或远程样片，选择播放项、播放、暂停、拖动、前后十秒、上一条、下一条、移除、[字幕](#single-action)、模拟投屏 | 添加不打断当前播放。投屏中扫描不会清掉连接，先停止再切换接收端或视频。样片仅展示封面。 |
| [文件](../../../crates/cavetto-host-files/src/dav.rs) | 模拟 WebDAV 目录、上级、新建、预览、上传、下载、复制、移动、重命名、删除 | 同名拒绝覆盖，只能删除空目录。无播放器控制。 |
| [暂存板](../../../apps/foundation/staging-board.tsx) | 输入笔记、主动粘贴、查看、置顶、取消置顶、移除、另存到文档或归档 | 在当前页选择目的地，已有保存任务时拒绝覆盖任务。 |
| 活动记录 | 查看进度、取消进行中的保存、查回执、下载副本、查看异常和权限审计 | 浏览器支持 Web Crypto 时计算保存内容的 SHA-256。模拟库回读内容并拒绝覆盖。无主动创建任务入口。 |
| 设置 | 通用、外观与交互、运行与资源、隐私与权限、存储与数据、服务与连接、关于与恢复 | 主题只在外观页修改。系统及全应用缓存只在存储页统一清理。 |
| 工具栏 | [平台导航](#navigation)、页面搜索、设备预览 | Ctrl / ⌘ + K 搜索，Ctrl / ⌘ + B 定位暂存板，Esc 退出当前弹窗或返回。快捷键受浏览器和系统保留键限制。 |

<a id="single-action"></a>
## 单一操作与字幕

**视频播放 → 选择字幕 → 选一个文件**。有字幕时同一个按钮显示「更换字幕」。本地文件和 WebDAV 模拟库均为来源。支持 SRT、WebVTT，最大 512 KiB。加载后可移除或单独导出 WebVTT。切换视频或退出选择器后旧读取失效。错误时间轴应保留旧字幕。更换字幕时不重建播放元素。

[文件服务](../../../crates/cavetto-host-files/src/dav.rs)的 `can_send_subtitles` 只检查文件是否符合读取条件，`subtitles` 按版本读取字节。旧快照第 3、5 节中的反向流程不适用于当前界面。

[阅读与受控保存契约](../../product/features/FTR-ECO-003-article-save.md)要求正式宿主做独立回读和持久化校验，HTML 的内存副本只能验证界面流程。

### 上次审查的 14 项

| 项目 | HTML 中的处理 | 正式应用的差异 |
| --- | --- | --- |
| 01 全局清理 | 设置统一管理，应用详情只清理当前应用 | [文件管理器](../../../apps/foundation/file-manager.tsx)仍有全局清理按钮。 |
| 02 收藏跳转 | 只给出收藏反馈 | 非双面板下[原生宿主](../../../crates/cavetto-foundation-host/src/lib.rs)和 [Web 桥接](../../../platforms/web/cavetto-foundation.js)仍会跳到暂存板。 |
| 03 另存跳转 | 就地选择目的地 | 原生和 Web 仍切换到文件管理器。 |
| 04 删除图书 | 书架指定条目确认 | 正式代码仍删除候选书。 |
| 05 导出书摘 | 按具体条目导出 | 正式代码仍传入索引零。 |
| 06 视频前后切换 | 播放列表直接选择，仅一组切换按钮 | 正式视频仍有候选和播放两套选择，字幕只提交内置文本校验。 |
| 07 图片选择 | 直接编辑当前图片 | 正式图库仍保留 Select。 |
| 08 扫描设备 | 只更新设备列表 | 模拟接收端，不传输媒体。 |
| 09 添加视频 | 只加入播放列表 | 原型内可用本地可解码视频验收。 |
| 10 保存任务 | 只从所选内容发起 | 模拟任务，无跨进程持久化。 |
| 11 Server | 开发控制台负责本次启停，设置负责自启动偏好 | 真实执行见[控制面规范](../../specs/dev-runtime-control-plane.md)。 |
| 12 MCP | 独立页统一管理，含日志 | 注册表来自 Rust，连接与授权为模拟。 |
| 13 主题 | 唯一切换入口在设置 | 只改变原型。 |
| 14 授权 | 去掉无上下文的弹窗快捷键，单次与代次授权分别记录 | 真实安全边界见[能力与平台规范](../../specs/capability-and-platform.md)。 |

<a id="control"></a>
## 开发控制台

Server 管理服务、端口和远程模拟租约。运行时查看代次和设备信息。界面检查读取当前 DOM 尺寸。追踪仅展示原型界面操作。录制与回放可记录导航与操作类型、逐步查看、导入和导出。故障测试预览指定应用的超时、锁冲突和网络错误。真实录制证据按[回放与测试规范](../../specs/evidence-replay-and-testing.md)验收。

「平台与调试」展示与[运行时分发](../../../crates/cavetto-dev-runtime/src/lib.rs)对应的本地样例。关闭 Server 禁用执行。原生示例暂停后才能查看作用域和变量。

| 组别 | 方法 |
| --- | --- |
| 平台 | `platform.providers`、`platform.environment`、`platform.permission.sync` |
| 调试 | `debug.status`、`debug.scopes`、`debug.variables` |
| 渲染 | `render.stats`、`render.set_blur_override` |
| 基准 | `bench.run_matched`，输入 1 至 240 步，未测量时延留空 |

<a id="references"></a>
## 设计和来源

按[跨平台设计原则](../PHILOSOPHY.md)保留共用工作画布和任务含义。手机沿用[早期原型](https://github.com/tims-SP/Cavetto/commit/e57521ffe1d6afc135e83832bda3e2d4ac8e8462)的底部导航位置，使用实色标签栏。桌面分别参考 [Apple 工具栏](https://developer.apple.com/design/human-interface-guidelines/toolbars)及 [Windows NavigationView](https://learn.microsoft.com/windows/apps/design/controls/navigationview) 的布局。保留 [Cavetto 品牌标志](../../brand/logo.md)、[焦点与键盘语义](../INTERACTION_MODEL.md)和[减弱动效](../MOTION.md)。圆角和强调色是原型的局部选择，正式 [P1 视觉语言](../VISUAL_LANGUAGE.md)及 [UI Kit](../../product/features/FTR-UIK-003-native-primitives.md) 令牌维持原定义。

- [已合并 #136](https://github.com/tims-SP/Cavetto/pull/136) 和 [#128](https://github.com/tims-SP/Cavetto/pull/128) 定义当前工作区和提供方。依据 [#64](https://github.com/tims-SP/Cavetto/issues/64) 排除退役桌面宿主的反向入口。
- [开放 #162](https://github.com/tims-SP/Cavetto/pull/162) 提供 Server、Web、Native 和回放候选方案。原型只采纳共享控制面、离线查看与权限区分。规划中的 166 个候选项不计为已实现功能。
- [#58](https://github.com/tims-SP/Cavetto/issues/58) 的真实跨进程任务、移动升级和多根撤权仍需平台验证。[#169](https://github.com/tims-SP/Cavetto/issues/169) 为交互研究，当前覆盖弹窗、焦点、键盘及窄屏检查。[#57](https://github.com/tims-SP/Cavetto/issues/57) 的真实调试结论需单独采证。
- [上次审查提交](https://github.com/tims-SP/Cavetto/commit/e57521ffe1d6afc135e83832bda3e2d4ac8e8462) 保留先前入口与审查依据。[目录校验](../../../tools/tests/test_feature_map.py)和[浏览器回归](../../../tools/tests/test_prototype.py)分别覆盖工具同步与实际点击。具备 Playwright 和 Chromium 时运行 `python3 -m unittest discover -s tools/tests -p 'test_prototype.py' -v`。
