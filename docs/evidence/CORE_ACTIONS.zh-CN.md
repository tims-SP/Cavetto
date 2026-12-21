# #48 本体跨平台验收与运行包

> 复核历史证据时，以下两个四应用运行使用 `--historical four-apps`。八应用迁移后、桌面 Deck 验证加入前的归档（如 [运行 50422323009](https://github.com/tims-SP/Cavetto/actions/runs/50422323009)）使用 `--historical eight-apps`。两种复核都在输出中标注历史格式。当前验收省略该参数，逐次核对 Web 八个实例、Reader 动效和桌面 Deck 的输入与截图。下载后应先对照 GitHub 公布的 SHA-256，离线复核只检查包内记录。

> **Status:** 验证证据快照（修订范围限定）；现行功能与验收状态以 [产品目录](../product/catalog.json) 和架构总览为准。

本次以 [#48 的 C0–C6 计划](../specs/runtime-and-core.md) 为主线，在 [独立分支](https://github.com/tims-SP/Cavetto/tree/codex/core-spidermonkey-48) 开发。先前的[PR 关系](CORE_VERIFICATION.zh-CN.md#pr-关系与实现范围)、[本地验证方法](CORE_VERIFICATION.zh-CN.md)和[移动系统测试方法](CORE_MOBILE_VERIFICATION.zh-CN.md)保留原始测试上下文。历史 PR 评审索引来自 #49。

## 主干更新后的开发版

已将 #48 的本体流程与主干 [`662f363`](https://github.com/tims-SP/Cavetto/commit/662f363f8fb4d523d141d201b8008d5411a5272b) 中的 #50 调试工具、Host 响应性改动和原生工作区集成。默认的桌面、移动端与 Web 开发入口使用 SpiderMonkey。[本次验收](https://github.com/tims-SP/Cavetto/actions/runs/49040846158) 的六个平台均使用同一提交，六份验收 ZIP 与开发包均已核对 GitHub 提供的 SHA-256。可在[验收摘要](core-integrated.json)核对平台、引擎版本、校验值和作业编号。

| 目标 | 版本 | Dev CLI 输入 | 画面 | 核对引擎的启动次数 | 开发包 | 验收证据 |
|---|---|---:|---:|---:|---|---|
| [Linux](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/job/150846647243) | [`25a4d04`](https://github.com/tims-SP/Cavetto/commit/25a4d04feafe5861e495abb25c4507be88dfc505) | 173 | 46 | 10 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16645496838) | [原始 ZIP](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16644909679) |
| [Windows](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/job/150846647281) | [`25a4d04`](https://github.com/tims-SP/Cavetto/commit/25a4d04feafe5861e495abb25c4507be88dfc505) | 143 | 37 | 8 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16645766746) | [原始 ZIP](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16645951110) |
| [macOS](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/job/150846647273) | [`25a4d04`](https://github.com/tims-SP/Cavetto/commit/25a4d04feafe5861e495abb25c4507be88dfc505) | 143 | 37 | 8 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16646115857) | [原始 ZIP](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16645193446) |
| [Android 模拟器](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/job/150846647249) | [`25a4d04`](https://github.com/tims-SP/Cavetto/commit/25a4d04feafe5861e495abb25c4507be88dfc505) | 30 | 9 | 2 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16644419673) | [原始 ZIP](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16645331209) |
| [iOS 模拟器](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/job/150846647228) | [`25a4d04`](https://github.com/tims-SP/Cavetto/commit/25a4d04feafe5861e495abb25c4507be88dfc505) | 30 | 9 | 2 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16645384758) | [原始 ZIP](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16645588286) |
| [Web](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/job/150846647232) | [`25a4d04`](https://github.com/tims-SP/Cavetto/commit/25a4d04feafe5861e495abb25c4507be88dfc505) | 253 | 71 | 24 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16646155483) | [原始 ZIP](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/artifacts/16645467178) |
| 合计 | | 772 | 209 | 54 | | |

Foundation 业务用例每次启动成功后，`cavetto-dev engine --expect spidermonkey` 与 `debug targets` 报告同一目标，实测版本为 JavaScript-C153.9.0。Web 还比对浏览器 Worker 报告。启动次数不含回放、组件窗口和故障注入时未能启动的候选版本。输入次数不含独立的系统按键、系统切换与原生工作区测试。

签名版的升级、故障恢复、回滚、保留数据卸载与重装覆盖三个桌面系统和 Chromium、Firefox、WebKit。三个浏览器的保存后端依次为 OPFS、OPFS、IndexedDB。移动端验证内嵌应用的两次启动、订阅、暂存、选择位置、等待与取消、保存重试、冲突和文件回读。每个移动端读回 194 字节。Android 还通过 adb 点击、切后台并旋转。iOS 在 Simulator 上切换到设置再返回，产品界面操作由 Dev CLI 驱动。

### 移动端启动测量

| 测试设备 | 首次启动到 Reader 可查询 | 第 2 次启动到 Reader 可查询 | 两次独立的动画查询耗时 |
|---|---:|---:|---:|
| Android 35 x86_64 模拟器 | 6.475 秒 | 5.669 秒 | 3.843、3.814 秒 |
| iOS 18.5 ARM64 模拟器 | 182.446 秒 | 4.062 秒 | 0.380、0.321 秒 |

两次启动均为冷启动。计时从测试程序请求启动开始，包含系统启动命令、进程初始化和探针访问。动画查询在 Reader 可查询后单独计时，四次均未超时。[iOS 作业](https://github.com/tims-SP/Cavetto/actions/runs/49040846158/job/150846647228) 的两次冷启动进程号分别为 34414 和 39333。首次耗时异常长，与第二次相差约 178 秒。单次运行无法将这段时间归因于模拟器、启动命令或应用自身，仍需后续定位和真机测试。

### 动画与输入响应

三种桌面系统与 Chromium 各执行 54 次 UI Kit 输入，覆盖 10 组浮层、共享元素、弹簧、重新挂载和动画时间线。六个平台均验证 180 毫秒的导航过渡在 90 毫秒处连续反向。实测反向时刻和后续采样见各包的 `motion.json`。

| 动作 | 宽度（逻辑像素） |
|---|---:|
| 从 110 开始运行 320 毫秒 | 150 |
| 暂停后再推进 640 毫秒 | 150 |
| 恢复后推进 240 毫秒 | 180 |
| 结束后再取消 | 260 |
| 重新播放 360 毫秒 | 155 |
| 在运行中取消 | 110 |

Linux 作业还在 GPUI 测试窗口核对了 JavaScript 忙碌期间的文字输入与滚动。分别让 SpiderMonkey 忙碌 100 毫秒和 500 毫秒，要求输入生效、首条可见记录前移，且测量区间完整落在实际 JS 执行区间内。两次从模拟点击到本地文字生效的耗时分别为 5.886 和 5.018 毫秒。详见 Linux 证据包中的 `overlap.txt`。独立的 Linux 原生工作区验证了六组窗口流程。视频在私有 Xvfb 中调用真实 mpv 并指定 X11 输出，检查解码画面、字幕、暂停、进度保存、跨进程续播、队列切换与清空。

### 集成期间的失败与修复

- [首轮集成](https://github.com/tims-SP/Cavetto/actions/runs/49035039299) 中，Linux、macOS 和 Web 在已完成的动画收到取消后保持 260，旧测试期待 110。现分别播放两次以验证主干的单一终态约定和播放中取消。Windows 另修正了仅在 Unix 使用的模块导入。
- [默认引擎切换](https://github.com/tims-SP/Cavetto/actions/runs/49036045576) 后，Linux 出现测试结束时引擎清理问题。关闭时等待运行时所有者退出。共享元素的测试改为同时挂载源和目标，检查中间宽度并保留截图。
- [移动端首次复测](https://github.com/tims-SP/Cavetto/actions/runs/49037694627) 时，Android 能读取布局，但切换动画时钟超时。现在先执行只读的 `motion snapshot`，仅在读操作超时时有限重试。iOS 曾在 `simctl launch` 等待 180 秒后超时。该轮 Linux 抓取已销毁的 mpv 窗口时阻塞，保留日志后终止了该过期作业。
- [Linux 和浏览器复测](https://github.com/tims-SP/Cavetto/actions/runs/49039192818) 加入 Noto CJK 与浏览器字体回退，防止测试文章中的中文显示为连续空框。该作业的 Linux 播放器抓帧仍遇到失效窗口，随后对 Xvfb 使用固定 X11 输出并保留抓帧超时检查。应用默认的视频输出设置未变。
- [移动端与 Linux 再次验证](https://github.com/tims-SP/Cavetto/actions/runs/49038775546) 中，iOS 模拟器首次启动命令再次超时。现在只重启本次创建的测试模拟器，用文件收集 `simctl` 的进程号，分别要求冷启动更换进程和后台返回保留进程。Linux 的 [X11 复验](https://github.com/tims-SP/Cavetto/actions/runs/49040152195) 跑通了六项原生操作。高负载下的本地追加验证还暴露了文件列表与工作区刷新竞态。现将取消按钮放在保存进度旁边，保持下方文件名与保存按钮位置稳定，测试等列表名称绘制后再点击，并在应用重启间保留私有的 X Server。

### 本地复核

Linux 的本地编译版和 Chromium 156 各执行了 34 次签名流程输入、12 张截图和 5 次引擎检查，分别从本地文件系统与 OPFS 读回同一份 79 字节文件。测试会故意在候选版本中触发 `trial-boot-failure`，随后验证原版本恢复。单独的 #50 Linux 调试探针完成 54 次 CLI 调用，使用系统 mozjs 128。该探针不计入上表。

本地的 95 项 Python 测试与 39 项原生桌面 Rust 测试通过。后者含需要 ffmpeg、mpv 及 HTTPS 的两项显式测试。使用仓库指定的 DejaVu 配置复核了渲染参考图，保留原有基准。Dev Runtime、CLI、MCP、GPUI 渲染器合计 52 项通过，另行通过 1 项 Vulkan 缩略图压力测试。工作区的六项原生窗口流程用同一二进制复验。文件列表曾在与 Web 构建并发时抓帧超时。停止并发编译后重跑六组并限制 ImageMagick 线程，全部通过。

从带空格的临时目录解压并启动 Linux 包，Foundation 和 UI Kit 两个窗口分别通过 Dev CLI 报告引擎身份，并核验了文章标题和组件栏的有效宽度。独立工作区在固定等待 6 秒时曾抓到空白画面，改为核对标题栏已绘制，另一次运行在窗口出现 8.71 秒后测得有效画面，尺寸为 1200 × 800。此时间来自软件渲染环境的单次采样。Web 开发包也在独立目录启动，验证了跨来源隔离响应头、两个 WebAssembly 模块摘要和 Chromium 中四个 SpiderMonkey 实例的首帧。

### 如何复查

从证据总包根目录运行。将 `REPO` 改为对应的源码目录，Python 需安装 Pillow。以下命令只选取上表中的作业。证据总包也保留了此前失败或取消的运行。

```sh
REPO=/path/to/Cavetto
python3 "$REPO/tools/verify_core_targets.py" --historical four-apps --require-identity --all --revision 25a4d04feafe5861e495abb25c4507be88dfc505 \
  actions/49040846158/core-linux-25a4d04feafe5861e495abb25c4507be88dfc505.zip \
  actions/49040846158/core-windows-25a4d04feafe5861e495abb25c4507be88dfc505.zip \
  actions/49040846158/core-macos-25a4d04feafe5861e495abb25c4507be88dfc505.zip \
  actions/49040846158/core-android-emulator-25a4d04feafe5861e495abb25c4507be88dfc505.zip \
  actions/49040846158/core-ios-simulator-25a4d04feafe5861e495abb25c4507be88dfc505.zip \
  actions/49040846158/core-web-25a4d04feafe5861e495abb25c4507be88dfc505.zip
```

以上是可信开发环境的结果。移动端为模拟器，未做真机签名、功耗、物理屏幕呈现延迟或商店发布验证。原生 Rust 工作区单独在 Linux 运行。移动端签名分发、完整 VM 快照回放和真实应用的暂停帧调试仍需后续验证。

## 首次六端验收

[运行 49032319243](https://github.com/tims-SP/Cavetto/actions/runs/49032319243) 的 6 个目标均通过。检出的提交是 [`ebc9701`](https://github.com/tims-SP/Cavetto/commit/ebc970199894ac73ac6b83320485661923244258)，基线为 `68883c6`。6 份 ZIP 与 GitHub 提供的 SHA-256 一致。[结构化结果](core-actions.json)包含作业、开发包与证据编号、摘要和计数。

| 作业 | Host 输入次数 | 业务与组件截图 | 开发包 |
|---|---:|---:|---|
| [linux](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/job/150819013234) | 171 | 45 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/artifacts/16641368820) |
| [windows](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/job/150819013105) | 141 | 36 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/artifacts/16641524826) |
| [macos](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/job/150819013040) | 141 | 36 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/artifacts/16642157026) |
| [android-emulator](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/job/150819013036) | 30 | 9 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/artifacts/16641588509) |
| [ios-simulator](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/job/150819013049) | 30 | 9 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/artifacts/16642516007) |
| [web](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/job/150819013061) | 251 | 70 | [下载](https://github.com/tims-SP/Cavetto/actions/runs/49032319243/artifacts/16642257688) |
| 合计 | 764 | 205 | |

计数只包括可对照报告的 Dev CLI 操作，录制与重放各计一次。单独的系统按键、滚动、Android 系统点击和生命周期截图不计入。三端桌面各执行 34 次签名应用输入、21 次文章引用输入、34 次录制及重放输入、52 次组件输入。Linux 加跑 320 × 568 的 30 次窄窗输入。三种浏览器分别执行签名与文章引用用例，Chromium 另跑回放和组件测试。移动端为两次冷启动，分别有 30 次输入。

- 移动端两个系统均重新读出 194 字节文件。Android 35 x86_64 的两次启动至探针为 4,763 和 4,242 ms。另由 adb 按真实坐标点击下一篇与上一篇，切后台返回，布局在 411.43 与 868.57 逻辑像素之间切换并恢复。iOS 模拟器使用 Xcode 16.4 和 iOS 18.5 SDK，检查 ARM64 Simulator 二进制与无 JIT 编译开关。两次启动至探针为 12,082 和 5,593 ms。切到系统设置再返回，进程和文章均保持。iOS 按钮由 Dev CLI 发送 Host 输入。
- Web 作业的 Chromium 158.0.8127.0 和 Firefox 153.0 使用 OPFS，WebKit 26.5 使用 IndexedDB。包含 4 个应用实例的签名流程每次启动到 Host 首帧分别落在 1,994–2,720、2,502–4,035 和 4,119–4,813 ms。固定 Playwright 版本后仍可能优先使用运行器安装的 Chromium。下文的本地版本和计时另列。
- 每个目标均验证 180 ms 导航在 90 ms 处连续反向，读取 5 个时间点。三个桌面系统和 Chromium 另验 10 组浮层、共享元素、弹簧、暂停恢复、完成和取消、重新挂载与重载。3 个桌面端暂停前后宽度相等，完成值 260，取消值 110。macOS 原来处于后台的窗口已激活，按键前独立校验前台 PID。
- 本结果仅覆盖首批本地订阅、暂存与文件管理流程。未验收真机触摸、真实系统撤权、后台任务持久性、物理显示时延 T4、商店签名、应用内 L4 帧调试和 VM 快照重放。保留 Hermes 原分发基线，SM7 清理条件仍未全部达到。

## 后续主干变化

验收期间 [#50](https://github.com/tims-SP/Cavetto/pull/50) 合并了引擎发现、来源检查、源代码更新和独立 Linux 探针。随后 [`662f363`](https://github.com/tims-SP/Cavetto/commit/662f363f8fb4d523d141d201b8008d5411a5272b) 合入独立的 Rust Core、六个桌面应用和 Host 响应性。首批运行结果不能推及这些新增内容。首次验收的二进制、补丁与回放绑定于原提交。

后续集成版的 Linux 包另提供 `./workspace`，启动原生 Rust 桌面。可用 `./workspace /path/to/library books` 指定资料库与初始应用。文件目录和私有状态目录须各自独立。六个原生应用包括订阅读取、暂存板、文件管理器、图片库、视频播放和书库，视频播放需要 mpv。这个入口直接运行原生 GPUI，和四个 SpiderMonkey 实例的 `./start` 分别取证。

## 开发包使用方法

在 Actions 运行页下载对应的 `development-目标-提交号`，解开外层 ZIP，核对其中的 `SHA256SUMS`。开发包保留 14 天。下载通常需要登录 GitHub。仅用隔离测试设备或可信本机会话，调试服务和开发签名不适合公开部署。

| 目标 | 打开方式 |
|---|---|
| Linux | 解开 tar.gz，在图形会话中执行 `./start`。需要 Vulkan 驱动。 |
| Windows | 解开内层 ZIP，运行 `start.cmd`。 |
| macOS | 解开 tar.gz，从终端运行 `./start.command`。没有 Developer ID 公证。 |
| Web | 在 Linux x86_64 解开 tar.gz，执行 `./start`，在同一台机器访问 `http://127.0.0.1:8788/`。保留 Web 桥提供的跨来源隔离响应头。 |
| Android | 在全新 x86_64 模拟器中安装开发 APK。测试使用 API 35，数据位于应用私有目录。 |
| iOS | 解开 tar.gz，在安装了对应运行环境的 Apple Silicon Mac 上用 `xcrun simctl install <测试模拟器的UDID> CavettoDevHost.app` 安装，用 `xcrun simctl launch <测试模拟器的UDID> app.cavetto.devhost` 启动。 |

桌面和 Web 均可传入本地 RSS 或 Atom XML 路径，移动包使用内嵌示例。打开 Reader，点击 Add to board，在 Board 点击 Save as…，在 Files 选择 Documents 或 Archive。关闭重开后检查文件清单。删除暂存引用会保留已保存的文件。再次保存到已有位置会报告冲突。Sidebar 和 Top tabs 可切换导航布局。桌面的 motion 启动器打开组件与动画实验。首次验收的 Linux 合并包使用 `./start`、`./start web` 和 `./start motion`。

## 首次失败与复验方法

| 运行 | 实际结果与处理 |
|---|---|
| [首轮 b2c3934](https://github.com/tims-SP/Cavetto/actions/runs/49028200618) | Linux 通过。Windows 和 macOS 的真实窗口高度不足，导致滑块中心不可见。macOS 的非空截图还暴露 Metal 字形未绘制。Android 缺少 SDK 命令，Web 最终链接缺失 WASI 库路径，iOS 对自动生成 FFI 的函数指针比较发出 93 个错误。 |
| [Android f914e43](https://github.com/tims-SP/Cavetto/actions/runs/49028749285) | 补齐工具链，首次跑通 Android 35 KVM 模拟器。旧版本在本地无 KVM 的 AVD 上安装等待超时，未将其计入。 |
| [Web 与 iOS 8c6b13c](https://github.com/tims-SP/Cavetto/actions/runs/49029595265) | Web 最终链接加入 WASI SDK，原生及三种浏览器的独立调试实验通过，Chromium 业务通过。Firefox 无可用的 WebGL 图形表面，WebKit 27.2 报未知的瞬时错误。iOS 还剩 42 个 gluebindings 错误。 |
| [六端 beb0ca7](https://github.com/tims-SP/Cavetto/actions/runs/49030347565) | Linux、Windows、Android 完成并打包。macOS 的标题和正文均重新出现，业务流程通过。系统键盘测试发现前台进程仍是 Finder，在发键前中止。Web 和 iOS 重现上轮错误。 |

[iOS e086e57](https://github.com/tims-SP/Cavetto/actions/runs/49030678527) 补齐第二个自动生成模块的局部 lint 例外，模拟器首次通过。随后 `ebc9701` 在同一套提交上重新验证六个目标。

在合成器恢复上游批次深度后，通过场景实测位置和导航指示条定位标题及正文，计算两处文字墨色像素。用相同方法复核 PNG。此检查能发现整段文字未绘制，不能代替逐字识别。窄窗口先检查实际可见位置，再经 Host 发送滚动和点击，并验证被调用的监听器。组件测试中的对话框点击不能由背景蒙层代收。

## 额外本地验证

- Linux 320 × 568 首轮侧栏下 Save as… 的右边缘到达 329。增加行内换行和提供方内容滚动后，截图显示 Reader 底部仍部分被裁切。调整间距并加入控件与可视区域的边界断言。一次并发构建期间的矩阵调用连接失败，随后按原断言独立重跑，30 次输入、9 张截图、两次启动和 194 字节文件回读通过。
- 新版 Linux 桌面用实际 Rust Blog 快照验证签名、回滚、重载、冲突、归档，35 次输入。首篇导出 1,174 字节，SHA-256 为 `257fee929404f99139f8dbca08ffc9fd429a06165a6eb2bece1a63a9e3b5ee02`。
- K12 使用 Dev CLI 的 record journal 记录 Host 点击。新会话核对构建摘要，执行同一输入序列，逐步比较绘制后的状态和两个目录中的字节。Linux 与 Chromium 各录制 17 次、重放 17 次。重编 WASM 后先前的录制被拒绝。此范围不还原 VM 快照、异步调度或物理时序。
- K14 单独用 Linux 隔离 X11 和 Mesa 驱动，循环十篇真实 RSS 原文到 64 项、957,717 字节。15 次有效点击的完整 CLI 往返中位 392.36 ms，最长 2,529.42 ms，含故障解除后的恢复。Host 从输入到渲染完成的中位 132.113 ms，最大 821.039 ms，进程内存高水位 349,128 KiB。拒绝 3 次旧租约和 1 次经 XTest 发送的旧代输入。阻塞候选版本的布局读取约 10.4 秒后，旧版继续可用，新一轮重载只增加一个代次。首帧读取有 4 次空白，证据保留首次空白和随后可见文字的图片。单轮数据不足以验收生产性能目标。

## 本地浏览器与分发复核

用 Playwright 1.62.0 在 Linux 上进行独立复测。三者均经 Dev CLI 驱动了 34 次业务输入、12 张截图和 5 次签名版本启动。错误版的 `trial-boot-failure` 是用例主动引入的异常。检查包括恢复到旧版、正常升级、回滚、卸载保留数据和重装。实际保存 79 字节，目标文件摘要以 `b10d88e87da15b18` 开头。以脚本访问相应目录或事务中的真实字节核对。

| 浏览器 | 保存后端 | 五次 Host 首帧时间（毫秒） | Dev CLI 点击往返中位数（毫秒） |
|---|---|---|---|
| Chromium 156.0.8078.79 | OPFS | 14,364、10,017、10,281、11,494、13,110 | 757.02 |
| Firefox 153.0 | OPFS | 25,081、19,488、23,523、16,175、14,772 | 1,366.74 |
| WebKit 26.5 | IndexedDB | 39,307、26,823、30,007、38,407、24,682 | 1,454.39 |

复测提供独立 X11 环境和动态库路径，跳过本地 Playwright 系统依赖预检。部分轮次同时进行桌面测试。WebKit 26.5 的成功不覆盖 27.2 的未知瞬时错误。Web 冷启动仍慢，CLI 往返包含进程启动和 RPC 读写。三者均未测得物理显示时延。

Linux 合并包从包含空格的新目录解压后，逐一核对 Host、Web 桥、Dev CLI、应用脚本、清单及 WASM 与构建输出的摘要。两个原生窗口分别报告 Foundation、UI Kit 及 SpiderMonkey。新目录下的 Web 服务返回 COOP、COEP，两个模块均可下载且摘要匹配。视频 `Cavetto-Flow.mp4` 由 400 × 760 的独立 X11 窗口采集。41 张有摘要的实际帧以确定性测试时钟采样，中间停留时间按演示需要延长。

## 复验命令

按[本地构建步骤](CORE_VERIFICATION.zh-CN.md#引擎与可复查命令)准备已锁定版本，在仓库根目录执行。负载测试只适用于隔离 Linux X11，使用自己的真实 RSS 输入。提供与录制相同的脚本、Dev CLI、宿主及模块时，可以给回放命令传入 `--replay <录制目录>/recording.json`。

```sh
python3 tools/e2e/run-foundation-replay.py --out target/reports/replay-desktop
python3 tools/e2e/run-foundation-replay.py --web-bridge target/debug/cavetto-web-bridge \
  --browser chromium --out target/reports/replay-chromium
python3 tools/e2e/run-foundation-load.py --feed /path/to/feed.xml --out target/reports/load
python3 tools/e2e/run-foundation-cli.py --width 320 --height 568 --profile debug \
  --feed apps/foundation/welcome.xml --task --motion --out target/reports/compact
```

离线复核需要 Python 3.12 和 Pillow。从 GitHub 下载同一提交的 `core-*` 原始 ZIP，先核对 GitHub 给出的 SHA-256。也可解开本次证据总包后直接用其中的 `actions/<运行编号>/core-*.zip`。验证器不执行包内二进制。它检查提交号、活动目标、图像与回执摘要、保存冲突、任务取消与重连、热重载、动作捕获、回放、时钟、动画反向、可见文字及适用的系统证据。缺少一个目标时 `--all` 应当失败，指定若干目标时去掉 `--all`。需同时查看 Actions 的作业状态及对应步骤。


```sh
python3 tools/verify_core_targets.py --historical four-apps --all --revision ebc970199894ac73ac6b83320485661923244258 \
  /path/to/actions/49032319243/core-*.zip
```
