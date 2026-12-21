# PR #167 界面入口与验收

[单文件交互原型](cavetto-core-gui.html) · [全局功能地图](../../FEATURE_MAP.zh-CN.md#workspace) · [Foundation 工作区](../../product/features/FTR-ECO-002-foundation-workspace.md) · [开发控制面](../../specs/dev-runtime-control-plane.md) · [旧版快照](../../evidence/CAVETTO_FEATURE_TREE_PR167.zh-CN.md)

下载 HTML 后用浏览器打开。页面不依赖 CDN。使用本机文件时，内容只在本标签页处理，刷新即重置。需要留存的编辑结果、书摘、回执文件和日志请先导出。浏览器可能限制剪贴板访问。

[原版数据对照](#records) · [平台导航与中央画布](#navigation) · [独立 MCP 页面与日志](#mcp) · [工作区](#workspace) · [单一操作与字幕](#single-action) · [控制台](#control) · [设计和来源](#references)

<a id="records"></a>
## 原版数据对照

对照 [初版](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/design-system/prototypes/cavetto-core-gui.html)、[改版前 HTML](https://github.com/tims-SP/Cavetto/blob/e57521ffe1d6afc135e83832bda3e2d4ac8e8462/docs/design-system/prototypes/cavetto-core-gui.html)和[平台导航版](https://github.com/tims-SP/Cavetto/blob/70d0cb9c1f71156c6bd151415119c7a52c72f23c/docs/design-system/prototypes/cavetto-core-gui.html)。同一条记录在工作台、独立页面和迷你窗口共用数据。原版样例与用户本次添加的记录分开标注。

| 位置 | 初始内容与验收 |
| --- | --- |
| Home → 运行概况 | 展示 JS 引擎、渲染后端、活跃和已安装数量、Server 端口。保留图书应用后为 2 个运行中、6 个已安装。启停和卸载后更新。 |
| Home → 暂存板 | 保留 brd-1 至 brd-3 的标题、时间、类型、置顶与短摘要。仅原始元数据可查，缺少正文的历史记录无法另存。主动添加文本后再试另存。 |
| Home → 最近任务 | 10:18 文档已保存，09:54 归档中断恢复，09:31 草稿已取消。点任意一条查详情。文件访问历史作为「最近打开」单独添加。 |
| Activity → 保存回执 | tsk-8841 与 tsk-8839 展示原有字节和 SHA-256 样例。恢复记录注明原保存归属未确认。tsk-8832 仍可查，未生成文件。仅当本次保存有实际内容时提供下载。 |
| Activity → 权限审计 | aud-1 至 aud-4 保留主体、代次、能力、决策和时间。切换代次时撤销旧授权，历史行仍引用旧代次。 |
| Apps → 已安装 | 保留英文原名、角色、版本、实例与代次。签名与更新显示 Staging Board 的 0.4.3-rc1 候选。 |
| Control → 运行时、界面检查、追踪、录制与回放 | 旧版租约、修订号、场景节点、因果链和虚拟时钟均标为示例。本次测量和事件另列。 |
| Settings → 存储与数据、服务与连接 | 系统 64 MB，原版五应用私有空间 86.2 MB（加入图书 4 MB 后初始为 90.2 MB），用户库 214.5 MB、42 项。另列本次保存数。允许来源按行编辑，初始为 https://127.0.0.1 和 https://localhost。 |

初始为深色。切换明暗、平台或画布布局不重置内容。此 HTML 不提供跨重启持久化，「恢复上次工作区」只在当前会话预览。后台服务、硬件与权限示例均不代表真实连接。

<a id="navigation"></a>
## 平台导航与中央画布

在右上角选择设备图标，可在同一次会话中切换平台。打开文件时也可在地址末尾加 `#mobile`、`#macos` 或 `#windows`。未指定时根据浏览器提供的系统信息选择预设，无法识别时宽屏使用 Web，600 CSS 像素以内使用手机。桌面缩窄时保留顶栏。

| 平台 | 导航与输入 | 如何验证 |
| --- | --- | --- |
| iPhone · iOS | 底部五个图文标签，顶部显示当前页面可用的返回或编辑操作。大标题、分组列表、底部弹窗及安全区留白。 | 从「控制」打开 MCP，切去「设置」后再点「控制」，应回到 MCP。点左上角返回开发控制台。再点当前标签可回到该标签首页。 |
| macOS | 居中分段顶栏，左侧前进和后退，右侧搜索。 | 用 `⌘ ,` 打开设置，`⌘ [` 后退，`⌘ ]` 前进，`⌘ K` 搜索。 |
| Windows | 左上返回，居中顶栏突出选中项，提供清晰的键盘焦点框。 | 用 `Alt + ←` 后退，`Alt + →` 前进，`Ctrl + K` 搜索。 |
| iPadOS、Web、电视、迷你窗口 | 平板沿用顶栏并扩大触控区域。Web 按可用宽度排列。迷你窗口独立展示暂存板、近期任务或控制服务状态。电视保留可见焦点。 | 在平板横竖屏之间切换。电视用方向键移动焦点、Enter 确认、Esc 返回。 |

桌面使用跨页面历史。iPhone 单独保存各标签的页面与滚动位置。两者共享工作画布、应用数据和 MCP 日志。系统标题栏、窗口管理、浏览器保留快捷键及手势由宿主处理。HTML 里的尺寸和操作测试仅覆盖原型，真实设备上的触控、辅助技术及系统快捷键仍需单独验收。

沿用[第一版框架](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/design-system/prototypes/cavetto-core-gui.html)的桌面胶囊顶栏、中央画布和手机底部导航。六个工作应用都归 Home。默认显示五张启动卡片，右侧暂存板点「展开」进入完整工作页。收起挂载面板后，暂存板回到卡片区。Apps 仅管理应用。

| 一级页面 | 画布内容 |
| --- | --- |
| Home | 启动工作应用、运行概况、最近任务与暂存板。收起暂存板后在应用区打开。 |
| Apps | 管理应用、安装代次、授权、更新、资源配额和外壳布局。 |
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

原型提供真实的本地文件解析与查询。连接测试、角色判断和日志中的演示数据均在页面内生成，不监听真实服务、不执行工具。工具注册、目标可用性与调用权限各有独立条件。真实执行由 [MCP 适配器](../../../crates/cavetto-dev-mcp/src/lib.rs)和 [CavettoRuntime](../../../crates/cavetto-runtime/src/lib.rs)负责。

### 导入示例

下面的三行可存成 UTF-8 `.jsonl`。也接受数组形式的 `.json`。每个文件最多 2 MiB、2,000 条。来源为本次演示时最多保留最近 500 条。

~~~jsonl
{"time":"10:24:08","method":"session.status","status":"ok","duration":12,"transport":"http"}
{"time":"10:24:12","method":"app.reload","status":"warn","transport":"http"}
{"time":"10:24:17","method":"ui.observe","status":"error","transport":"stdio"}
~~~

`time` 支持时分秒或 ISO 日期时间，`duration` 单位为毫秒。方法只保留已注册名称和已知协议事件，未知方法统一显示为「未识别的方法」。只带请求的 JSON-RPC 记录不能证明调用成功。缺失或无法判断的状态会标记为警告。

工具清单来自 [Rust 注册表](../../../crates/cavetto-dev-mcp/src/lib.rs)的 `mcp_tools_manifest`。角色判断来自[运行时](../../../crates/cavetto-runtime/src/lib.rs)的 `minimum_role`。原型传入空参数，`session.lease.acquire` 按默认 Controller 展示，实际请求取决于指定的角色。[生成器](../../../tools/feature_map.py)与[现行目录](../../FEATURE_MAP.zh-CN.md#registry-ftr-ifc-003)共用解析结果。[目录命令](../../../tools/docs_catalog.py) `python3 tools/docs_catalog.py --generate` 会同步 HTML 内的工具数组，`--check` 会阻止过期清单。查归属可用 `python3 tools/docs_catalog.py --trace "MCP 日志"`。

<a id="workspace"></a>
## 工作区操作清单

以下路径对应本 PR 的 HTML。正式应用由 [Foundation TSX](../../../apps/foundation/) 和 [宿主](../../../crates/cavetto-foundation-host/src/lib.rs)提供。正式控件与请求名称见[工作区操作](../../FEATURE_MAP.zh-CN.md#workspace)。

| 入口 | 操作 | 验收重点 |
| --- | --- | --- |
| 首页 → 编辑画布（iPhone 为「编辑」） | 添加订阅、文件、继续阅读、最近打开等模块，移动、调整尺寸、复制、显示、隐藏、移除、重置、导出和导入布局 | 应用入口固定保留。暂存板只挂载一份。预览后可放弃更改，完成编辑后可恢复上一版。 |
| 首页 → 继续阅读（可选） | 回到上次打开的书与页码 | 翻页后回到首页，进度随之更新。 |
| 应用管理 → 已安装 | 挂起、启动实例、查看身份与代次、激活更新、回滚、授权、撤销、设置内存和 CPU 配额、清理单应用缓存、分级卸载、重装 | 模拟状态和用量。切换代次使原授权失效。不会安装或删除真实文件。 |
| 应用管理 → 签名与更新、布局 | 查看发布者和签名示例、管理安装代次，切换标准、双面板、大字布局 | 宽屏双面板复用暂存板。签名展示不产生真实验证结论。 |
| [订阅阅读](../../../apps/foundation/feed-reader.tsx) | 来源、文章、正文三栏。可按来源或分组筛选，搜索、翻页、标记已读、离线保存、收集。支持本地 RSS、Atom、JSON Feed 和 OPML 预览、合并及导出 | 本地文档限 2 MiB，每次最多 64 篇。HTTPS 只登记地址，刷新失败保留缓存。收集时不切页。 |
| [图书](../../../apps/foundation/books.tsx) | 封面书架和阅读页。导入 TXT、Markdown、HTML、无加密 EPUB 文本，查看目录、翻页、搜索、调整排版、书签、高亮、笔记、书摘、朗读 | 文件限 16 MiB，EPUB 目录和正文合计解压限 8 MiB、最多 500 章。按选中书摘导出或暂存，移除时确认书名。朗读取决于系统能力。 |
| [图片库](../../../apps/foundation/images.tsx) | 缩略图、相册、搜索、收藏、隐藏、恢复、拍摄信息、亮度、旋转、镜像、黑白、正方形裁剪、还原、原图对比、PNG 导出 | 预览、编辑和导出指向同一张照片。编辑保留原图。隐藏只改变显示范围。 |
| [视频播放](../../../apps/foundation/video.tsx) | 本地 MP4 或 WebM、扫描目录、播放队列、连播、进度、倍速、音轨、[字幕](#single-action)、投屏 | 内置花朵短片可播放，两张风景封面演示切换。添加、扫描或选择设备不打断当前投屏。网络视频和投屏均为模拟，音轨与输出取决于浏览器支持。 |
| [文件](../../../crates/cavetto-host-files/src/dav.rs) | 位置、列表与预览三栏。会话资料库和模拟 WebDAV 支持目录、搜索、网格、导入、导出、复制、移动、改名、分享、删除、暂存引用 | 同名冲突不覆盖，非空目录不可删除。改名或移走后原引用提示失效。没有播放器控制。 |
| [暂存板](../../../apps/foundation/staging-board.tsx) | 输入、主动粘贴、检索、分类、置顶、移除、置顶文本导入导出、另存为 | 粘贴采集只接收主动粘贴的文本。隐藏或失焦停止。保存完成后在文件的文档或归档目录查看副本，在 Activity 查对应回执。 |
| 活动记录 | 查看进度、取消进行中的保存、查回执、下载副本、查看异常和权限审计 | 浏览器支持 Web Crypto 时计算保存内容的 SHA-256。模拟库回读内容并拒绝覆盖。无主动创建任务入口。 |
| 设置 | 通用、外观与交互、运行与资源、隐私与权限、存储与数据、服务与连接、关于与恢复 | 主题只在外观页修改。系统及全应用缓存只在存储页统一清理。 |
| 工具栏 | [平台导航](#navigation)、页面搜索、设备预览 | Ctrl / ⌘ + K 搜索，Ctrl / ⌘ + B 定位暂存板，Esc 退出当前弹窗或返回。快捷键受浏览器和系统保留键限制。 |

<a id="single-action"></a>
## 单一操作与字幕

**视频播放 → 选择字幕 → 选一个文件**。有字幕时同一个按钮显示「更换字幕」。可选择本地文件或 WebDAV 模拟库中的字幕。网址字幕使用内置样例，不发送网络请求。支持 SRT、WebVTT，最大 512 KiB。加载后可移除或单独导出 WebVTT。切换视频或退出选择器后旧读取失效。错误时间轴应保留旧字幕。更换字幕时不重建播放元素。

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

Server 管理服务、端口和远程模拟租约。运行时查看代次和设备信息。界面检查读取当前 DOM 尺寸。追踪导出只含本次原型操作。录制与回放可记录导航与操作类型、逐步查看、导入和导出。故障测试预览指定应用的超时、锁冲突和网络错误。真实录制证据按[回放与测试规范](../../specs/evidence-replay-and-testing.md)验收。

「平台与调试」展示与[运行时分发](../../../crates/cavetto-runtime/src/lib.rs)对应的本地样例。关闭 Server 禁用执行。原生示例暂停后才能查看作用域和变量。

| 组别 | 方法 |
| --- | --- |
| 平台 | `platform.providers`、`platform.environment`、`platform.permission.sync` |
| 调试 | `debug.status`、`debug.scopes`、`debug.variables` |
| 渲染 | `render.stats`、`render.set_blur_override` |
| 基准 | `bench.run_matched`，输入 1 至 240 步，未测量时延留空 |

<a id="references"></a>
## 设计和来源

单文件内嵌 [JSZip 3.10.1](https://github.com/Stuk/jszip/tree/v3.10.1) 读取 EPUB、[exifr 7.1.3](https://github.com/MikeKovarik/exifr) 读取照片元数据、[Lucide 0.468.0](https://lucide.dev/license) 图标、Unsplash 照片与 [MDN CC0 短片](https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.webm)。原图地址及许可文本见 HTML 文件末尾。所有资源随原型分发，运行时不从网络加载。

组件视觉依据仓库的 [shadcn/ui 参考基线](../../ui-kit/UPSTREAM_BASELINE.md)（base-nova）。按钮、卡片、列表、标签、开关、输入与对话框共用中性配色、细边框和焦点样式。保留单文件原生 HTML/CSS/JS，无需 React 或 Tailwind CDN。平台规范用于导航、输入、窗口和安全区。

按[跨平台设计原则](../PHILOSOPHY.md)保留共用工作画布和任务含义。手机沿用[早期原型](https://github.com/tims-SP/Cavetto/commit/e57521ffe1d6afc135e83832bda3e2d4ac8e8462)的底部导航位置，使用实色标签栏。桌面分别参考 [Apple 工具栏](https://developer.apple.com/design/human-interface-guidelines/toolbars)及 [Windows NavigationView](https://learn.microsoft.com/windows/apps/design/controls/navigationview) 的布局。保留 [Cavetto 品牌标志](../../brand/logo.md)、[焦点与键盘语义](../INTERACTION_MODEL.md)和[减弱动效](../MOTION.md)。圆角和强调色是原型的局部选择，正式 [P1 视觉语言](../VISUAL_LANGUAGE.md)及 [UI Kit](../../product/features/FTR-UIK-003-native-primitives.md) 令牌维持原定义。

- [已合并 #136](https://github.com/tims-SP/Cavetto/pull/136) 和 [#128](https://github.com/tims-SP/Cavetto/pull/128) 定义当前工作区和提供方。依据 [#64](https://github.com/tims-SP/Cavetto/issues/64) 排除退役桌面宿主的反向入口。
- [开放 #162](https://github.com/tims-SP/Cavetto/pull/162) 提供 Server、Web、Native 和回放候选方案。原型只采纳共享控制面、离线查看与权限区分。规划中的 166 个候选项不计为已实现功能。
- [#58](https://github.com/tims-SP/Cavetto/issues/58) 的真实跨进程任务、移动升级和多根撤权仍需平台验证。[#169](https://github.com/tims-SP/Cavetto/issues/169) 为交互研究，当前覆盖弹窗、焦点、键盘及窄屏检查。[#57](https://github.com/tims-SP/Cavetto/issues/57) 的真实调试结论需单独采证。
- [上次审查提交](https://github.com/tims-SP/Cavetto/commit/e57521ffe1d6afc135e83832bda3e2d4ac8e8462) 保留先前入口与审查依据。[目录校验](../../../tools/tests/test_feature_map.py)和[浏览器回归](../../../tools/tests/test_prototype.py)分别覆盖工具同步与实际点击。具备 Playwright 和 Chromium 时运行 `python3 -m unittest discover -s tools/tests -p 'test_prototype.py' -v`。
