# DevTools 控制面与实时介入规范

> **Status:** 现行架构与契约（合并原 `DEVTOOLS_ARCHITECTURE`、`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE`、`DEV_RUNTIME_DESIGN`、`LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN`、`REMOTE_DEBUGGING_DESIGN`；对应 `CTR-DEV-RUNTIME-DESIGN`、[`CTR-AGENT-OP-0.2`](../../schemas/dev-runtime/0.2/operation-result.schema.json)、`CTR-LIVE-DEV-0.1`、`CTR-INTERVENTION-0.1`、`CTR-APP-UPDATE-0.1`、`CTR-REMOTE-DEBUG`）。

## 系统位置与跨域耦合

- **分层归属**：`cavetto-control`（L1 共享契约）、`cavetto-runtime`（L3 本体运行时）、`cavetto-dev-mcp` / `cavetto-dev-cli` / `cavetto-test-sdk` / `@cavetto/test-sdk` / `@cavetto/devtools-redux`（L5 接入端）、`cavetto-dev-host` / `cavetto-dev-host-android`（L6 宿主）。
- **必须联检的邻居**：
  - 改 `LeaseRole` / `SessionState` / `UpdateManager` → 必须联检 [Runtime & Core](runtime-and-core.md)（[代次](runtime-and-core.md)替换与 [SpiderMonkey](runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) 调试状态失效）与 [Evidence、回放与测试](evidence-replay-and-testing.md)（操作回执与干预溯源入库）。
  - 改 UI 观察、点击或输入控制 → 必须联检 [Scene & Host](scene-and-host.md)（[`HostDriver`](../../crates/cavetto-runtime/src/protocol.rs::HostDriver) 与真窗口渲染一致性）。
- **核心代码符号**：[`CavettoRuntime`](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime)、[`SessionState`](../../crates/cavetto-runtime/src/session.rs::SessionState)、[`LeaseRole`](../../crates/cavetto-control/src/lib.rs::LeaseRole)、[`DebugPauseController`](../../crates/cavetto-runtime/src/debugger.rs::DebugPauseController)、[`InterventionScope`](../../crates/cavetto-runtime/src/intervention.rs::InterventionScope)、[`UpdateManager`](../../crates/cavetto-runtime/src/update.rs::UpdateManager)、[`HostDriver`](../../crates/cavetto-runtime/src/protocol.rs::HostDriver)、[`handle_mcp_jsonrpc`](../../crates/cavetto-dev-mcp/src/lib.rs::handle_mcp_jsonrpc)、[`CavettoTestClient`](../../crates/cavetto-test-sdk/src/lib.rs::CavettoTestClient)、[`operation-result.schema.json`](../../schemas/dev-runtime/0.2/operation-result.schema.json#/properties/operationId)。

---

## 1. 单一目标与单一控制面原则

- **唯一控制面**：`cavetto-dev` CLI、`cavetto-dev-mcp`（本地 stdio / 远程 Streamable HTTP）、`Cavetto Test SDK` 与人类预览 UI 必须共连同一个运行目标、同一个 [`CavettoRuntime`](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime) 协议、同一套租约与 [Evidence Store](evidence-replay-and-testing.md)；禁止在 TS 或各自客户端重建第二套选择器、Mock 引擎或时间线。
- **生命周期**。宿主通过 [RuntimeServices::open](../../crates/cavetto-runtime/src/lib.rs::RuntimeServices::open) 建立证据库、权限、网络与检查服务，再由 [CavettoRuntime::bind](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime::bind) 连接真实 HostDriver。应用 Core 继续管理应用身份、业务资源与生命周期。进程内操作无需 RPC 端口。
- **工具接入**。原生和 Web Bridge 按需[挂接控制服务](../../crates/cavetto-dev-host/src/control.rs::ControlOptions::bind)。传输层校验凭据，运行时裁决角色、租约和代次。断开控制服务不重建应用，也不重置租约。仅接入时发布 `rpc_url` 与 `mcp_url`。Web 的 `preview_url` 用于选择会话，控制凭据仅发往控制端点。
- **预览输入 ≠ Agent 控制**：地址栏/文件导入仅用于构造 Preview Target，DevTools 不变成文件管理器、通用 Shell 或任意外站浏览器。
- **宿主输入**。用 `host.input` 驱动真实 [Rune](rune-backend.md) 命中与窗口事件，按[输入证据规范](evidence-replay-and-testing.md)核对操作回执。直接调用 JS 或改变 [Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene) 只验证应用逻辑。
- 原生控制命令在窗口首次修改状态前检查本次请求的截止时间。`HOST_ACTION_EXPIRED` 表示超时已取消，窗口不会补执行该输入。`HOST_ACTION_RESULT_UNKNOWN` 表示窗口已接受操作，调用方尚未确认结果。两种情况都先重新观察当前代次和控件状态，禁止自动重放。真实用户的输入不使用控制命令的时限。
- **实测身份**。`session.status` 的 `data.target`、`debug.targets.list` 的每个目标、CLI `engine` 的 `data` 分开报告 `backend` 与 `execution_mode`。Rune 使用 `rune`。原生窗口、原生无窗口和浏览器 Worker 分别报告 `native-window`、`native-headless` 和 `web-wasi-worker`。无窗口测试不能代替窗口验收。标准套件 `cavetto-standard-suite/v2` 从目标读取这两项，命令行期望值只作断言。

#### 从工具清单发起查询

本地 stdio 和已认证的 HTTPS 客户端通过 `tools/list` 取得[同一份工具清单](../../crates/cavetto-dev-mcp/src/lib.rs::mcp_tools_manifest)。在源码根运行 `cargo run --locked -q -p cavetto-dev-mcp --example manifest` 也能离线查看其 `result`。先读取目标工具的 `inputSchema`，再用 `tools/call` 传入 `arguments`。例如，先用 `ui.observe` 找到当前界面中的控件，将示例中的 `save-note` 换成它的实际 ID。

~~~json
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ui.query","arguments":{"rootId":"save-note","maxDepth":0,"testId":"save-note","limit":1}}}
~~~

这里 `maxDepth: 0` 只查指定根节点。读取 `result.isError` 后再核对 `result.structuredContent.data.totalMatches` 和 `matches`。`testId` 与 `test_id` 是同一字段的两种拼写，选其一。若另外传入非空值的 `id`，查询按 `id` 匹配。

清单描述输入形状，运行时仍会按当前目标、角色和租约裁决每次操作。显式传入的有效 `leaseEpoch` 由 MCP 适配器放入请求信封。没有业务参数的工具也允许该字段。修改运行预算时，`runtime.budgets.set` 先校验整次提交，再一起应用，省略或传 `null` 的字段保留原值。可用 `runtime.budgets.get` 在失败后核对原预算。

### 1.1 Linux 与 Web Preview 并行开发

若 [Web Preview 启动页](../../platforms/web/cavetto-web-runtime.html)提示连接失败，请先确认本地预览进程仍在运行。提示 JavaScript 模块、Rune WebAssembly、SpiderMonkey WebAssembly 或 Worker 加载失败时，请检查开发包文件是否完整且版本匹配。修复后在原地址选择 **Try again**。同一地址只能有一个活动控制页，先关闭占用它的标签页再重试。页面出现背景或空画布时应用可能仍在启动，须等到应用内容绘制、预览控件启用后再操作。

在[仓库根目录](../../README.md#browser-development)运行 `npm run preview:web`，默认地址为 `http://127.0.0.1:8788/`。端口冲突时加 `-- --port=0`，再打开终端给出的本地地址。浏览器按源隔离 [Foundation](../../apps/foundation/app.tsx) 数据，换端口会进入另一份库。恢复订阅、收藏、布局或导出文件需回到原浏览器配置和原地址。开发机需支持跨源隔离、SharedArrayBuffer 和当前 Rune Web 渲染路径，应用依赖的 WASI Worker 与 Rune WASM 版本须匹配。兼容范围见 [Rune 后端规范](rune-backend.md)。

首次打开 Reader 会显示欢迎文章。依次选择 **Reader → Source → Open feed**，用浏览器文件选择器提供一个 UTF-8 的 `.xml`、`.rss` 或 `.atom` 文件。文件最大 2 MiB，需含 1 至 64 篇不同的文章，每篇导出后最大 256 KiB。[选择器](../../platforms/web/cavetto-local-file.js::chooseLocalFile)要求直接在页面操作。CLI 点击和回放没有文件授权。预览页将这次选择的内容交给同源的[本机解析器](../../crates/cavetto-dev-host/src/bin/cavetto-web-bridge/feed.rs)，不传路径、不访问订阅链接。浏览器在 Reader 的业务目录中保存文章副本，重启后直接读取副本。取消或解析失败会保留上次的内容。清除网站数据将删除此副本。

频道和文章标题各限 1024 个 Unicode 标量。通过 `--installation` 启动的签名套件仅凭原有 `article.read@1` 不能打开本机选择器，也不会加载预览工作区的私有订阅。

需要临时查看其他内容时，运行 `npm run preview:web -- --feed=/absolute/path/feed.xml`。解压后的 Web Preview 开发包也可用 `./start /absolute/path/feed.xml`。本次会话的 **Source** 标明 **Session feed**，不会替换默认订阅。下次启动省略文件参数即可恢复。可用[浏览器回归脚本](../../tools/e2e/run-web-reader.py)检查普通启动、指定文件、权限拒绝和重启读取。

**在工作台播放本地视频**。打开 **Files → Import a file…**，选择一个不超过 32 MiB 的 MP4、WebM 或 MKV。需要字幕时用同一入口再导入 UTF-8 的 SRT 或 WebVTT，限 512 KiB。进入 **Video → Add video**，选好字幕后按 **Load subtitles**，再在当前页面直接按 **Play**。导入会在本浏览器的 Home 保存一份副本。同名文件不会覆盖，不能直接打开网络视频地址。具体编码支持取决于随包解码器。损坏的字幕可单独替换或清除。

[工作台](../../platforms/web/cavetto-foundation.js)只向应用提供播放状态。[宿主播放器](../../platforms/web/cavetto-video.js)核对当前应用实例、画面代次和已绘制的 `video-output` 槽位，按实际裁剪区域显示视频，在对话框出现时隐藏视频平面。暂停、切换或退出视频页时保存进度，正常播放时约每五秒记录一次。切换浏览器标签页会停止播放，返回后可手动继续。关闭播放、代次替换、页面隐藏或会话被拒绝都会回收资源。直接关闭浏览器时，只能保证读回最后成功落盘的位置。

当前 Web Preview 包将 FFmpeg 静态链接到 `pkg/cavetto_video.wasm`。[解码 Worker](../../platforms/web/cavetto-video-worker.js)通过一次授予的只读 Blob 按偏移读入电影，不接收系统路径。WASI 环境为空，所有文件描述符与路径操作拒绝。[浏览器输出](../../platforms/web/cavetto-video-static.js)使用 Canvas 画面和 48 kHz 双声道 AudioContext。Worker 每次最多传回 16 个数据包，按可用画面队列和剩余字节提前结束。启动时为音频预留约 125 毫秒的缓冲，最多等待 250 毫秒。没有音频输出时按单调时钟继续画面，并对有音轨的影片明确提示静音。调试回执中的帧数、样本数和信号峰值只说明浏览器内部处理情况，不能证明扬声器可听。

定位按解码后的时间戳更新，[共享字幕解析器](../../crates/cavetto-host-video/src/captions.rs)按微秒求值，纯文本显示。打开影片时，若上次记录的进度已超过已知片长，从开头播放。播放中或暂停时按 **Forward 10s** 越过片尾，尝试显示末帧。若目标区间只有音轨，提示找不到画面并保留最近一次确认的进度。正常播放结束后才将进度归零。

从源码启动前配置 WASI SDK 35、GNU Make、Python 3.11 或更高版本及仓库要求的 Rust、Node 和 wasm-bindgen。首次[构建解码器](../../tools/build_media.py)需要获取固定版本的依赖，可预先执行 `python3 tools/build_media.py fetch`，然后用 `CAVETTO_MEDIA_OFFLINE=1 npm run preview:web` 复用本地缓存。分发时保留同目录中的 `cavetto_video.LICENSE.txt` 和 `cavetto_video.RELINK.txt`。检测到损坏或不匹配的解码模块时，修复完整开发包后再启动。只有启动时未带静态模块的开发环境可选择浏览器原生解码，该路径要求浏览器支持影片编码和逐帧回调。旧宿主缺少媒体槽位时只提供列表与位置记录。生产 Web 部署需另行验收。

如果上次构建中断、生成文件为空，或更新模板后发生 WASM 版本不匹配，先退出旧的预览进程，再在仓库根目录运行 `npm run preview:web -- --rebuild-wasm`，刷新原地址。此命令需要已配置的 Rust、WASI SDK、wasm-bindgen 和 Python 3.11 以上版本。[开发启动器](../../tools/dev-preview.mjs::preparePreview)按仓库互斥构建，在私有目录核对绑定、Worker、导入图、字体与宿主 ABI，再[发布整组资源](../../tools/rune_web_assets.py::publish_binding)。Linux 使用支持目录交换的文件系统时可一次切换。其他受支持的文件系统会保留上一版目录，中断后下次启动尝试恢复。发现输出树中的符号链接时会停止。不要把源文件放进生成目录 `pkg/snippets`。使用独立 SDK 时应更新整套开发工具，避免只替换一个 WASM 或脚本。

滚动命令要求页面在现有帧报告中提供 `scrollMeasurement` 版本 1。旧页面仍能继续执行其他支持的操作，尝试滚动时会收到 `UNSUPPORTED_CAPABILITY` 提示。调试桥会[比对实际帧和滚动回执](../../crates/cavetto-dev-host/src/bin/cavetto-web-bridge/scroll.rs::confirm)。缺少偏移、代次已变、目标不符或画面没有沿请求方向移动时，不能报告成功。方向约定与回归步骤见[输入和场景契约](scene-and-host.md)。

| 启动位置 | 原生会话文件 | Web 会话文件 |
| --- | --- | --- |
| 仓库根目录 | `.cavetto/runtime-ready.json` | `.cavetto/web-runtime-ready.json` |
| [独立 SDK 工程](../../packages/cavetto-sdk/README.md#连接本地开发工具) | `.cavetto/native-runtime-ready.json` | `.cavetto/web-runtime-ready.json` |

在独立工程中设置 `CAVETTO_DEV_HOME` 后，可在两个终端分别运行 `npm run dev` 和 `npm run dev -- --web`。两端使用同一个 `src/main.tsx`、`cavetto.json` 和调试构建，一端退出时只清理自己创建的会话文件。用第三个终端查看浏览器上运行的模板。

~~~sh
cli="$CAVETTO_DEV_HOME/bin/cavetto-dev"
ready=.cavetto/web-runtime-ready.json
"$cli" --ready-file "$ready" engine --expect spidermonkey
"$cli" --ready-file "$ready" app status
"$cli" --ready-file "$ready" source --id save-note
"$cli" --ready-file "$ready" query --id note-status
"$cli" --ready-file "$ready" trace --event host.input.dispatched --limit 10
~~~

- **重载与观察**。预览页的 Reload、文件监听器与 CLI 经同一 Runtime 协议申请控制租约并执行整包重载。另一控制者占用租约时，先查看 `status`，等待租约到期再试。独立工程的 `app reload` 从磁盘读取构建。用 `app update-reload --source-file dist/app.debug.js` 提交时，源码必须与所选项目已经校验的构建一致。宿主验证身份、声明、源码摘要和映射，Worker 的候选 Scene 通过宿主预检后才能替换当前 VM。编译失败或预检失败时保留原代次。新代次从已保存的数据恢复，内存中的未保存编辑会丢失。Web Preview 支持 CLI 源码映射查询，暂不提供 SpiderMonkey 作用域断点。
- **保存反馈**。启动器通过独立工程的子进程标准输入向 Linux 原生宿主和 Web Preview 单向发送构建失败、重载失败或重载成功。只有明确启用监听且宿主握手成功时才写入。Agent 通过只读 `app.status` 查询 [SDK 监听结果](../../packages/cavetto-sdk/README.md#连接本地开发工具)。每个结果只计一次，序号属于当前会话，手动重载不计入。运行版本来自宿主已激活的构建，可能在监听结果到达前变化。输入结束或无效时标记断开并保留上次结果。Web 顶栏使用同一状态，下一次监听重载成功后清除失败提示。反馈通道不传源码、路径和编译诊断，不能发起操作或改变租约、代次和运行时错误记录。
- **声明诊断**。只读 `capability.list` 的 `project` 取自宿主已激活的 SDK 构建，包含 `app_id`、`code_revision` 和 `declared`。没有已激活的 SDK 工程时返回 null。待激活的候选构建不改变结果。原生开发宿主连接 Inspector 时，候选实例须先交付可解析的首批诊断数据。读取诊断数据及处理其微任务时，候选实例仍不能写入应用存储。收集失败时保留旧实例、场景和声明，允许再次保存重载。即使代码版本相同，重新激活后声明也可能改变。注册表的 `permission_state` 只描述宿主权限，不能据此推断应用有权调用。见 [SDK 排查示例](../../packages/cavetto-sdk/README.md#连接本地开发工具)。
- **工程画面**。SDK 工程的 `app.status` 通过 `telemetry.project_frame` 给出同一画面的 `code_revision`、`generation`、`scene_revision` 和 `frame_seq`。CLI 的 `watch --after` 可加 `--expect-revision` 检查当前画面。`act` 搭配预期版本和结果时，在派发前后检查同一会话、目标环境与代次。画面证据限 Rune 绘制，系统呈现时间仍待测。详见 [SDK 操作说明](../../packages/cavetto-sdk/README.md#连接本地开发工具)。
  - Linux 调试宿主只为启用控制服务的 SDK 工程提供 `source: "linux"` 的画面。宿主以已验证并提交的调试包记录代次，与当前场景及绘制快照逐一核对。代次或快照不符、帧序号或场景修订号为空、布局缺失时返回 null。CLI 同时核对 Linux 调试会话、应用与宿主的代次。Linux 不提供 `browser_connected`。
  - Web Preview 按激活的调试包和下一次新场景绑定画面。只在浏览器已连接、Worker 就绪、代次一致且当前场景已绘制并有布局时提供。重载中或条件不满足时为 null。场景重置后即便节点与修订号相同，也需收到递增的浏览器帧序号。

- **控制命令的作用范围**。在 Linux 开发宿主和 Web Preview 中，`capability.list` 的 `permission_target: "runtime"` 表示注册表权限属于宿主运行时。`capability.grant`、`capability.revoke` 成功时返回同一字段。命令需要控制租约，只修改运行时权限，SDK 工程与内置应用各自的网关保持原状。不能通过附加应用 ID 切换目标。缺少该字段时需核对宿主版本。授权接受 `capabilityId` 和可选 `scope`，撤销接受 `capabilityId` 和可选布尔值 `osRevoke`。MCP 另可携带当前 `leaseEpoch`。未知选项会在修改权限前返回 `INVALID_ARGUMENT`。CLI 的 `cap grant` 默认持久化授权，无 scope 的直接 RPC 默认仅当前会话有效。
- **应用权限**。独立工程允许由 `storage.app`、`file.picker`、`notifications` 和 `clipboard` 组成的无重复列表，默认模板仅声明 `storage.app`。桌面通知和系统剪贴板 SDK 只向经用户授权的 Linux 已安装签名应用开放，开发工程不继承授权。宿主根据项目真实路径和应用 ID 分配开发数据目录，Web 部分位于用户状态根目录的 `cavetto-dev/web/projects`，与 Native 开发数据及已签名安装隔离。Worker 在预备阶段只可读取已声明的存储，激活后方可写入。每次调用经 Core 绑定的代次与 Gateway，应用无法自行指定目录、身份或授权。同一 ID 的权限声明在构建并成功重载后随新代次生效，变更 ID 需重启。Web Preview 的 SDK 存储依赖正在运行的本地 Bridge。
- **单次选择文件**。开发者可按 [SDK 示例](../../packages/cavetto-sdk/README.md) 声明 [`file.picker`](capability-and-platform.md)。宿主仅在直接激活当前按钮的同步回调中接受一次异步请求。`invoke`、`act`、调试求值和回放可以触发应用回调，但不能打开选择器。Web Preview 需要用户在当前页面中的真实操作、有效的浏览器激活状态及受信任的接收应用身份提示。Worker 首帧必须声明 `pickerProtocol: 1` 才能接收此操作。应用无法设置读取路径或跨代次恢复授权。用户选择的文件内容不得进入控制协议、历史日志或错误回执。
- **浏览器选择器诊断**。Web Preview 页面在工程选择器创建且 Worker 协议核对通过后，随工程激活请求上报 `pickerProtocol: 1`。只读 `app.status` 的 `telemetry.project_file_picker` 仅对已激活且声明 `file.picker` 的匹配报告给出 `app_id`、`code_revision`、`protocol: 1`、`activation: "user_gesture"`。无匹配报告时为 null。观察值描述上次激活，当前连接另查 `browser_connected`。上报不参与授权，不能代替手势，不携带选择状态、票据或文件内容。Linux 的原生对话框仍按 `capability.list` 和实际系统选择验证。
- **内置应用存储**。浏览器中的 Foundation 使用 OPFS 或 IndexedDB。Files 清理缓存时保留用户文件、业务数据与授权。指定 `storage cleanup --scope app_caches --app images` 时只清理图片应用的缓存。当前浏览器将八个内置应用共同挂载，单应用卸载和直接写到任意宿主目录会返回不支持。
- **运行边界**。预览服务只绑定开发机回环地址。页面凭据与 CLI 控制凭据分离，Worker 不接收页面凭据。测试专用的 `--enable-preview-tests` 仅开放受限的本地验证命令。验收应分别记录浏览器版本、绘制结果、实际输入和持久化结果。Web 正式部署还需单独验收。

在顶层预览页运行[订阅文件示例](../../packages/cavetto-sdk/README.md#打开本地订阅文件)时，[页面](../../platforms/web/cavetto-local-file.js::fileGesture)先显示开发工具核验的接收应用 ID 和读取范围，默认焦点在 **Cancel**。确认接收应用后选择 **Choose file…**，再用浏览器选择一份 RSS 或 Atom。[本机桥](../../crates/cavetto-dev-host/src/bin/cavetto-web-bridge/project/picker.rs)在内存中检查文件，并在交付前复核[单次授权](../../crates/cavetto-capability-gateway/src/file_dialog.rs::WebSelection)。桥不保存原文或路径。应用成功后收到文件的完整文本，请勿选择不应交给它的文件。

选定文件后，工程选择器的本地读取最多等待 6.5 秒；超时返回 `TIMEOUT` 并撤销该次选择。用户可重新发起选择，无需重开页面；旧读取迟到时不会交付内容或完成旧授权。此边界不缩短浏览器文件对话框的选择时间。可用 `python3 tools/e2e/run-web-preview-picker-read-recovery.py --out <独立证据目录>` 复验真实 Chromium 中的读取失败、超时、迟到与再选；该专项使用模拟桥回执，不代表完整 Preview 验收。

若提示 Worker 不支持选择器，请更新整套 Web Preview 开发包。用[独立工程测试](../../tools/e2e/run-web-picker.py)可复验授权、取消、格式拒绝和重载期间的隔离。测试通过 Chromium 文件选择接口传入本地文档，Linux 桌面另用系统文件选择器验收。

---

### 1.2 本地凭据与调试文件

默认桌面应用不附加控制服务。开发宿主启用监听时仅接受数字回环地址。未指定控制令牌时，宿主按会话生成随机凭据，保存在运行用户私有的发现目录，Linux 优先使用 `$XDG_RUNTIME_DIR/cavetto/targets`，没有桌面会话时使用 `$HOME/.cache/cavetto/run/targets`。项目的 ready 文件只含连接信息。CLI 与宿主须使用同一用户及运行目录，进程、会话、实例和地址一致时才能自动连接。宿主正常退出会清理自己的登记，旧实例不能撤销新实例的登记。

独立测试进程也可共同设置 `CAVETTO_DEV_RUNTIME_TOKEN`，只读客户端使用不同的 `CAVETTO_DEV_OBSERVER_TOKEN` 并显式申请 Observer。不得把凭据提交到项目、构建日志或目标描述。跨机器连接需明确指定可信的 HTTPS `--endpoint` 以及凭据。客户端不跟随重定向，ready 文件无权为客户端选择远程凭据目的地。

SDK 工程使用当前构建清单的源映射。查询源码可直接使用 `source --id save-note`。手动加载时先 `acquire`，再使用 `source --load-map ./dist/app.debug.js.map`。CLI 本地读取普通文件，远端的 `debug.sourcemap.load` 仅接受 `mapJson` 文本，需要 Controller 租约。若目标已绑定构建摘要，必须匹配当前映射。解析失败保留原映射，显式无映射的区间不指向相邻源码。单个映射上限 16 MiB，传输还受整个 RPC 请求 16 MiB 上限约束。

Agent 可以直接调用 MCP `ui.inspect_node`，例如传入 `{"publicId":"save-note"}`。CLI 对应 `inspect-node --id save-note`。两者在第一次检查时就读取当前组件归属。核对 `sceneRevision`、`source.activeCodeRevision` 和 `source.status` 后，读取 `source.matches[].projectSource`。其中 `path` 是 SDK 工程内的相对路径，`line` 从 1 开始，`ownerIndex` 是同一条结果内 `components` 的数组下标，从 0 开始。运行时从近到远查找 `src/` 下的 JS、JSX、TS 或 TSX 调用位置。没有合适的映射时该字段为 null。调试暂停且没有当前归属时仍可检查布局，此时 `source.reason` 为 `DEBUG_BUSY`。源码位置只用于导航，读取文件仍需独立授权。

`source.lookup` 和 CLI 的 `source` 在按节点查找时返回相同的 `matches`。用 `sourceFile` 和 `line` 反查，确认当前挂载的节点。重新打开弹窗后应重新查询节点，再通过有控制权的会话执行 `host.input` 并读回业务状态。只读观察者可检查位置和命中候选。Web Preview 的 SDK 工程也可在 Inspector 的 Tree 里选择控件，核对同一构建的路径与行号。可用[双端源码定位测试](../../tools/e2e/run-project-sources.py)复验。

调试组合控件时，`source --id zoom` 的 `components` 先列出直接创建控件的组件，再按距离列出父组件。可从中找到应用里调用 Slider 的 JSX。反向查询 `source --file src/main.tsx --line 24` 时，请把行号换成该 JSX 所在行。`instances` 只列出命中的组件，`sceneNodes` 还包括子组件创建的节点。两种查询都只关联当前应用仍挂载的节点。父链去重，最多追踪 128 层，遇到重复实例标识不猜测归属。版本过期时返回 `stale`，不把旧组件关联到新节点。详见[源码映射实现](../../crates/cavetto-runtime/src/sourcemap.rs)。

动态弹窗和列表可能在同一份源码中卸载并重新创建控件。首次查询已加载映射的 Scene 时，运行时按需读取应用当前的组件归属。后续查询仅复用同一份不可变 Scene 的结果。空的组件列表会替换旧内容。手动通过 `debug.sourcemap.load` 提供 `ownership` 时，以该表为准，直到重新加载映射或应用。切换过程中若视图尚未追上应用状态，或读取时应用又改变了界面，查询返回 `STALE_SCENE`，可等待目标绘制完成后重试。若暂停的目标尚未缓存当前组件表，先恢复执行再查。

#### 基准图与开发文件的目录边界

宿主在创建运行时时固定开发文件目录，默认使用当时的工作目录。需要缩小范围时，在**宿主进程**启动前把 `CAVETTO_DEV_GOLDEN_DIR` 设为已存在的绝对目录。禁止使用文件系统根目录。配置无效会拒绝文件操作，内存参数仍可用。Web Preview 解析路径的进程是开发机上的 Bridge。它无权通过这些参数访问浏览器用户的任意本地文件。

`golden.compare`、`golden.diff`、`golden.update`、按路径读取的 `capture.annotated` 和 `bundlePath` 需要 Controller 权限。只接受目录内相对路径或位于目录内的绝对路径。清单中的 `png_file` 则必须相对于清单目录。拒绝上级路径、符号链接、重解析点、硬链接和非常规文件。根目录在运行中被换名时，已打开的目录句柄不会切换到替换目录。文件上限分别为 JSON 清单 1 MiB、PNG 68 MiB、JS 或 MJS 构建包 16 MiB。像素上限为 16,777,216。相同输入只能指定路径或 Base64 中的一种，后者还受整个请求大小限制。

下例在开发宿主从仓库根目录启动且已授权的情况下对两份现有 PNG 做像素比较。可把 `--actual` 指向新生成的文件。两项相同时只验证文件读取和比较链路。

```sh
cavetto-dev golden diff \
  --expected tests/visual/settings/golden/linux/button-card.png \
  --actual tests/visual/settings/golden/linux/button-card.png
```

`golden compare --manifest <清单.json> --entry <名称>` 未传 `--actual` 时请求宿主绘制。原生 `offscreen_scene` 使用 Rune CPU 离屏渲染，Web `canvas_readback` 读取浏览器实际画布。两者都不能证明原生窗口已呈现。清单 `width`、`height` 指实际像素，`scale_factor` 用于反推逻辑尺寸。平台、尺寸、比例和清单指定的渲染器必须匹配。旧版 `linux-wgpu-headless` 基准仍须独立复核。传入的 PNG 一律标为 `provided_png`，其平台与渲染器来自调用者声明或当前会话默认值，不能证明文件生成环境。对比和更新回执的 `profileSource` 分别用 `caller`、`session_defaults`、`capture` 标明调用者提供、会话推定或宿主捕获。

更新前先核对差异，并显式运行 `golden update --manifest <清单.json> --entry <名称>`。已有 PNG 先归档到 Evidence Store，替换时再核对旧字节。新条目拒绝覆盖同名文件。单个文件原子发布，先创建 PNG 再更新清单。收到 `GOLDEN_PARTIAL_UPDATE` 时先检查两份文件，清单可能尚未引用新增 PNG。不要直接重试或自动批准基准。该目录需由可信开发者控制，外部编辑器应避免与更新同时写入。

`capture --mode window --out frame.png` 导出实际窗口帧。需要指定尺寸时使用 `--mode render`（别名 `offscreen`）或 `--mode annotated`。CLI 从 Evidence Store 取回图像，检查字节数、SHA-256、完整解码结果和实际宽高，再暂存 PNG 与同名 JSON 操作回执。拒绝覆盖无关的 JSON。两次文件替换中第二次失败时会返回非零状态，并提示先检查已发布的 PNG。

给 `golden diff` 或 `golden compare` 增加 `--out-diff <差异图.png>` 可将差异图另存到 CLI 所在机器。输出路径应与输入和基准图分开。严格比较发生回归时保留服务端的 `VISUAL_REGRESSION` 失败和证据引用。需要在本地分析差异时可显式指定 `--allow-mismatch`，仍应检查回执中的 `outcome.matched`。更新命令不生成差异图。

目录句柄实现覆盖 Unix 和 Windows。当前 Linux 已验证本地文件操作，Windows 仅执行交叉编译检查，macOS、iOS 与 Android 的实机路径行为待验证。缺少安全文件实现时返回 `UNSUPPORTED_CAPABILITY`。详见[运行时输入校验](../../crates/cavetto-runtime/src/fixtures.rs)与[基准图操作](../../crates/cavetto-runtime/src/golden.rs)。

存储操作仅作用于当前宿主，独立应用通过 [package 命令](../../crates/cavetto-dev-cli/README.md#签名与安装独立应用)管理。无选项的 `storage cleanup` 会清除所有缓存。指定 `--app` 时须配合 `--scope app_caches` 或 `--scope retained_app_sandbox`，后者仅用于明确删除卸载后保留的数据。Web Preview 不支持清理保留沙箱。合法的 `retained_app_sandbox` 和 `retained` 请求都返回 `UNSUPPORTED_CAPABILITY`，不会发送浏览器清理命令。

`storage export --dest DIRECTORY` 可追加 `--paths`，用逗号分隔 Home 下的相对文件路径。文件名含逗号时改用 `--path`，每个文件单独指定一次。两种写法不能混用。CLI 在查找会话前拒绝未知范围、额外参数、无效应用 ID、重复或无效路径。Runtime 对直接控制请求也会检查整组选项，任何一项无效就拒绝整次请求，不调用宿主。详见 [Linux 与 Web Preview 的存储回执](../evidence/rune-linux-2026-12-28/storage-control/report.json)。

## 2. 身份、生命周期与租约围栏（`Lease`）

严格区分互不混淆的四层生命周期：

1. **Runtime Process Instance**：单次宿主进程。
2. **Development Session（[`SessionState`](../../crates/cavetto-runtime/src/session.rs::SessionState)）**：逻辑开发会话，可跨越多次应用重载。
3. **App [Generation](runtime-and-core.md)**：单次 VM/宿主实例化身；**Full Reload** 必然产生新代次，旧代次句柄、暂停栈帧与定位器立即失效。
4. **Code / Module Revision**：同一代次内经安全验证的增量模块更新（HMR）；**绝不允许热更伪装成整包重载，也不允许激活中携带旧暂停栈帧**。

- **远程身份**：RPC 与 MCP 使用令牌对应的身份与权限上限。省略租约角色表示申请 Controller，Observer 凭据必须显式申请 Observer，不能通过省略角色或传入其他身份获得控制权。
- **租约与抢占（[`LeaseRole`](../../crates/cavetto-control/src/lib.rs::LeaseRole)）**：写操作（输入控制、干预、调试步进、更新）必须持有有效的 `Controller` / `Owner` 租约与匹配 `lease_epoch`；过期或被抢占的租约立刻 fail-closed 拒绝。
- **本地与远程安全边界**：调试/干预能力在 Release 默认关闭；高权限 JS 求值仅授予已认证的 `Controller`/`Owner` 会话，不授予 `Observer`，也不赋予绕过 OS 安全或未授权网络隔离的权利。

---

## 3. 检查、实时介入（Intervention）与热更新协议

- **检查只读默认 + 分页脱敏**：对象检查、Solid 适配器、[Redux](evidence-replay-and-testing.md) 状态（`@cavetto/devtools-redux`）默认只读、按页展开（[`ExpandPage`](../../crates/cavetto-runtime/src/inspector.rs::ExpandPage)）并自动脱敏密钥/Token。
- **状态修改优先级**：① 正常 Store Action → ② 已注册 `DebugProvider` 乐观并发写回（带修订号校验与读回值）→ ③ 授权 JS 求值；**所有干预（Fixture / Stub / Fake / Mock / Fault / 临时 JS 求值）必须记录 [`InterventionScope`](../../crates/cavetto-runtime/src/intervention.rs::InterventionScope) 与溯源**，若证据写入失败则拒绝执行，且不得把带干预的结果冒充正常用户路径。
- **应用更新协议（[`UpdateManager`](../../crates/cavetto-runtime/src/update.rs::UpdateManager)）**：先 `app update-validate`（校验格式/UTF-8/Digest 且不执行目标代码），再 `app update-reload` 启动候选 Worker；仅启动与首帧 Scene 事务均成功才切换当前代次，失败自动保留旧代次运行。

### 3.1 对象展开与变更历史

先用 `inspect catalog` 找模块，并可从模块摘要取得 `root_handle_id`；`inspect read <moduleId>` 返回 `data.value`，对象或数组可从其中的 `handle_id` 取得可展开句柄。`inspect expand <handleId>` 返回 `data.page`，其中 `total_items` 是当前句柄快照的条目总数，`offset` 是从零开始的首项位置，`limit` 是限制后的请求页长。省略参数时从第 0 项取 50 项；Runtime 将显式页长限制在 1–100。超过末尾得到空页。属性名与数组下标按句柄保存的快照分页，不随下一次模块发布重新定位。

```sh
cavetto-dev inspect expand h-current --offset 0 --limit 50
cavetto-dev inspect expand h-current --offset 50 --limit 50
```

同一句柄有 51 项时，两页分别包含第 0–49 项和第 50 项，没有重叠。CLI 的分页参数仅用于 `expand`。Test SDK 的兼容单参调用 `await sdk.inspectExpand(handleId)` 保留默认页；下一页用 `await sdk.inspectExpand(handleId, { offset: 50, limit: 50 })`。MCP `inspect.expand` 的 arguments 同样传 `handleId`、可选 `offset` 与 `limit`。这些字段接入同一 Runtime，不因工具接入而扩大读取权限。

句柄绑定创建时的代次。重载或卸载后重新读取模块以取得新句柄；旧代句柄必须拒绝，不能静默改指向新对象。每页继续脱敏敏感字段。长字符串只在完整 UTF-8 字符边界截取前缀，显示 `...(truncated)`，不会把中文字节切开。

`inspect history <moduleId>` 返回最近的变更记录。例如同代对象从 `{"keep": 1, "removed": 2}` 变为 `{"keep": 1}`，新记录的 `diff_keys` 包含 `removed`；删除本身也是差异。记录保存新值的既有投影，不把删除键解释为可写回请求。SDK/MCP 参数转发测试只证明接线；51 项跨页、脱敏与旧代拒绝由真实 Inspector 定向测试分别验证，不能用模拟响应代替实际页游标或宿主验收。

---

## 4. 远程暂停调试（[`DebugPauseController`](../../crates/cavetto-runtime/src/debugger.rs::DebugPauseController)）

- 原生 `cavetto-dev-host` 支持真实断点、暂停、单步、词法帧变量读写与暂停快照；**暂停一个应用不得阻塞其他独立应用实例或 [Dev Runtime](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime::new) 自身断开/恢复通道**。
- 断线重连后必须校验 `App Generation` 与 `Code Revision` 身份一致，绝不把新源码错位显示在旧栈帧上；Web/[WASI Worker](runtime-and-core.md#11-wasi-worker-调试边界ctr-spidermonkey-runtime) 暂停调试按 [Runtime & Core](runtime-and-core.md#11-wasi-worker-调试边界ctr-spidermonkey-runtime) 显式返回 [`UNSUPPORTED_CAPABILITY`](../../crates/cavetto-runtime/src/debugger.rs::DebugPauseController)。

### 4.1 控制者和暂停标识

原生作用域调试要求目标报告 `scope_debug_supported`。调试客户端先用 `session.lease.acquire` 取得 Controller 租约，后续写请求带上对应 `lease_epoch`。检查 `debug.pause` 的 `data.status`。收到 `accepted_pending` 后等待引擎停下，再查询 `debug.pause`。对同一次停止重复查询得到相同的 `data.pause.pause_id`。`unsupported` 表示目标无法暂停。只读检查当前停止可用 `debug.snapshot`，该操作不会中断运行中的目标。

`debug.step_over`、`debug.step_into`、`debug.step_out` 和 `debug.continue` 成功后，先前的暂停标识立即失效。若单步返回新的 `data.pause`，后续操作必须使用新标识。若为 `null`，当前轮次已越过最后一帧或正在运行。错误 `STALE_PAUSE` 表示停止已经改变或失效。`DEBUG_BUSY` 表示另一调试操作正在处理，请先确认该操作的结果。

`debug.detach` 释放暂停并清除当前目标的断点和单步钩子，不退出应用或释放会话控制租约。每次 RPC 都可以使用独立的 HTTP 连接，关闭单个连接不会触发 detach。控制服务停止时主动释放暂停。若客户端消失，目标在控制租约或单次暂停的 120 秒上限中较早的时刻自动释放。续租不能延长单次暂停的上限。只有实际等待调试命令的时间从 JS 执行计时中扣除，帧求值和恢复执行仍共用同一轮的预算。参见 [CLI 调试流程](../../crates/cavetto-dev-cli/README.md#使用原生作用域调试器)。
