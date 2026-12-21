# Rune 迁移后的 Linux 实测，2026-12-19 UTC

## 结果适用范围

本轮在 `refactor/rune-desktop` 开发期间分批采集。以每个案例记录的 ELF 和应用包摘要为准。早期成功样本不能为更晚的构建、发布包或其他平台背书。后续待办在 [交付队列](../product/feature-catalog.md) 维护。

- Debian 13 x86_64，Rust 1.100.1，Cargo 锁定 Rune `dbc123fea7ed079d32b496bfdcfea5623bf8735a`，无本地 Zed 依赖。开发机 4 个逻辑 CPU 配额，多个构建任务并行。本记录不设速度基线。
- 使用原生 Linux 二进制、Xvfb、xfwm4 与 XTEST。窗口来自真实宿主，输入经 X11 窗口系统分发。这里没有物理显卡、高 DPI 面板、Wayland 或真机触控结论。
- [本轮文件清单](rune-linux-2026-12-19/SHA256SUMS) 可用 `(cd docs/evidence/rune-linux-2026-12-19 && sha256sum -c SHA256SUMS)` 校验。图像包含窗口局部。以下另记录输入、数据和二次启动结果。

### 12 月 20 日 0442 交接记录

接续 `refactor/rune-desktop` 最新提交。桌面 Release 来自 `d5b0d93b`，复用 Cargo 缓存并核对 866 个输入文件，开发套件 0426 来自 `a77ed895`，`e0c43094` 加强两端引擎及热更新检查。本轮未声称从空缓存构建。当前工作区的 `target/linux-desktop-0442`、其 `rebuild` 子目录和 `target/sdk-0426` 各有 `SHA256SUMS`。压缩包在本机，Git 保存源码、[重建材料摘要](rune-linux-2026-12-19/installation-0442/sources.sha256)、[安装包摘要](rune-linux-2026-12-19/installation-0442/isolation.json)和测试证据。

- [安装与卸载](rune-linux-2026-12-19/installation-0442/installed/report.json)在断网隔离环境使用便携安装和私有 dpkg 根，桌面入口、阅读、暂存、另存、重启和卸载后核对 193 字节原件。X11 四次窗口退出码均为零。另有[嵌套 Sway](rune-linux-2026-12-19/installation-0442/installed/wayland/summary.json)的软件合成运行记录。
- 旧安装版[播放画面](rune-linux-2026-12-19/media-0442/before/blue.png)底部截断且暂停控件不可见。将共享应用的控制行移至画面上方，同步宿主输入校验。新[安装版](rune-linux-2026-12-19/media-0442/installed/report.json)和[浏览器预览](rune-linux-2026-12-19/media-0442/web-window/report.json)同用摘要 `2f28c1a8…` 的 video.js 与同一影片。在 960×680 内容区，四次共用操作坐标相差不超过 1 像素，完整画面均为 640×360。[复验命令](../product/features/FTR-ECO-002-foundation-workspace.md)核对 ELF 内嵌字节和 15 张截图。预览暂停 2.203 秒读数保持 2.3 秒，重放首读 2.3 秒，随后 3.3 秒。安装版暂停画面不变、ALSA FIFO 无非零采样，恢复后有画面变化和非零采样。该窗口未测精确续播时间。
- [Linux 开发窗口](rune-linux-2026-12-19/media-0442/linux/report.json)的 63 次点击包含进度恢复 26.3 → 27.1 秒及第三段字幕。[暂停压力测试](rune-linux-2026-12-19/media-0442/pause/report.json)在同一次场景读取中取字幕和按钮，十次单击成功，派发可在后续修订发生。[Chromium 静态解码](rune-linux-2026-12-19/media-0442/web/report.json)另有 62 次点击。两项原采样失败源于多次独立读取跨过播放修订，已改为同次读取，保留单击限制。
- [独立笔记项目](rune-linux-2026-12-19/ecosystem-0442/summary.json)保存 170 个事件、63 张截图。与 0426 日历核对 38 项工具摘要，与视频和隔离安装核对同一 ELF。Linux 窗口和 Chromium 监视同目录，Rune 与 JavaScript-C153.9.0，拒绝错误 TSX 并共同切换到修订 `rev-741750a58515`。测试密钥和回环服务完成签名、上传、下载。CLI 验证第 2 版试运行失败恢复，第 3 版更新和卸载。独立桌面用户通过文件选择器安装第 1 版、更新至第 3 版、重启读回并卸载。两条路径单独记录。
- 独立复核发现早期配对漏检操作截图和持续暂停。已补校验并拒绝 9 个篡改或错误观测样本。首次工具套件 480 项中有三项因 SDK 指南漏引引擎实现而失败，补引后目录检查和五项针对性测试通过。完整复跑结果见交接 PR。

下次从 `python3 tools/docs_catalog.py --queue` 继续。优先对照 #172 复核 Rune 迁移、安装版多语言名称、授权恢复后当前页面刷新、默认窗口字幕可见性和续播时间。当前主机未验证物理 GPU、音频设备、高 DPI、多发行版升级与长时间稳定性。其他四个原生平台和正式 Web 各自待验。Web Preview 仅作开发验证。

### 12 月 20 日开发套件 0426

从 `a77ed895` 重新构建三个 Linux 开发二进制、Rune Web 绑定、WASI SpiderMonkey 与静态视频模块，按[套件说明](../specs/devtools-and-ci-runbook.md#linux-开发套件和-web-preview)打包，解包后核对 40 项校验和。[SDK 与压缩包摘要](rune-linux-2026-12-19/sdk-0426/artifacts.sha256)对应以下运行。验收使用 Node 24.24.0、离线 npm 缓存、独立项目目录和 Rune CPU。仅代表 Linux X11 与 Chromium Preview。

- [原生笔记](rune-linux-2026-12-19/sdk-0426/native.json)验证 XTEST、Fcitx5 中文预编辑、保存、错误构建、重载、1.5 倍缩放重启恢复与控件交互。[浏览器笔记](rune-linux-2026-12-19/sdk-0426/web.json)验证刷新保留第 1 代，连续重载至第 4 代，另测重启、手动重载、撤权和隔离。早期测试在一次重载交接期间读到两个 Worker，现等待旧对象退出且只剩一个新 Worker，再读回页面和代次，超过 10 秒失败。
- [同目录日历](rune-linux-2026-12-19/sdk-0426/calendar.json)在两端使用同一套源码、配置、调试与发布产物，均报告 JavaScript-C153.9.0。2 月 26 日至闰日的目标从 104 页到 116 页，实测[原生](rune-linux-2026-12-19/sdk-0426/calendar-native-116.png)和[预览](rune-linux-2026-12-19/sdk-0426/calendar-web-116.png)柱高均为 23、46、70、93、116 像素。检查每柱三列和四处间隙。
- 在 0351 所用参数下运行 `tools/e2e/run-native-project.py --ime`、`tools/e2e/run-web-project.py` 和 `tools/e2e/run-project-calendar.py`。前两项各自新建笔记项目。存档的原生与日历在加入清单比对前采集，现用 `project_sdk.engine_version` 重新检查了三份原始事件。原生版本来自启动描述符，重载另查代次与源码映射。Worker 的 instances 缺省为 1，实时数量另取自浏览器。

### 12 月 20 日开发套件 0411

使用 `e688e004` 的新模块解析和仓库内的浏览器脚本重打[开发包与 SDK](rune-linux-2026-12-19/sdk-0411/artifacts.sha256)。复用 0404 的三个 Linux 可执行文件与 V14 生成绑定、WASM，未重编 Rust。工作区 `target/sdk-0411` 可取这两份产物。开发包内 40 份文件通过校验，回执中记录的 38 份运行文件与解包内容逐项一致。

- 按 0404 的同目录流程重跑[中文摘录簿](rune-linux-2026-12-19/sdk-0411/excerpt.json)，两端都复制了“2. 水滴落进茶杯。”，滚动返回、关闭对话框后焦点恢复。[原生画面](rune-linux-2026-12-19/sdk-0411/native-pasted.png)与[预览画面](rune-linux-2026-12-19/sdk-0411/web-pasted.png)可对照查看。
- [Chromium 笔记回归](rune-linux-2026-12-19/sdk-0411/web.json)包含显式拦截一次启动请求后的重试、错误输入、重载、存储撤权、源映射和项目隔离。单独的原生笔记输入法回执仍对应 0404。本轮未验证物理显示设备、硬件 WebGPU 或公开分发。

### 12 月 20 日双宿主开发套件 0404

按[开发套件打包说明](../specs/devtools-and-ci-runbook.md#linux-开发套件和-web-preview)的 `linux --dev-kit` 入口组装，复用 0342 的 Linux 开发宿主和 V14 的 Web 资源、桥接程序。打包从已冻结的 Web 资源目录执行，通过 `CARGO_TARGET_DIR` 指定三份可执行文件。对照[产物摘要](rune-linux-2026-12-19/sdk-0404/artifacts.sha256)解包后，40 份文件通过校验。运行回执登记的 38 份文件与解包内容一致，另两份为 README 和 Linux 媒体说明。相比手工组装，打包器按导入图去掉了两个生成类型文件和四个未引用脚本。没有将 V14 记为最新源码的全量重建。

- 按 0351 的命令对解包的开发工具和 SDK 重跑[原生笔记](rune-linux-2026-12-19/sdk-0404/native.json)和[浏览器笔记](rune-linux-2026-12-19/sdk-0404/web.json)。CPU 预览额外拒绝缺少默认初始化、错误的模块地址和不存在的具名导入。
- 使用 `python3 tools/e2e/run-project-excerpts.py --offline --dev-home "$CAVETTO_DEV_HOME" --sdk "$SDK_TARBALL" --executable chromium --out "$out"`，在同一个仓库外工程先运行 Linux，再运行 Chromium。[摘录簿操作回执](rune-linux-2026-12-19/sdk-0404/excerpt.json)核对源码、配置、调试和 Release 摘要，测试中文选择复制、粘贴、翻页、正反向滚动、弹窗焦点恢复、重挂及清空。可比对[原生](rune-linux-2026-12-19/sdk-0404/native-pasted.png)与[浏览器](rune-linux-2026-12-19/sdk-0404/web-pasted.png)画面。
- 独立审查还发现两个边界。嵌入容器在动画中移动时首帧原点待实测。单独重授私有存储后，要等下一次状态发布才刷新被拒的页面。当前直接根挂载及 Apps 的连接授权没有覆盖这两条路径。后续跟踪 M1-REMOUNT 与 M1-SHELL。

### 12 月 20 日 SDK 联测 0351

用 Node 24.24.0、npm 离线缓存与 [SDK 和工具包摘要](rune-linux-2026-12-19/sdk-0351/artifacts.sha256) 所指的文件，在仓库外分别通过公开脚手架创建笔记项目。使用 `tools/e2e/run-native-project.py --ime` 和 `tools/e2e/run-web-project.py --executable chromium`，均传 `--offline --dev-home "$CAVETTO_DEV_HOME" --sdk "$SDK_TARBALL" --out "$out"`，各用独立输出目录。回执中的 versions 对应运行时的实际文件，工具包内另含 46 个文件的 SHA256SUMS。解包后逐项核对校验和并比对 bin、pkg、platforms。

- [原生开发宿主 0342](rune-linux-2026-12-19/sdk-0351/native.json) 使用 Rune CPU、Xvfb 与 XTEST。Fcitx5 拼音输入后取消第二段预编辑，保存中英文笔记，验证错误构建、重载、重启及 1.5 倍缩放。源映射支持从节点定位并反查。
- [Chromium 156](rune-linux-2026-12-19/sdk-0351/web.json) 使用 V14 Web Preview，WebGPU 不可用，回退 CPU。验证不完整的解码器、字幕、JS 和 WASM 组合会被拒绝。正常项目覆盖保存恢复、源码监视、热更、撤销存储声明和项目隔离。
- 两次初始化得到相同 Release 摘要 `ded780e31cc2…` 和首次调试摘要 `291ccaa84ccb…`，保存按钮均定位到同一个 TSX 源位置。这里没有测试两个宿主同时编辑同一目录、全新无缓存下载、物理设备或生产发布。V14 尚未包含 a38527f 的动画坐标修复。

### 12 月 20 日安装和媒体补测

- [0344 Linux 本地候选](rune-linux-2026-12-19/installation-0344/README.md)是基于 dc39ba0 应用源码和 31b8009 打包规则的 Release。便携包与 Debian 包通过断网隔离安装、X11 和嵌套 Wayland 实测。卸载后文章保留。
- [0342 播放回归](rune-linux-2026-12-19/media-0342/README.md)覆盖开发宿主的换行字幕、进度、暂停、断声与恢复。先前的[失败和对照](rune-linux-2026-12-19/media-0316/README.md)、[静态解码对照](rune-linux-2026-12-19/static-decoder/README.md)、[媒体槽绘制](rune-linux-2026-12-19/media-surface/README.md)、[PCM 输出](rune-linux-2026-12-19/pcm-output/summary.json)与[切换采样率](rune-linux-2026-12-19/pcm-output/rate-switch/README.md)各有独立范围。
- [三轮挂载](rune-linux-2026-12-19/remount/observed.json)记录 Linux 与 Web Preview 同源测试。Web 动画代理位置需在新版重验。另见[文件选择焦点](rune-linux-2026-12-19/picker/focus-linux.json)、[签名应用选择文件](rune-linux-2026-12-19/signed-picker/summary.json)、[订阅升级](rune-linux-2026-12-19/workspace/feeds/upgrade-0224/report.json)和[四版本分发](rune-linux-2026-12-19/registry-window/resilience/summary.json)。

- [0115 冻结安装验证](rune-linux-2026-12-19/installation-0115/summary.json)覆盖便携包、隔离 Debian 安装、桌面入口、数据留存与嵌套 Wayland。该版本仍带有调试脚本依赖。安装后签名应用的更新、回退和剩余状态分别查[标准窗口](rune-linux-2026-12-19/release-manager/standard/summary.json)和[紧凑窗口](rune-linux-2026-12-19/release-manager/compact/summary.json)。
- [文件选择](rune-linux-2026-12-19/picker/picker.json)与[图片库](rune-linux-2026-12-19/images/summary.json)是单独的开发构建。结果按各自报告内的摘要核对。
- [外部播放器基线](rune-linux-2026-12-19/media-before/report.json)在 X11 开发宿主观察独立 mpv 窗口的画面变化、定位与进度恢复。它只用于迁移回归比对。嵌入式播放还须在无系统播放器的安装环境验证同窗口画面、声音、字幕、定位和停止。

## 工作台和文件

21:46 起在源码目录外运行调试构建的 `cavetto --data-dir "$profile"`，配置目录含中文及空格。使用 Rune 默认渲染选择，环境提供 Mesa 软件适配器。ELF SHA-256 为 `d1720f262e3b353ea4939aaaa79fc77b17e58522d3888cb5bf5248d92b03744b`。

1. 从[首页](rune-linux-2026-12-19/first-loaded.png)打开阅读器，选中内置文章并加入暂存板。
2. 在暂存板实际点击另存和 Archive，确认[导出结果](rune-linux-2026-12-19/first-archive.png)。得到 193 字节的 `Archive/article-568220dc3deb9ba8.txt`，SHA-256 为 `568220dc3deb9ba8a0ee44fcbd6a47abee793518dba50ca2d822718f9362d30b`。
3. Alt+F4 后进程返回 0。在同一配置下[重新打开](rune-linux-2026-12-19/first-restart.png)，暂存条目仍在，文件页可见导出结果，文件摘要复核一致。再次正常关窗。该批次早于 `orderly_exit`，资源析构与发布包退出另验。

后续独立复验使用 `tools/e2e/run-linux-reading.py`。原生开发宿主 `e82df489a23e404ba6a89f0ba87bf6753e7d49431e38ee92c768f415fd425a98` 加 Release JS 和 SpiderMonkey C153.9.0。修复 Rune 默认最小宽度将 320 点扩至 420 点的问题后，带窗口管理器的客户区实际为 320×568。18 步点击、两次标题检索、侧栏与双窗切换通过，见[窄屏结果](rune-linux-2026-12-19/board-320.png)。

## 独立签名应用的安装、更新和回退

22:03 至 22:16 在另一个用户数据目录运行正式入口的 Debug 构建，选择 CPU 路径，禁用 Vulkan 驱动。ELF SHA-256 为 `254f4136e95f428b24652429a7d71cf5bc0a2947b24283996ce2017d89f41c6b`。使用 Node 24.24.0、打包 SDK、独立目录与一次性测试密钥，应用名 Field Journal，ID 为 `org.example.logbook`。仅声明 `storage.app`。

| 样本 | SHA-256 |
| --- | --- |
| SDK tgz | `d70c36624e268057c1de14b931f89251f501503f06c6b816ed0411589fc595b6` |
| 发布者公钥 | `18e34c1fd5f0dbe3a8c98e3761e164636166595d9729e115430c86bb3d31709a` |
| 签名包 v1 | `2b5924e063a3d8106fff8d33ea4a906ed54f201afcea8266f6940f593135cf22` |
| 签名包 v2 | `3d524d4cc0b3d6046855957d77dec78e433c813b81eaa4f3eba08b629941be49` |

测试从空目录执行以下流程。将 `SDK` 指向开发工具包中的 tgz，`profile` 指向独立可写的测试配置。实际使用的命令文件均为绝对路径。这里假设工具已加入 PATH。重跑将生成全新的密钥和对应的不同签名包。

```bash
umask 077
cavetto-dev package keygen --secret local-test.pk8 --public publisher.pub
npm exec --yes --package="$SDK" -- cavetto-app init logbook --sdk="$SDK" \
  --id=org.example.logbook --name="Field Journal"
(cd logbook && npm install --no-audit --no-fund && npm run typecheck && npm run build)
cavetto-dev package pack --dist logbook/dist --secret local-test.pk8 --out "Field Journal 1.cavetto"
cavetto-dev package verify --package "Field Journal 1.cavetto" --public publisher.pub
cavetto --data-dir "$profile" --install "Field Journal 1.cavetto" --publisher-key publisher.pub
```

- 在原生管理窗口核对公钥指纹后点击信任、安装、打开。键入并[保存一条笔记](rune-linux-2026-12-19/journal-saved1.png)，关窗后用 `cavetto-dev package status --data-dir "$profile" --id org.example.logbook` 确认首次启动已通过。
- 在独立项目中将 `cavetto.json` 版本改为 2，修改卡片描述，用 UI Kit Label 显示字符数和空白分隔的词数。保留同一存储键。再次类型检查、构建、打包、验签，对两个版本逐一比对 pack 与 verify 返回值。使用相同公钥审查[更新请求](rune-linux-2026-12-19/manager-v2-check.png)。保留原图以记录待修的授权说明和按钮间距。
- 经窗口确认更新后首次打开，显示 [Restored、21 个字符和 4 个词](rune-linux-2026-12-19/journal-restored2.png)。追加 “ plus 9” 后立即点击一次，第一次观察仍显示 Unsaved changes。待界面稳定后再次点击，显示 [Saved、28 个字符和 6 个词](rune-linux-2026-12-19/journal-saved2-2.png)。输入时序需要继续回归。
- 关闭子窗口，在管理页选择回退、确认并重新启动。[v1 显示上一步保存的完整文本](rune-linux-2026-12-19/journal-rollback.png)。[CLI 只读状态](rune-linux-2026-12-19/manager-rolledback.json) 的运行版本为 1，最高版本为 2，公钥和 v1 摘要仍匹配。管理窗口两轮退出码均为 0。

本次从命令行传入两个待选文件，信任与修改由原生窗口确认。系统文件选择、远端发布与另一用户下载、卸载失败恢复以及新宿主构建均需独立测试。截图版本对私有存储的说明有误。声明 `storage.app` 且未被拒绝时，应用启动即可使用自己的私有存储。

## 关联回归

- 同轮 `npm run ci` 通过，含全应用构建、协议、Node、TypeScript、SDK 归档和独立安装检查。SDK 测试内的存储替身只覆盖开发工具契约。
- Cargo 库测试中开发宿主 22 项、Foundation 42 项、Rune 渲染 30 项通过。Foundation 的 mpv 用例按原条件单独重跑。测试 ELF `8f004e27e0e166d5b2ff66da7e2b7949988755d7dad8b42fcc39482230ec3e9b` 在独立 Xvfb、mpv 0.40.0 和本地 8 秒素材下通过字幕、暂停、恢复进度和回收进程验证。
- 旧确认页可能跨同版本重装删除新数据。Core 的 `install_status` 3 项和 `signed_apps` 18 项通过，包含二次卸载保留数据、旧记录拒绝、新版本试运行隔离和签名检查。确认窗口本身在后续构建另验。

## 后续独立回归

- 使用 `tools/e2e/run-native-project.py --offline --ime` 对独立 SDK 项目做[三次启动与重载检查](rune-linux-2026-12-19/native-project.json)。开发宿主 e82df489、SDK d70c3662 在 Xvfb 和 Fcitx5 下通过中文拼音、取消组合、剪贴板、选择和[键盘保存](rune-linux-2026-12-19/saved.png)，构建错误被拒绝，恢复后多行滚动保持原值。1.5 倍缩放[重启](rune-linux-2026-12-19/restart.png)恢复文本。独立草稿场景验证菜单键盘和模态框焦点。其他 SDK 构建的首次输入故障仍需定位，不能用这组对照消除。
- 96a753d 的管理器与正式参数测试共 8 项通过。宿主借助 Core 公共接口重装同版本并多次卸载保留数据，确认旧请求失败且新数据仍可读，再验证重新授权的清除操作生效。还测试了替换文件读取失败、刷新时租约冲突和连续点击。签名包与 GUI 验收另行记录。
- 22:23 构建之后，独立项目使用开发宿主 82d46a43、CLI 88158abb 与 SDK 6e352fbd [重跑 3 次启动](rune-linux-2026-12-19/native-pass7.json)，覆盖输入法组合与取消、字段对比度、保存、构建失败及恢复、多行滚动、高 DPI 和草稿弹层。记录中的时间来自共享构建机。

## 清除确认页打开时在另一进程中重装

用上面签名的 Field Journal，在临时配置中运行 22:23 构建。桌面程序 SHA-256 为 `ecf15a0cecdb1fcd803cad86db7ca5a855ac096874f13155cb7cce114b69a7fd`，CLI 为 `88158abb55afd35d3d0f7bcf03ddaa8fdc6163a5e381aecb549ed8522a2f577d`。本轮用 Rune CPU 路径。

1. 通过 `cavetto --apps` 卸载并保留数据，再打开[清除数据确认页](rune-linux-2026-12-19/race-preconfirm.png)。保留该窗口。独立 CLI 读取[当前状态](rune-linux-2026-12-19/preconfirmation.json)。
2. 另一进程用 `cavetto-dev package install` 重新安装原 v2 包。通过 `cavetto --app org.example.logbook` 打开，看见先前的文字。全选、输入并[保存新内容](rune-linux-2026-12-19/race-new-saved.png)，关闭后通过 `package uninstall --level retain` 再次卸载。
3. 点击原窗口的清除按钮，窗口[拒绝过时的请求](rune-linux-2026-12-19/race-rejected.png)。原确认前、再次卸载后、请求被拒绝后，三份 `package status` 逐字节一致，SHA-256 均为 `a7818ca29ae52ad5fd58a6aca89f7f43ec5dcbaf0bdfeb1258b17a665f297f3c`。仅比较界面字段无法区分这两次操作。
4. 重装 v2，[新内容仍可读](rune-linux-2026-12-19/race-durability.png)。再次正常关闭。此结果只覆盖 Linux 的文件身份检查和旧确认失效。当前确认的正常清除另有 Core 与管理器回归测试。

## 独立项目、分发与双应用

22:52 完成首轮 [本地分发验收](rune-linux-2026-12-19/registry/summary.json)。工具使用 Node 24.24.0 和 npm 11.21.3，从公开归档独立初始化并离线安装依赖。桌面和 CLI 沿用前一节的二进制，SDK 为 `6e352fbd37ae9ea9a8ceb90c3f2945ec83b8deab62d21d2281c18e8626fef7e0`。查看[脚本](../../tools/e2e/run-registry.py)及[发布说明](../../crates/cavetto-dev-cli/README.md#本机受控分发服务)了解当前流程。

```sh
RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null OMP_THREAD_LIMIT=1 \
python3 tools/e2e/run-registry.py --dev-home "$kit" --desktop "$desktop" \
  --sdk "$archive" --offline --out "$results"
```

发布者、服务和读者使用各自的临时目录。服务仅监听回环地址，签名私钥保留在发布者一侧。客户端用独立拿到的公钥验证下载内容。每次启动待测版本前都已关闭分发服务。原始回执记录三个签名版本、安装结果、10 次窗口退出和 18 帧原图的校验值。此前两次 OCR 分别漏掉小号标题和把光标当作字符。重跑时保留原图，对同一帧的卡片区域放大识别，编辑后移开焦点并校验全文仍在。

- v1 [输入并保存](rune-linux-2026-12-19/registry/first-saved.png)后重启读回。停用后拒绝启动，启用后可更新。v2 试运行能读旧笔记，持久写入返回拒绝，触发启动异常，随后[自动回到 v1](rune-linux-2026-12-19/registry/recovered.png)。
- v3 [恢复旧笔记](rune-linux-2026-12-19/registry/updated.png)，编辑、保存和重启后显示新值。运行期间第二次启动、停用和删除同一应用均被拒绝。同一发布者的另一应用用同一存储键先读到空值，[写入自己的笔记并重新打开](rune-linux-2026-12-19/registry/parallel-journal-reopened.png)。卸载它之后[首个应用保持原值](rune-linux-2026-12-19/registry/parallel-isolated.png)。
- 主动回退后 v1 读到 v3 保存的新值。卸载时保留数据，拒绝普通降级安装，重新安装 v3 后[读回新值](rune-linux-2026-12-19/registry/retained.png)。明确删除数据后重装，[存储为空](rune-linux-2026-12-19/registry/fresh.png)。最后再次卸载。

本轮未运行后加的空白窗口超时用例。上述入口是调试构建的正式启动路径。发行包、断网续传、系统安装和真实外部分发的验收各自独立。

## 未画出有效界面的版本

23:04 前使用相同命令重新执行整套分发测试。这轮使用桌面二进制 `8d25bddf5b3632b3fea0365c42129e53b6d4aae4258742baedd3211777821473`、CLI 3a4c0a26 和 SDK afbc0f4a。完整标识在[本轮记录](rune-linux-2026-12-19/registry-trial/summary.json)。11 次正常关窗和 4 次预期启动失败均已核对进程退出和诊断。19 个非空画面和 1 个空白窗口与回执逐一比对摘要。

保持 Notes v3 打开，另一项 Journal v4 保存独立数据。安装同一发布者签发的 Journal v5。它只挂载带点击监听器的空列。测试通过进程号找到[真实可见的 X11 窗口](rune-linux-2026-12-19/registry-trial/blank-trial.png)，没有发送关窗命令。从启动进程到读到错误共 30.859 秒，包含启动与清理时间，退出码为 1，错误为 `No usable frame`。再读状态时最高版本仍为 5，当前已恢复 v4，[笔记仍在](rune-linux-2026-12-19/registry-trial/parallel-journal-recovered.png)。删除 Journal 后，[Notes 窗口仍保有原文](rune-linux-2026-12-19/registry-trial/parallel-isolated.png)。

## UI Kit 图表和画布

23:32 联编的 Linux Dev Host `f78caec9`、CLI `de1e92c4` 与展示应用 `9d1e5832` 在 1280 × 700 的真实 Rune 窗口中运行。使用 `RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null python3 tools/e2e/run-uikit-cli-suite.py --native-host target/debug/cavetto-dev-host --native-height 700 --expect-engine spidermonkey`。操作通过 Dev CLI 的 Host 输入接口发送，Escape 由 XTEST 发送。窗口由 Xvfb 承载。

- [基础页](rune-linux-2026-12-19/custom-paint/00-separator.png)的分隔线为 1220 × 1 像素，颜色为 `#444741`。滑块从 65 增至 70，输入框、复选框和开关均收到输入。
- 切换到 Data，滚动至[完整图表](rune-linux-2026-12-19/custom-paint/02-collections-data.png)。画布由部分可见恢复到 1220 × 160 逻辑像素。五柱颜色均为 `#829d89`，逐列中心连续高度为 28、64、48、88、72 像素，底边齐平。检查了间距、圆角及恢复滚动位置。[构建摘要、操作与测量](rune-linux-2026-12-19/custom-paint/run.json)记录了这次运行的 20 个成功动作和 11 次滚动。
- 此次套件未全部通过。弹层页再次点击下拉入口尝试关闭时返回 `HOST_ACTION_FAILED`。展示应用中“79 components verified.”和“81/81”均为当时的界面示例文本，不能用作验收结论。

使用同一批依赖直接链接 `rustc --test` 测试渲染层。新增的画布用例检查了图文顺序、命中、贝塞尔曲线、奇偶填充、虚线、路径动画和异常指令。[49 个用例通过](rune-linux-2026-12-19/custom-paint/cpu-tests.txt)。像素来自 Rune CPU 离屏帧，窗口结果以本节上方的实际截图为准。

## 用户安装器的切换中断

在 `3034d64` 使用 `python3 -m unittest tools.tests.test_linux_desktop -v` 执行[15 个安装器测试](rune-linux-2026-12-19/custom-paint/installer-tests.txt)。在隔离的 HOME 安装夹具程序，子进程在真实替换并同步 previous 或 current 指针后立即退出。下次 `cavetto-manage --status` 保留已切换的版本，或在切换未提交时恢复原回退版本。已复查再次运行、首次升级、回退中断、异常记录与用户文件保留。测试使用真实安装器和替代可执行文件，正式发行包安装与桌面运行另行验证。

## 调试包加载与 SpiderMonkey 缓存

在 Linux x86_64、Xeon Platinum 8573C、四个逻辑 CPU 配额下，对 [startup 示例](../../crates/cavetto-spidermonkey/examples/startup.rs)做了 16 次独立进程测量。主机的一分钟负载在 12.60 至 18.21 之间。输入是同一份本地可信 Shell 和 Home 调试包，分别为 2,052,010 和 1,846,516 字节。每个构建与每个包组合使用独立的空目录，首次写入缓存后再读三次。每轮对照交换执行顺序。全部进程正常退出，应用激活成功且返回场景版本，四次未命中和十二次命中均符合预期。

| 构建 | 进程 CPU 时间 | 进程总耗时 | 读取和校验包 | 命中时缓存读取 | 首次缓存写入 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 原调试依赖 | 578.37 | 2175.66 | 259.71 | 841.09 | 947.71 |
| 优化 sha2 0.10.9 | 281.93 | 838.80 | 21.26 | 107.80 | 55.33 |

单位为毫秒，均为各列独立的中位数。前三列每组 8 次，缓存读写每组分别 6 次和 2 次，不能将各列相加。CPU 时间取子进程用户态和内核态用时之和。总耗时从启动子进程至收取输出并退出，包含排队等待。完整数据见[原始结果](rune-linux-2026-12-19/perf/paired.jsonl)与[工具链和输入摘要](rune-linux-2026-12-19/perf/inputs.json)。

实测采用 Rust 1.100.1 和 `b882971` 的运行时代码。原组直接链接现有 debug 依赖。对照组以 `rustc --edition=2018 --crate-type=rlib --crate-name=sha2 -Cmetadata=cavettospeed -Copt-level=3 --cfg 'feature="default"' --cfg 'feature="std"'` 单独编译同一版本的 sha2，再用 `rustc --edition 2021 -Cdebuginfo=0 -Cstrip=debuginfo --cfg 'feature="devtools"' --crate-type rlib --crate-name cavetto_spidermonkey` 重链运行时。两边的启动程序均使用 `rustc --edition 2021 -Cdebuginfo=0 -Cstrip=debuginfo` 编译，各自通过 `--extern` 连到对应运行时，其余依赖沿用同一份 Cargo 构建。保留每次完整校验，未改变签名策略或超时门槛。

以下命令在仓库根目录复核随附数据。

```sh
p=docs/evidence/rune-linux-2026-12-19/perf
python3 "$p/measure.py" --summarize "$p/paired.jsonl"
```

再次测量可以使用如下 Cargo 独立构建流程。它会使用当前源码，依赖特性、调试断言和链接参数可能与上面直接调用 rustc 的观测不同。工作区自 `e5b9947` 起优化开发构建中的 sha2，而运行时有独立工作区，需分别指定配置。

```sh
p=docs/evidence/rune-linux-2026-12-19/perf
node tools/build.mjs --target=shell --profile=debug
node tools/build.mjs --target=home --profile=debug
lab=$(mktemp -d)
for level in 0 3; do
  printf '[profile.dev.package."sha2@0.10.9"]\nopt-level = %s\n' "$level" > "$lab/sha2.toml"
  cargo build --locked --manifest-path crates/cavetto-spidermonkey/Cargo.toml \
    --features devtools --example startup --target-dir "$lab/target" --config "$lab/sha2.toml"
  cp "$lab/target/debug/examples/startup" "$lab/startup-$level"
done
python3 "$p/measure.py" --current "$lab/startup-0" --fast "$lab/startup-3" --dist dist > "$lab/paired.jsonl"
python3 "$p/measure.py" --summarize "$lab/paired.jsonl"
```

此样本只用于判断开发时加载与校验的开销。它没有创建桌面窗口，尚不能证明重载超时消失，也不能作为首次可交互时间或生产版本性能的验收数据。

## 12 月 20 日续测，Linux 工作台与分屏

在独立的 Xvfb 和 xfwm4 中运行 23:49 批次的开发宿主 `92867ac7`、CLI `ca0fcba4`。工作台 JS 对应 `0c2c932`，Reader 和 Board 使用 `ec20504` 的布局。后续设置页、手势和其他变更需要重新验证。应用包使用 release JS 不代表 Rust 发行包已通过验收。

- [桌面首页](rune-linux-2026-12-19/workspace/home.png)的逻辑尺寸为 960 × 680，X11 缩放设为 1.5，客户区实测 1440 × 1020。通过会话卡进入 Control，继续切换 Apps、Activity、Settings 和 Home。按钮各有独立命中区域。
- [键盘查找](rune-linux-2026-12-19/workspace/search.png)输入 Reader 后按 Tab、Enter 打开，再用 Esc 关闭下一次查找。切到浅色后从[最近打开](rune-linux-2026-12-19/workspace/recent.png)返回同一篇文章。核对深浅两套主题下的中英文标题与正文，检查文字像素和连续缺字方框。两次 Alt+F4 均正常退出，[重启后](rune-linux-2026-12-19/workspace/restarted.png)保留浅色，最近打开列表已清空。[完整报告](rune-linux-2026-12-19/workspace/report.json)包含 11 次点击前后场景版本、两次退出状态、控件位置和 11 张原始截图摘要。
- 另在 320 × 568 的[单列首页](rune-linux-2026-12-19/workspace/narrow-home.png)内滚轮向下，触达[看板和会话卡](rune-linux-2026-12-19/workspace/narrow-session.png)，点击 Inspect runtime 后进入[运行状态](rune-linux-2026-12-19/workspace/narrow-control.png)。[该轮局部记录](rune-linux-2026-12-19/workspace/narrow.json)仅覆盖上述步骤，使用改版前的 Reader 和 Board。该轮随后在按钮下划线动画尚未结束时读取宽度，导致浅色截图定位失败。驱动现等待指示线到达 34 个逻辑像素，并比对实际缩放。
- 分屏时每个内容区仅高 175 个逻辑像素。[修复前](rune-linux-2026-12-19/workspace/deck-before.png)能在场景里查到文章标题，却完全没有可见几何。调整按钮和标题顺序后，[两行标题与保存操作](rune-linux-2026-12-19/workspace/deck-after.png)可同时看到。[分屏输入摘要](rune-linux-2026-12-19/workspace/deck.json)分别记录修复前 release JS 的 X11 截图、修复后 debug JS 的原生读取画面。修复后的调试流程继续完成取消和保存，但在应用重载时返回 `HOST_ERROR`，未通过整套调试验收。

安装 Linux 桌面验证依赖并构建当前分支的应用后，在仓库根目录使用以下入口复跑。检查程序只在私有 X11 显示器上发送鼠标和键盘事件，CLI 用于读取控件状态。每次使用空的输出目录。

```sh
node tools/build.mjs --all --profile=release
cargo build --locked -p cavetto-dev-host -p cavetto-dev-cli --bins
python3 tools/e2e/run-linux-workspace.py --feed tests/fixtures/foundation.xml \
  --width 960 --height 680 --scale 1.5 --out "$(mktemp -d)"
python3 tools/e2e/run-linux-workspace.py --feed tests/fixtures/foundation.xml \
  --width 320 --height 568 --out "$(mktemp -d)"
python3 tools/e2e/run-linux-reading.py --out "$(mktemp -d)"
```

## 同一份工程交付到两个独立的用户环境

12 月 19 日 23:33 至 20 日 00:02 UTC 的[原始事件与各组件摘要](rune-linux-2026-12-19/ecosystem/summary.json)共 163 条。SDK 为 `c99ec208…`，桌面程序为 `12495079…`。本轮使用调试版桌面、CPU 绘制、Xvfb 内的 X11 实窗与 XTEST、Chromium 156.0.8078.79、回环分发服务、一次性测试签名密钥和独立配置目录。未接入系统输入法。

1. 用发布形态的 SDK 压缩包创建笔记应用，同时启动原生与 Web 的开发服务。两边在同一行定位到源码，拒绝损坏的 TSX，修复后映射从第 33 行变为第 37 行，两边均拒绝保存空白。分别保存和重新读取各自的笔记。最终两边的源码摘要均为 `288d61ad…`，配置均为 `ed404ed2…`，首次发布仍使用这份输入。
2. 在 CLI 用户环境运行签名的 v1，保存 maple syrup。v2 试运行写入被拒后抛错，恢复 v1。v3 读回旧值并保存 mango cake。独立的 Journal v5 在空白画面停留，31.862 秒后结束试运行并恢复 v4。删除 Journal 后笔记仍可读。另测显式回退、保留数据卸载、拒绝降级、重装和清除后首次启动。
3. 图形用户从同一服务取得 v1、v3。用桌面文件选择器逐一选择包和独立取得的公钥，核对指纹，安装、写入、关闭、更新、再次写入、重启、清除。四次打开的实际摘要分别对应 v1、v1、v3、v3，三次管理窗口正常退出。图形流程需要先下载文件，尚无在线商店页面。
4. 59 张原图全部进入 [SHA256SUMS](rune-linux-2026-12-19/SHA256SUMS)。其中 54 张另带逐项事件摘要，另外 5 张开发过程截图在本次旧记录中没有逐项摘要。离线测试校验前者和两份下载记录、发布者、打开顺序及清理回执，也拒绝缺失、重复和替换的记录。复验文件不会重放用户输入。

**仍有首帧缺陷。** [首次安装确认页](rune-linux-2026-12-19/ecosystem/recipient-1-download-review.png)应用名末尾两字为缺字框，[后续更新确认页](rune-linux-2026-12-19/ecosystem/recipient-2-update-review.png)已恢复。原运行的步骤检查没有发现这段时间差。后续使用 `e11a1629…` 在 CPU 绘制的冷进程复现，观察到首次画面后约 202 至 490 毫秒重绘。安装时应能立即看清应用身份。该轮只确认输入与数据流，M1-CJK 和 M6 仍须复验。

以下命令在准备好开发工具包、桌面程序、SDK 压缩包、Linux X11 测试环境、GTK 及 XDG 文件选择服务和 Playwright 后运行，输出路径须尚不存在。记录中的分发地址、测试私钥和本机路径不随截图交付。

```sh
RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null python3 tools/e2e/run-ecosystem.py \
  --dev-home "$DEV_HOME" --desktop "$DESKTOP" --sdk "$SDK_TGZ" \
  --executable "$CHROMIUM" --portal-prefix "$PORTAL_PREFIX" --out "$OUT"
python3 -m unittest discover -s tools/tests -p test_ecosystem.py
(cd docs/evidence/rune-linux-2026-12-19 && sha256sum -c --quiet SHA256SUMS)
```

## 仅通过 Wayland 连接的桌面进程

12 月 20 日 00:05 至 00:11 UTC。桌面 SHA-256 为 `5e3640f9e1c8df09666c67616e106dda17832b0a7f2d0d8e125a3327cfb92ae2`。在 1024 × 768 的 Xvfb 窗口里运行 Cage 0.2.0（wlroots 0.18，X11 后端，Pixman 合成）。子进程取消 `DISPLAY`，通过 `wayland-info` 确认私有 Wayland 显示可用，指定空白配置目录启动。XTEST 仅向外层合成器投递鼠标事件。本轮未覆盖物理 GPU、桌面级输入法和真实会话的缩放。

- [首页](rune-linux-2026-12-19/wayland/home.png)打开 [Reader](rune-linux-2026-12-19/wayland/reader.png)，[收藏至 Board](rune-linux-2026-12-19/wayland/added.png) 后选择[另存](rune-linux-2026-12-19/wayland/save.png)，确认[保存到 Documents](rune-linux-2026-12-19/wayland/saved.png) 和[文件回执](rune-linux-2026-12-19/wayland/receipt.png)。
- 强制结束本次的私有合成器，桌面因 Wayland 连接中断退出 1，错误包含 `Broken pipe`，没有 panic。新合成器和新进程[再次打开](rune-linux-2026-12-19/wayland/restart.png)后，[Files](rune-linux-2026-12-19/wayland/files-restart.png) 仍显示文件。实读 `article-568220dc3deb9ba8.txt` 为 193 字节，SHA-256 均为 `568220dc3deb9ba8a0ee44fcbd6a47abee793518dba50ca2d822718f9362d30b`。
- 外层 Alt+F4 同样会关闭 Cage，本次没有验证 Wayland 应用自行正常退出。断连后主程序仍显示“无法打开窗口”，需区分启动失败和运行中断开。

## 分项补测索引

- [工作台应用与设置](rune-linux-2026-12-19/workspace/shell-apps/summary.json)、[窄窗滚动](rune-linux-2026-12-19/workspace/narrow-current/report.json)、[1.5 倍缩放](rune-linux-2026-12-19/workspace/scaled-current/report.json)、[分屏阅读与保存](rune-linux-2026-12-19/workspace/reading/report.json)。以各次 JS 和宿主摘要区分版本。
- [管理器的独立安装与修复](rune-linux-2026-12-19/manager/summary.json)、[调试双向定位](rune-linux-2026-12-19/sources/lookup.json)、[日历与图表的双端输入](rune-linux-2026-12-19/calendar/calendar.json)。
- [效果合成的 CPU 与 Vulkan 对照](rune-linux-2026-12-19/effects/README.md)记录像素取样和驱动。本机 Vulkan 使用软件驱动。滚动事件超过 5 秒仍需区分未接收和结果未知，不可因迟到的画面而补报按时成功。

## 12 月 20 日复验

### 安装时识别应用名

[确认页对照](rune-linux-2026-12-19/manager-title/summary.json)保留原有异常和修复后的首次可见样本。旧版的[缺字框](rune-linux-2026-12-19/manager-title/missing.png)宽度为 7、7 像素。安装管理器现在在工作线程同步测量已验证的应用名，然后发布场景。三个独立 CPU 进程和一个 Mesa 软件 Vulkan 进程首次采到的[中文标题](rune-linux-2026-12-19/manager-title/rendered.png)宽度均为 18、19 像素，随后四秒未见缺字。各次读取完整指纹，不点击信任并核对安装列表为空。损坏副本仍被拒绝。采样间隔内的短帧、系统未提供字形时的表现和物理设备另需验证。

### Wayland 正常关闭和连接中断

[三次原生会话](rune-linux-2026-12-19/wayland-native/summary.json)使用桌面调试 ELF `48da84bb…`，逐字节核对了九个内置 release JS 和对应清单。私有 Sway 1.10.1 在 Xvfb 中通过 Pixman 合成 1024 × 768 画面。受测进程使用独立登录环境，禁用 Xwayland，不传入 X11 显示、构建目录、加载器路径和渲染覆盖参数。每次启动前确认没有其他客户窗口，输入前核对唯一焦点、进程、可执行文件、窗口尺寸、应用 ID 和 `xdg_shell`。输入来自 Sway 的 seat0 虚拟指针。截图由 grim 从合成器读回。

1. 在[首页](rune-linux-2026-12-19/wayland-native/home.png)点击 Reader，收藏至 Board，点 Save as 和 Documents，在[保存回执](rune-linux-2026-12-19/wayland-native/saved.png)及磁盘分别确认写入。用 Sway 定向关闭该窗口，应用退出码 0。
2. 新进程打开 [Files](rune-linux-2026-12-19/wayland-native/disconnect-files.png)。只中止本轮创建的合成器，程序退出码 1，明确报告已打开的窗口意外关闭并保留 Wayland 断连原因。此前版本仍报无法打开窗口，未通过本项。
3. 再换一个合成器和客户端，[重新读取文件](rune-linux-2026-12-19/wayland-native/reopen-files.png)并正常关闭，应用退出码 0。三次关闭前后逐次从磁盘读取，均为 193 字节、SHA-256 `568220dc3deb9ba8a0ee44fcbd6a47abee793518dba50ca2d822718f9362d30b`。

初版驱动曾命中侧栏里的 Reader 文字。现按同行等宽卡片识别，取其标签与中心点，并核对下一帧业务控件。单独的脚本复验及安装后 `--wayland` 命令见[联验说明](../specs/devtools-and-ci-runbook.md)。这组数据没有测量物理呈现延迟，正式 Debian 包复验单列。

### 工作台权限与数据

- [已签名的工作台场景](rune-linux-2026-12-19/workspace/signed-native/report.json)使用受控源文章，实读 79 字节。20 张图的文件摘要和长度均已核实。还检查了升级、回退、冲突保留、任务取消、失去授权和实体按钮重新授权。此开发宿主不具备独立安装窗口入口。
- [主动撤权](rune-linux-2026-12-19/workspace/connections/report.json)用内置欢迎文章。三次实际窗口关闭，26 次 XTEST 点击，复核撤权后重启、取消审核、重新授权及再撤权时文件保留。193 字节的欢迎文章与上面的外部测试源分开核对。
- [默认与强制渲染路径](rune-linux-2026-12-19/effects/README.md)展示同一环境的区别。默认在本机选择 CPU。强制软件 Vulkan 首次露出混合图层时超过 5 秒，引擎公开的全量预热没有改善这项延时。未改变截止时间或改判成功。
- [同源九包复验](rune-linux-2026-12-19/workspace/connections-current/report.json)使用 `987de4ce…` 开发宿主，补测无法读取安装清单时的引导和单文件计数。[输入记录](rune-linux-2026-12-19/workspace/connections-current/inputs.json)另列 `48da84bb…` 桌面资源逐字节比对结果。14 张截图中 3 张复用上一组的相同文件，已按路径逐件重算摘要。

### 同一 UI Kit 工程与独立 SDK 示例

- [同源交互记录](rune-linux-2026-12-19/anchors/observed.json)绑定调试包 `33ebca56…`、Linux 原生窗口与 Chromium 156。每端分别记录 58 个 CLI 输入、12 个窗口操作、12 张画面和 10 组浮层结果。原生窗口滚动 12 次，浏览器滚动 4 次。初次浏览器超时留在 `prior_web_attempts` 中，重测没有放宽单步期限。
- [独立的中文摘录工程](rune-linux-2026-12-19/excerpts/excerpts.json)从打包的 SDK 创建，双端执行同一调试产物 `3099f682…`。除文字选择、复制粘贴、翻页和键盘焦点外，[直接 JSX 的定位对照](rune-linux-2026-12-19/excerpts/jsx-locations.json)检查标题卸载后的查询。两项运行均使用开发宿主，不能单独证明安装后的正式应用可用。

### 桌面程序升级被中断

[复测过程](rune-linux-2026-12-19/portable-upgrade/README.md)与[逐项结果](rune-linux-2026-12-19/portable-upgrade/summary.json)覆盖两份剥离符号的调试构建、三个 GIO 启动的窗口和九张画面。复制到 2,949,120 / 167,775,472 字节时终止升级。随后核对重试、入口修复、保护用户文件、回退读回和卸载后重装。这里中断的是桌面程序安装器，第三方应用更新另有独立验证。

### 继承已连接的 Wayland 套接字

在没有 `DISPLAY`、`WAYLAND_DISPLAY` 的会话中，启动器能用 `WAYLAND_SOCKET` 传入已经连接的套接字。旧版 `48da84bb…` 在创建窗口前就错误地退出，提示缺少图形会话。新调试版本 `78672d6f…` 同时检查三种入口，并把空值当作未配置，连接仍由 Rune 负责。

[五次真实启动记录](rune-linux-2026-12-19/wayland-inherited/summary.json)包含 13 张画面。前三次在没有 X11 的客户端中依次完成保存、断开合成器和重启读回。随后一次附加无效的 X11 显示名，另一次通过套接字启动，均能从首页点击 Files 并读回同一个 193 字节文件。仅第二次的服务中断退出 1，另外四次退出 0。测试使用 Xvfb 上的嵌套 Sway，未验证物理显示输出。[复测说明](../specs/devtools-and-ci-runbook.md)还要求安装后的程序在 Wayland 已失效且 X11 仍可用时完成读回。

### 公开组件的次键操作

[字号示例](rune-linux-2026-12-19/context/context.json)在两个独立 SDK 安装中核对示例源码、发行构建和双端调试包。Linux 与浏览器实测主键、右键移出取消、打开菜单、Esc、Shift+F10、显式入口及返回焦点。Linux 另测菜单键。长按触控仍需设备验证。

### 调试器断线和恢复

[调试记录](rune-linux-2026-12-19/debugger/summary.json)使用 Linux 开发宿主 `1cc9c27c…`、CLI `77d912a3…` 和 Settings Solid 调试包。XTEST 点击触发 `dispatchHostEvent` 断点，控制端停止发送命令。五秒租约到期后，无需发出继续命令，[窗口原样](rune-linux-2026-12-19/debugger/before.png)到[切换主题](rune-linux-2026-12-19/debugger/after.png)之间有 568,315 个像素超过亮度差阈值，场景从 3 提交到 4。从申请短租约到观测到重绘共 7.342 秒。重新连接、单步、热重载、拒绝旧暂停编号和暂停中关窗均通过，最后退出码为 0。该轮使用 Xvfb 和 xfwm4，复测方法见[手册](../specs/devtools-and-ci-runbook.md)。

### 修复审核标题后重跑完整交付流程

[第二轮记录](rune-linux-2026-12-19/ecosystem-verified/summary.json)保留 169 条事件与 63 张原始画面，沿用从空目录开始的公开工具流程。开发端两次修改后的调试包分别由浏览器和原生窗口共同运行。浏览器重新加载和 Linux 新进程各自恢复本端笔记。两条独立接收路径验证同一个签名包，桌面用户把已下载的包交给工作台审批。在 `78672d6f…` 调试桌面上，对第 1 和第 3 版从首次可见起分别采样 188 和 183 帧，持续超过 4 秒。两字宽度在首末帧均为 18、19 像素，未检测到方框。更新后重启读回、拒绝错误版本和撤销安装并清空应用私有数据均有记录。先前的首绘失败记录仍保留。

### 从管理窗口选择版本与断网恢复

[独立的受控仓库测试](rune-linux-2026-12-19/registry-window/README.md)使用带仓库入口的后续调试构建。用户通过系统选择器读取邀请与发布者公钥，完成版本选择、拒绝错误密钥、取消审核、下载中断、离线打开、更新和回退。该轮保存了 56 帧的摘要和 18 张关键画面。服务运行于本机，未对外发布。

### 键盘切换和授权窗口

[工作台](rune-linux-2026-12-19/workspace/shortcut/workspace/report.json)在输入查询时再次按 Ctrl+K，检查已输入内容和焦点，随后用 Esc 恢复首页导航焦点。[授权窗口](rune-linux-2026-12-19/workspace/shortcut/connections/report.json)检查同一快捷键不会替用户提交权限，取消后再次启动核对状态。两组共五次正常退出。
