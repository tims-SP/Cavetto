# Cavetto Core 运行与验收记录

> **Status:** Core 运行与验收记录快照（修订范围限定）；现行状态以 [产品目录](../product/catalog.json) 为准。

当前结果优先查看[跨平台验收与运行包](CORE_ACTIONS.zh-CN.md)。另见[移动端与文章引用复验](CORE_MOBILE_VERIFICATION.zh-CN.md)，包括独立测试命令、失败记录和平台限制。

## PR 关系与实现范围

以 [#48](https://github.com/tims-SP/Cavetto/pull/48) 的 [R9 架构](../specs/runtime-and-core.md) 和 [C0–C6、K01–K14](../specs/runtime-and-core.md) 为交付主线。历史 PR 的作用见 [#49 的 #1–48 快照](ARCHITECTURE_PR_REVIEW.zh-CN.md)。初始工作区基于 `caa65ac`，独立验收分支以 [`68883c6`](https://github.com/tims-SP/Cavetto/commit/68883c612e0e376a99250b86dce7c29182477191) 为基线。2026-12-12 UTC 复核 #1–50，42 个已合并、5 个关闭未合并，#44、#45、#48 仍开放。新增的 [#49](https://github.com/tims-SP/Cavetto/pull/49) 是架构索引与历史评审。线上状态与下面的工作区实现单独记录。

| 来源 | 在本体中的作用 | 本次处理 |
|---|---|---|
| #44 `32e2000` | [UI 边界](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md) | 保留完整 GPUI 渲染，Host 契约沿用已接受的 v0.1 |
| #45 `124e7b6` | [Shell 与 Skin](../rfcs/APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md) | 将选择、挂载和恢复归于各自的责任方，与 #44 的应用所有权合并 |
| #46，合入 `68883c6` | [SpiderMonkey 迁移](../specs/runtime-and-core.md) | 保留主干的[独立引擎探针](SPIDERMONKEY_RUNTIME_PROBE.md)及修复后的链接。原有 Hermes 路径保留到 SM7 替换条件满足 |
| #47、#49，主干快照 `048a000` | [响应性研究](../research/RESPONSIVENESS_ARCHITECTURE_RESEARCH.md) 和架构评审已合入主干 | 将逻辑提交、实际绘制、物理显示与输入分别取证 |
| #48 `c45495a` | Core、应用身份、独立代次与协作 | 首批产品流程为订阅读取、暂存、通过文件管理器选择位置并保存，最终核对目标文件 |
| [#50](https://github.com/tims-SP/Cavetto/pull/50) `d7c7994` | 引擎发现、代码更新、Linux 独立调试 | 保留版本与来源校验、CLI 和 MCP 能力发现，区分 128 探针和 153 本体 |

后续主干合并点 [`662f363`](https://github.com/tims-SP/Cavetto/commit/662f363f8fb4d523d141d201b8008d5411a5272b) 引入原生多应用 Core 和六个 Linux 桌面应用。原生 Core 在 `crates/cavetto-core`，SpiderMonkey 引擎在 `crates/cavetto-spidermonkey`。两个应用入口及运行边界见[使用说明](../README.md)。

## 合入主干后的 K01–K14 核对

原生 Rust 工作区使用 [Core](../../crates/cavetto-core/README.md) 和 [Rust 应用库](../../apps/foundation/src)。默认开发宿主运行 [SpiderMonkey](../../crates/cavetto-spidermonkey/src) 和 [Foundation Host](../../crates/cavetto-foundation-host/src)。前者的生命周期单测不能证明后者已经接入同一套发布和授权机制。下表把可复查行为与仍待验证的范围分开。各平台输入、文件摘要、画面及失败记录见[集成验收](CORE_ACTIONS.zh-CN.md)。

| #48 验收点 | 已实现或测得的行为 | 仍需验证或扩展的范围 |
|---|---|---|
| K01、K08 启动与外观 | 侧栏、顶部标签与选择恢复。保存等待时可以切换布局、离开 Files 再返回。无效布局回到默认值。[原生工作区测试](../../apps/foundation/tests/reading_desk.rs)另测不可用外观与导出恢复。 | 独立安装外观、撤销单一挂载授权与跨进程继续任意任务。 |
| K02、K03 安装和隔离 | Shell、Reader、Board、Files 在各自的 SpiderMonkey 实例执行。桌面和本地 Web 桥对可信来源进行签名、版本、接口和内容校验。[主干 Core 测试](../../crates/cavetto-core/tests/packages.rs)另测依赖、发布者和授权。Foundation Host 的授权与 Collect/Save 调用改由 `Core::resolve_dependency` 解析依赖并提供方，不再直接绑定固定 Subject。 | 将动态提供方选择与逐次权限协商扩展到其余 JS 入口和第三方可选提供方。 |
| K04、K05 界面与意图 | Shell 组合当前提供方，点击真实按钮，文件管理器显示位置选择器。原生桌面还测试侧挂暂存板、提供方切换和授权恢复。原生 Core Presentation 测试覆盖多根焦点栈、跨根捕获互斥、Shell 切换仅释放被替换的 home 捕获、独立提供方撤权不影响存活根。 | 让真实 GPUI 多根窗口的输入链与上述 Presentation 契约做端到端对照；通用意图路由与提供方动画轨道命名空间继续按阶段补齐。 |
| K06、K07 引用与任务 | 导入 RSS 或 Atom、暂存文章引用、拒绝过期内容、观察并重新连接保存任务、取消、重试、冲突和读回。原生桌面另测 WebDAV 的条件请求、预览、下载和确认上传。 | 移动端和 Web 的远程目的地、远程结果未知时的核验、通用多任务恢复。 |
| K09–K11 故障与升级 | 桌面和 Web 桥验证损坏版本、激活失败、回滚、保留数据卸载与重装。原生 Core 另测[旧代次失效](../../crates/cavetto-core/tests/lifecycle.rs)、资源租约、迁移中止和日志损坏。 | 移动端签名升级、系统撤权、跨格式业务数据恢复与不受信任的第三方应用隔离。 |
| K12、K13 调试与运行 | `engine --expect spidermonkey` 与调试目标核对。桌面和 Chromium 验证真实 Host 输入回放。Android 通过 adb 操作和旋转，iOS 验证应用切换。 | 真机全流程、生产签名、应用暂停帧调试和完整 VM 快照。 |
| K14 响应性 | Linux 的 100 和 500 毫秒 JS 忙碌期间，GPUI 完成输入并滚动。六平台验证导航反向。另测真实合成、缩略图压力、过期输入和拖动事件合并。 | 屏幕物理呈现、真机温升与功耗、长期资源预算。 |

## 引擎与可复查命令

从仓库根目录运行。Linux x86_64，Rust 1.100.1，`mozjs 0.29.1`、`mozjs_sys 153.9.0-0`，引擎实测版本 `JavaScript-C153.9.0`。两个 Cargo 工作区都锁定依赖。GPUI 使用固定的 Zed 版本和 ICU4X 2.4.0 上游发布修订，避免与 SpiderMonkey 依赖的 ICU4X 2.1 冲突。

```sh
npm ci
npm run test:core
rustup target add wasm32-wasip1
# 需要 WASI SDK 35、Python Playwright 和对应浏览器
WASI_SDK_PATH=/path/to/wasi-sdk npm run test:core:web
python3 tools/prepare_gpui_source.py --fetch --profile android
cargo build --locked -p cavetto-dev-cli
cargo build --locked -p cavetto-dev-host --bin cavetto-dev-host --no-default-features --features spidermonkey
```

[Servo 预编译归档](https://github.com/servo/mozjs/releases/tag/mozjs-sys-v153.9.0-0) 的六个 Cavetto 目标已固定到 [tools/mozjs_prebuilt_manifest.json](../../tools/mozjs_prebuilt_manifest.json)，由 [tools/verify_mozjs_prebuilt.py](../../tools/verify_mozjs_prebuilt.py) 校验。iOS 没有对应预编译归档，继续使用 iOS-only 源码构建（见 [tools/e2e/ios_spidermonkey.py](../../tools/e2e/ios_spidermonkey.py)），清单同时固定源码 crate 的 SHA-256。

校验器还检查根工作区和独立 Worker 工作区的 Cargo.lock。两者都必须从本地 cavetto-spidermonkey 经同一份 crates.io mozjs 绑定解析到固定的 mozjs_sys。允许目标特性和宿主依赖不同。锁文件只能验证构建输入，运行版本、代次和同源应用行为另由[双宿主联测](../product/features/FTR-ECO-005-independent-apps.md#one-project-from-development-to-installation)检查。

| Cavetto 目标 | 来源 | 资产 / 源码 crate | SHA-256 |
|---|---|---|---|
| linux-x86_64 | prebuilt | `libmozjs-x86_64-unknown-linux-gnu.tar.gz` | `a8b13b584ad1ad54fa105f8dd989a9324a9cafd70d2fdd713b0d05f370e89580` |
| windows-x86_64 | prebuilt | `libmozjs-x86_64-pc-windows-msvc.tar.gz` | `3113bf5e0e8dd308e2df2af30a5ae9d1654c4f8ff77fdab05cf71c25e4003fa1` |
| macos-aarch64 | prebuilt | `libmozjs-aarch64-apple-darwin.tar.gz` | `462a95acb9a78c19069ea68cae3f5fdec70e347ac80aa46dcd114195c61fc8b8` |
| android-aarch64 | prebuilt | `libmozjs-aarch64-linux-android.tar.gz` | `1dda3c946e8917e0acb52359d8b47071cac3ce0e51d9ca0bb9e4d4132b4667f0` |
| ios-aarch64 | source | `mozjs_sys-153.9.0-0.crate` | `19b4ff0a56583210227c1f036bea7101d4c0d11f3b1c18281ed5f0df8a90abde` |
| web-wasm32 | prebuilt | `libmozjs-wasm32-wasip1.tar.gz` | `54a9e57b4e7bcd19b9779d0e5904604a20a176c8280a22c12c3017e7fa4aac0a` |

本地或发布环境按以下方式复用同一条校验链（不展开归档、不改写源码 crate）：

```sh
# 仅校验清单结构和六个目标定义（离线）
python3 tools/verify_mozjs_prebuilt.py

# 对照 GitHub Release 资产摘要，确认上游没有替换归档
GITHUB_TOKEN=<token> python3 tools/verify_mozjs_prebuilt.py --remote

# 下载缺失的预编译归档并逐字节校验 SHA-256；iOS 源码 crate 缺失时可显式跳过
python3 tools/verify_mozjs_prebuilt.py --fetch-dir .cavetto/mozjs --allow-source-missing \
  --report target/reports/mozjs-prebuilt.json

# 对已有归档目录离线复验
python3 tools/verify_mozjs_prebuilt.py --verify-dir .cavetto/mozjs --allow-source-missing
```

### 独立调试器验证

`npm run test:core:debugger` 构建独立的 [SpiderMonkey 调试程序](../../crates/cavetto-spidermonkey/examples/debugger.rs)。装有 WASI SDK 35 和 Playwright 的环境可以运行 `WASI_SDK_PATH=/path/to/wasi-sdk npm run test:core:debugger -- chromium firefox webkit`。报告位于 `target/reports/core-debugger.json`。

- 调试程序在单独的 Realm 内安装 `JS_DefineDebuggerObject`，只允许测试控制器经标准输入与固定示例交互。目标脚本看不到调试器和传输函数。断点使用 `Debugger.Script.getLineOffsets` 和 `setBreakpoint`。控制器收到暂停后才发送操作。
- `board.js` 第 3 行停下时局部变量 `next` 为 7。先发送过期编号，要求被拒绝。再将值改为 12，验证表达式返回 13。单步到第 4 行后变量为 24，继续执行返回 24。另一轮暂停后断开，程序按原始值返回 14。浏览器测试还会在暂停时驱动第二个 Settings Worker 切换主题。
- 这是 SM5 的引擎实验，使用固定脚本。真实应用的 Dev CLI 附加、授权、源码映射和回放仍需单独完成。禁止将此实验当成产品 L4 调试通过。

## 交付范围

`npm run dev`、`npm run dev:core` 和 `npm run dev:core:web` 都使用 SpiderMonkey。Linux 开发包的 `./start`、`./start web`、`./start motion` 分别进入本体、浏览器服务和动画实验。Android 开发包默认启动本体。桌面和移动 Dev Host 的 Cargo 默认特性、Web 预览及移动验收入口均选用 SpiderMonkey。旧版分发工作流显式传入 Hermes 参数，保留 HBC 基线复验。两条开发路径并存期间，先用 Dev CLI 确认目标引擎。

## 运行本体

桌面用 `npm run dev:core`，Web 用 `npm run dev:core:web`。两者均默认加载 [示例订阅](../../apps/foundation/welcome.xml)。前者支持 `-- --feed /path/to/feed.xml`，后者支持 `-- --feed=/path/to/feed.xml`。启动之后可运行 `target/debug/cavetto-dev debug targets` 确认引擎，然后执行 `acquire`、`query --id article-title`、`act collect --action click`、`act save-as --action click` 和 `act save-documents --action click`。用 `query --id file-receipt` 查看结果。使用默认 ready 文件时只启动一个开发宿主。

`cavetto-dev matrix` 按当前目标返回平台、引擎、配置和调试能力。未连接平台的字段为 `null`，不据此判断通过或失败。在 Web 桥上目标为 web / wasm32，开发工具运行机器的架构单独记录。可用 `cavetto-dev capabilities` 交叉核对回放与帧调试。两条命令描述宿主能力，操作结果还要看实际验收报告。采集脚本中的 `cli_act_round_trip_ms` 包含启动 CLI 和 RPC 等待时间，不能用于推断触摸到屏幕显示的延迟。

- 桌面导出到 `.cavetto/core/apps/foundation/{Documents,Archive}`。文件管理器先在同目录写临时文件，原子提交时禁止覆盖，完成后重新读回。
- Web 使用 `http://127.0.0.1:8788/` 固定来源。四个 Worker 分别运行 Shell、Reader、Board、Files。GPUI 使用另一份 WebAssembly 模块。需要 COOP/COEP、SharedArrayBuffer、WebAssembly 和 WebGL。Chromium 和 Firefox 使用 OPFS 与 Web Locks，当前 Playwright WebKit 缺少 OPFS，使用 IndexedDB 的唯一键和事务保存字节。后者是站点内的资料库条目。清除站点数据会删除该浏览器里的资料。
- 移动开发包内嵌上述示例，可以在打包时设置 `CAVETTO_DEV_FEED_XML`。验收脚本默认使用示例。只在隔离测试设备安装调试包。Dev Host 使用本机回环端口和开发凭据，不能作为生产包分发。

## 签名安装、更新和恢复

桌面与本地 Web 桥可从同一受信发布者安装 Shell、Reader、Board 和 Files 的整组 release 源码。该方式使用单独的安装目录。以下示例在临时目录生成本地测试密钥。私钥仅在签名时使用，请勿放在仓库、安装目录、分发包或 Web 目录里。公钥由操作者独立指定。正式分发还需要发布者管理和各平台签名。

```sh
# 仓库内用 target/debug，Linux 解压包改用 bin
BIN=target/debug
D=$(mktemp -d)
"$BIN/cavetto-dev" release keygen --secret "$D/sign.pk8" --public "$D/publisher.pub"
"$BIN/cavetto-dev" release pack --dist dist --secret "$D/sign.pk8" --version 1 --out "$D/v1.cavetto"
"$BIN/cavetto-dev" release stage --installation "$D/library" --public "$D/publisher.pub" --package "$D/v1.cavetto"
"$BIN/cavetto-dev-host" --installation "$D/library" --publisher-key "$D/publisher.pub" --feed apps/foundation/welcome.xml
# 查看状态，可在宿主运行时使用另一终端并指定同一目录
"$BIN/cavetto-dev" release status --installation "$D/library"
# 也可在关闭桌面版后启动本地浏览器桥，打开其输出的地址
"$BIN/cavetto-web-bridge" --installation "$D/library" --publisher-key "$D/publisher.pub" --feed apps/foundation/welcome.xml --web-listen 127.0.0.1:8788
```

也可使用 `npm run dev:core -- --installation="$D/library" --publisher-key="$D/publisher.pub"` 或同样参数的 `npm run dev:core:web`。安装模式不监听或重新打包应用源码。

- 上述签名仅覆盖四个应用的源代码、接口、兼容性和版本信息。宿主、引擎、浏览器资产和本地开发环境由操作者信任。当前只接受固定的四项 Feature 和数据格式 1，拒绝需要迁移的更新。每次启动重新验签，刷新仍使用同一份已验证内容。
- 关闭宿主后，用更大版本号和新输出路径重复打包、暂存。新版本先进入试运行，Reader 有内容、监听器和有效布局且宿主报告绘制后才会激活。试运行中断时再次启动，检查 `recovery` 和当前版本。首次安装没有可退回版本时需重新暂存。
- 关闭宿主后，`"$BIN/cavetto-dev" release rollback --installation "$D/library" --public "$D/publisher.pub"` 选择上一个兼容版本，仍需启动验证。只回退代码。当前数据和已确认的最高版本号都会保留。
- `release uninstall` 使用与回滚相同的参数。停用并清理已验证的安装包，轮换开发宿主授权记录，保留安装身份、发布者、用户数据和导出文件。重新暂存最高版本的原包或更新版本可恢复。桌面文件位于安装目录的 `data/<安装标识>/apps/foundation` 下。浏览器资料库按来源、配置文件和安装标识隔离，不与桌面互通。
- 验收运行 `python3 tools/e2e/run-foundation-cli.py --signed --out target/reports/signed-native`。浏览器额外传入 `--web-bridge target/debug/cavetto-web-bridge --browser chromium` 并单独指定报告目录。脚本只在测试目录和临时浏览器环境内生成密钥、损坏副本、注入启动异常和修改保存记录。三种浏览器分别执行。

## 验收复现

在 Windows 和 macOS 的独立桌面测试会话中，编译对应的原生目标后使用同一套 `run-foundation-cli.py` 与 `run-uikit-cli-suite.py --native-host`。原生截图可能包含整个屏幕，务必使用隔离的测试桌面。动画验收的 Tab 与 Escape 只发给前台宿主。macOS 需允许截图和辅助功能。此处两种桌面尚未实测。

以下命令用于 Linux，宿主需要 Xvfb、可用的 Vulkan 驱动、Chromium 和 Python Playwright。推荐分别保留各平台报告目录。

```sh
node tools/build.mjs --all
node tools/build.mjs --all --profile=debug
cargo build --locked -p cavetto-dev-host --bins --no-default-features --features spidermonkey
python3 tools/e2e/run-foundation-cli.py
python3 tools/e2e/run-foundation-cli.py --width 390 --height 844 --out target/reports/narrow
python3 tools/e2e/run-uikit-cli-suite.py --native-host target/debug/cavetto-dev-host \
  --expect-engine spidermonkey --out target/reports/sm-uikit.json

# WASI_SDK_PATH 指向 WASI SDK 35。需要与锁文件匹配的 wasm-bindgen-cli。
rustup target add wasm32-unknown-unknown wasm32-wasip1
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build --locked -p cavetto-gpui-web-host --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/release/cavetto_gpui_web_host.wasm
bash tools/build-core-web.sh
for browser in chromium firefox webkit; do
  python3 tools/e2e/run-foundation-cli.py --web-bridge target/debug/cavetto-web-bridge \
    --browser "$browser" --out "target/reports/library-$browser"
done
python3 tools/e2e/run-uikit-cli-suite.py --bridge-bin target/debug/cavetto-web-bridge \
  --expect-engine spidermonkey --screenshots-dir target/reports/sm-web-captures \
  --out target/reports/sm-web-uikit.json
```

### Web Preview 真机浏览器验收

`cavetto-web-bridge` 在 Linux 上链接 `gpui_linux`，需要 xkbcommon 与 X11/Wayland 的开发库。只装运行库（存在 `libxkbcommon.so.0` 而没有 `.so` 软链）时，链接会以 `rust-lld: error: unable to find library -lxkbcommon` 失败；`apt-get install ca-certificates` 之类的运行期依赖无法替代。

```sh
sudo apt-get install -y libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libx11-dev libxcb1-dev libfontconfig1-dev libfreetype-dev
cargo build --locked -p cavetto-dev-host --bin cavetto-web-bridge
cargo build --locked -p cavetto-dev-cli --bin cavetto-dev
```

两个包要分别构建：同一条 `cargo build` 里混用 `-p A --bin x -p B` 时 `--bin` 会过滤掉 `B` 的全部二进制，只留下 `x`。

`run-web-chrome-e2e.py` 不需要 Playwright 或 CDP。它自行拉起 `Xvfb 1280x800x24`，以 ANGLE/SwiftShader 启动真实浏览器，按 bridge 的 `CAVETTO_WEB_BRIDGE_READY` 判定 `engine == "spidermonkey-worker"`，等 `/bridge/state` 的 `frameSeq` 与 `gpui_web` bounds 同时就绪，再用 `import` 截取根窗口（要求 `max_stddev > 8`）并用 `xdotool` 发真实鼠标点击。

```sh
node tools/build.mjs --all --profile=debug
python3 tools/e2e/run-web-chrome-e2e.py --all --tls --suite-dir results/standard-suite
```

`--all` 覆盖 solid、settings-redux 与 81 组件 uikit-showcase；solid 额外跑热重载、`host.input` 空点击、`framework.invoke` 与 `debug targets`。CI 的 `gate1-linux-xvfb-and-web-chrome` 使用同一条命令，本地复跑应与之一致。

2026-12-17 在 Chromium 146.0.7680.31 / SwiftShader Vulkan 1.3 上以 `25ed3f9` 复跑：三套件在 `--tls` 与不带 TLS 两种模式下都通过，`coop_coep`、`engine: spidermonkey-worker`、`frame_capture_ok` 与截图标准差（56.6–62.8）在全部套件成立，solid 的 `db5_reload_persisted`、`fetch_gateway_verified` 与热重载 `gen-3` 也成立。结构化结果见 [Web Preview 本地 e2e 证据](web-preview-e2e-local.json)。

Web 目标有三类内存/时序口径，含义不同，不能互换：

| 字段 | 含义 | 典型值（Chromium 146 / SwiftShader） |
|---|---|---|
| `first_frame_ms` | `navigationStart` → 首个已绘制帧，覆盖 wasm 抓取、SpiderMonkey worker 启动与首帧 | 2.24–2.43 s |
| `browser_tree_rss_kib` | 浏览器进程树 RSS，由 harness 从 `/proc` 采样取中位数（3 次） | 430–538 MB |
| `js_heap_bytes` | `performance.memory.usedJSHeapSize`，仅 JS 堆，不含 wasm 线性内存 | 7.9–14.2 MB |
| `ua_memory_bytes` | `performance.measureUserAgentSpecificMemory()`；本环境请求后不 settle，记为 `ua_memory_unavailable=pending_timeout` | null |

### 跨浏览器矩阵

`--browser chromium|firefox|webkit` 走同一套断言与同一套 OS 级输入/截图；无法满足前置能力的浏览器用 `--allow-unsupported` 记为 `unsupported` 并给出 reason code，不伪装成通过，也不直接判红。

| 浏览器 | 引擎 | COOP/COEP | SharedArrayBuffer | 结果 |
|---|---|---|---|---|
| Chromium 146（ANGLE/SwiftShader） | `spidermonkey-worker` | ✓ | ✓ | PASS 3/3 |
| Firefox 137（CI gate1，Playwright build v1482） | `spidermonkey-worker` | ✓ | ✓ | PASS（solid） |
| WebKitGTK 2.50（Epiphany 42） | `spidermonkey-worker` | ✓（`crossOriginIsolated=true`） | ✗ | `unsupported: shared_array_buffer_unavailable` |

WebKitGTK 的这条限制来自浏览器构建本身：页面已经渲染（`frameSeq=3`、`GPU Host Ready`），但 `SharedArrayBuffer` 未暴露，SpiderMonkey WASI worker 无法启动。失败时 harness 会把根窗口截图和 `/bridge/state` 摘要写进 `results/<suite>/debug-<browser>-<framework>.png` 并打印 `WEB_CHROME_E2E_DIAG`。

Firefox 在本地镜像里装不上（apt 只有 snap 桩、Playwright 下载目录 root-only），由 CI `gate1` 的 Firefox trial 步骤用 Playwright 下载的 Firefox 137 实测：solid 套件通过，`first_frame_ms=3379.74`、`frames_painted=4`、`browser_tree_rss_kib=1896340`、`post_reload_generation=gen-3`、DB5 重载持久化与 Fetch 网关拦截均成立；`performance.memory` 不是 Firefox 的标准 API，因此 `js_heap_bytes` 为 null，`ua_memory_unavailable=measureUserAgentSpecificMemory_unavailable`。该 trial 步骤当前为非阻断（`continue-on-error: true`），且只跑 solid 一套，它不替代 Chromium 的阻断门禁；是否升级为阻断门禁与覆盖三套件仍待决定。

```sh
python3 tools/e2e/run-web-chrome-e2e.py --browser firefox --allow-unsupported --suite-dir results/web-firefox
python3 tools/e2e/run-web-chrome-e2e.py --all --browser chromium --tls --suite-dir results/standard-suite
```

`process_rss_kib` 在 Web 目标上保持 null：原生语义是宿主进程自身 RSS，浏览器里没有对应物。`t4_gpu_present_latency_ms` 仍强制 null（基线校验与 `core_matrix` 双重断言）。

[文章保存测试](../../tools/e2e/run-foundation-cli.py) 默认从仓库夹具读取两篇文章。使用 `--feed PATH` 可以换成本地 Atom 或 RSS。本轮另取 [Rust 官方订阅](https://blog.rust-lang.org/feed.xml) 的本地快照，输入 SHA-256 为 `e8bf6a655513d5a4ad8baa6caed198d1d9453e3c420d29b8cdedbbfeee2fcd88`。订阅会更新，后续输出应随内容变化。

无窗口的跨应用回归执行 `cargo run --locked -p cavetto-foundation-host --example library`。它从 `dist/` 加载四个 release 源码包，使用独立临时目录，验证布局配置损坏时恢复默认值、跨应用与同应用旧输入拒绝、取消后再次保存和工作区重建。Android ARM64、x86_64 均已链接完整宿主。Android 35 x86_64 另用 NDK 构建该例，将二进制、libc++_shared.so 与四个包及清单复制到一次性模拟器，使用 adb shell 在其本地文件系统内运行。测试进程在 Android 上直接加载 SpiderMonkey。

移动端使用全新测试模拟器、对应 SDK、NDK r30 或 Xcode 和已构建的 Dev CLI。Android 使用 cargo-ndk 与 Gradle 的标准路径。现有 debug APK 也可以直接用 `--apk PATH`。移动脚本会检查现有资料库，保留导出文件。仅在全新的竖屏 Android 手机模拟器上追加 `--android-system`，执行系统触摸、切到后台、同进程返回、横竖屏切换与恢复，按布局宽度、文章标题和系统截图检查结果。脚本对真机拒绝执行该组模拟器控制。Android 验收依赖可调试包的 `run-as`。脚本会重启测试应用。

```sh
python3 tools/e2e/run-android-e2e.py --engine spidermonkey --framework foundation --abi x86_64 --profile debug
python3 tools/e2e/run-ios-e2e.py --engine spidermonkey --framework foundation --profile debug
```

### 六端工作流

[独立验收工作流](../../.github/workflows/cavetto-core-acceptance.yml) 支持手动触发及 `codex/core-spidermonkey-48` 独立测试分支推送。六个作业分别面向 Linux、Windows、macOS、Linux 浏览器、Android 35 x86_64 模拟器、iOS ARM64 模拟器。每个作业保留目标名称、检出提交、工具链和可用的 JSON 与 PNG。某个作业失败时保留其余作业的结果。工作流已经通过本地 actionlint 1.7.12 检查，并在独立分支执行。运行记录及失败复验见[跨平台验收与运行包](CORE_ACTIONS.zh-CN.md)。桌面和 Web 用例包括签名更新和 UI Kit 动画，各端都会在本体内检查指示条中途反向、输入与文件回读。移动作业分别启用 `--android-system` 和 `--ios-system`，当前实测状态见[移动端复验](CORE_MOBILE_VERIFICATION.zh-CN.md)。即便工作流全部通过，仍需独立验证物理设备、触摸、硬件显示、发布签名和未覆盖的生命周期场景。

## 首轮本地实测与限制

结构化证据见 [Core 验收快照](core-spidermonkey.json)。独立 Core 工作区的 2 个集成测试、主工作区的 55 个测试（包含安装、保存恢复、Scene 事务、跨表面输入、Dev Runtime 和 CLI）、54 个 Python 工具测试均通过。另有协议测试、TypeScript 属性与契约测试，以及 Node 工作负载。验收快照保留实际结果，功能目录保持部分验证状态。


- 签名安装流程在 Linux、Chromium、Firefox 和 WebKit 分别完成 24 次 Dev CLI 输入。单独测试包把界面上的版本文字从 Top tabs v1 改为 Top tabs v2。五次首帧确认的版本序列均为 1、1、2、1、2。第二次确认前有一次签名有效但启动抛错的 v2 试运行。受损的副本被拒绝，持锁期间卸载也被拒绝。正常卸载清除三个受管安装包并轮换开发授权记录。重装后旧收藏可读、原文件未被改写，归档读回与初始保存内容一致。开发授权文件已轮换的验证不包含 OS 级权限撤回。
- WebKit 独立运行时五次成功启动从导航到桥接状态报告首帧分别为 39,900、29,496、41,068、31,784、30,602 毫秒。此处包括本地请求、WASM 模块加载、四个应用实例启动、GPUI 渲染和轮询。24 次 Dev CLI 操作的往返中位数约为 1,641 毫秒。记录保留这些慢样本，性能门槛尚未通过。
- 独立调试程序在 Linux x86_64、Chromium、Firefox 和 WebKit 通过了局部变量读写、表达式求值、过期编号拒绝、单步、继续及断线恢复。三个浏览器同时验证暂停期间另一个 Settings Worker 仍能改变主题并提交新场景。
- 真实订阅的首篇为 **Announcing Rust 1.100.1**。Linux 和三种浏览器实测 20 次 Host 输入，含切换文章、翻页、加入暂存板、切换布局、取消、保存、同名冲突、刷新、冷启动、归档和移除引用。保存结果为 `Documents/article-257fee929404f991.txt`，1,174 字节，SHA-256 为 `257fee929404f99139f8dbca08ffc9fd429a06165a6eb2bece1a63a9e3b5ee02`。测试代码单独读回字节，改写临时环境里的导出文件后验证冲突，再比较 Archive 的原始内容。浏览器重启指关闭页面和桥接进程后以相同来源和浏览器上下文重开。
- Linux 桌面实测 GPUI、Xvfb、Mesa 软件渲染。窄窗口覆盖布局。真实 X11 鼠标和 Dev CLI 点击 Settings 均改变主题。Core 单独启动 Solid 和 Redux 两个实例，节点数分别为 82 和 62。测试包含摘要错误、旧代次拒绝、失败换代、健康探针授权与拒绝、Promise、死循环中断、关闭和异常恢复。
- 浏览器实测 Linux 上 Chromium 156.0.8078.79、Firefox 153.0、WebKit 26.5。独立检查 Worker 中两份 Settings，并用 GPUI Web 运行本体。WebKit 测试环境与 Apple Safari、iOS 分开记录。
- [组件验收](../../tools/e2e/run-uikit-cli-suite.py) 在 Linux 和 Chromium 通过。81 为组件目录总数，脚本覆盖输入与集合控件、10 组浮层和配套元素、弹簧、暂停与继续、结束与取消、共享元素 FLIP、虚拟时钟和轨迹、过渡与重新挂载。截图和帧号属于 Host 证据。物理显示延迟 T4 未测量。
- Android 已在 Linux 使用 Rust、NDK `30.0.16248370`、API 31 链接 arm64-v8a 和 x86_64 的实际宿主，启用 `--no-undefined`。本机首轮没有 Gradle，包使用仓库 Activity 和清单、Android Build Tools 35 的 D8、AAPT2、zipalign、apksigner 构建。两份调试包的 v3 签名和 16 KiB ZIP 对齐已用 Android 工具验证。分别检查 ELF 架构，核对 Shell、Reader、Board、Files 四个内嵌脚本与本地 debug 构建逐字节相同，检查保存记录与新版能力矩阵的标识。没有 KVM，Android 35 使用软件模拟。系统服务在两次启动时均被 Watchdog 重启。首次记录主线程阻塞 86 秒。未进入可验收的图形会话。此前单独编译的 x86_64 无窗口示例在 Android 上读回了和 Linux 一致的 194 字节示例文章，SHA-256 为 `8930efcadf1d4e1cdec089a19732b3a7b3814651260198199f8bc4f9cd9451df`。无窗口示例早于本轮 APK，不能证明这两个新包启动成功，也不含 GPUI 窗口、系统触摸、动画或真实 ARM64 设备。
- iOS 仅检查依赖图无 JIT，尚需 Apple 工具链和设备。
- 额外使用 Chromium 以 debug 包和内置示例走完整流程，保存结果与 Android 无窗口示例一致。Linux 开发包中桌面本体、动画窗口和 Web 桥均通过启动检查。Dev CLI 实测 Linux 与 Web 各自只标记一个活动目标，其余五端的输入、绘制和调试能力标为未测。签名用例和调试实验分阶段执行，部分报告早于能力矩阵更新及 Web 模块并行编译。未做同一提交的六端发布验收。本轮没有合并远端 PR。开发路径已启用 SpiderMonkey。打包基线保留 Hermes，进入 SM7 前仍需补齐六端产品、调试、性能和发布证据。开发工具只适用于可信会话。

### 本体导航反向与 Web 桥回归

用下面两条命令分别复测桌面和 Web。另两种浏览器将 `chromium` 换成 `firefox` 和 `webkit`，分别指定输出目录。要把检查放在文章流程开始前，使用 `--motion` 代替 `--motion-only`。

```sh
python3 tools/e2e/run-foundation-cli.py --motion-only --out target/reports/sm-navigation-native
python3 tools/e2e/run-foundation-cli.py --motion-only --web-bridge target/debug/cavetto-web-bridge \
  --browser chromium --out target/reports/sm-navigation-chromium
```

在 880 × 680 窗口以 Dev CLI 输入从 Reader 切到 Board，在 90 毫秒时立即切回 Reader。记录两条轨道的计算宽度、GPUI 布局宽度、时钟位置和中断、重新启动、结束事件。验证轨道从中断值开始后恢复实时模式。下表为 Linux、Chromium、Firefox 和 WebKit 各自测得的布局宽度，四次结果相同。

| 虚拟时钟累计推进（毫秒） | Reader | Board |
|---|---:|---:|
| 45 | 21 | 13 |
| 90 | 11 | 23 |
| 135 | 20 | 14 |
| 180 | 27 | 7 |
| 270 | 34 | 0 |

90 和 135 毫秒各有一张 Host 截图。按默认主题色独立测量四个目标共八张截图的两条指示线，均与宽度记录相同。这是虚拟时间下的视觉证据，不代表实际播放帧率。首轮在虚拟时钟停住而轨道仍活动时 GPUI 仍可请求重绘。后续修改见 K07 增量。空闲功耗和物理显示延迟没有通过验收。

首次 Chromium 运行在并行编译时超过 6 秒推进期限。隔离编译后，Chromium 两种窗口尺寸与 Firefox 均在点击 Board 时超过 8 秒输入期限。原桥接逻辑等待所有后续帧上报完毕，持续绘制时操作可能一直等不到返回。现改为等到当前操作对应的上报完成，把较新的帧交给下一轮。原期限保持不变，三个浏览器均通过复测。ZIP 的 `failures/` 保留失败操作和时钟状态。早期的常规、签名与 UI Kit 报告均在这次 Web 桥修复之前生成。

### 保存中断和恢复

原生和 Web 在写入导出文件之前记录目标文件夹、SHA-256、字节数，结束时记录结果。文件管理器重启后核验最近一次已确认的请求，未完成写入不自动重试。已确认的保存结果必须与磁盘内容一致。完成记录缺失但文件存在且匹配时显示 `recovered`，只能确认现在的内容。记录损坏、文件缺失或内容不符时显示 `unknown`。对已报告的同名冲突保留冲突状态。原生测试使用子进程在实际文件提交前后分别退出。界面测试在真实保存之后移除测试资料库中的完成记录，再刷新并验证匹配和外部改写两种情况。两者取证方式不同。

### 已发现的回归与复测

- Web 调试菜单只枚举 debug 包，导致启动 release 本体后刷新跳转到第一个示例。现在保留活动路径，测试核对刷新后应用、布局和收藏。
- 在同时编译和软件模拟 Android 的负载下，Firefox、WebKit 曾在刷新时超时。四个实例现在并行准备，初次启动和换代各有 30 秒总准备期限。Dev CLI 的 reload RPC 留出 40 秒等待返回，普通命令仍为 15 秒。等待时间是错误处理期限，不代表性能目标。
- Playwright WebKit 26.5 的临时和持久化浏览器上下文都缺少 `navigator.storage.getDirectory`，保留 Web Locks 和 IndexedDB。已通过 IndexedDB 独立读回、外部改写、唯一键冲突和冷启动恢复。
- WebKit 在并行构建时两次未能在 40 秒内报告第一帧。并行准备 GPUI 与引擎模块后可以进入应用，但重载时另有一次触发 30 秒执行期限。隔离并行编译后已完成整套用例。测试现在为初次页面加载、模块编译和首帧共保留 90 秒，并记录两个初始化阶段及首次从桥接状态读到帧的用时。单次 Worker 执行和重载期限独立保留。这些超时属于失败样本。
- 同时编译与浏览器验收时，X11 在布局就绪后曾返回 211 字节的空白 PNG。当前脚本保存首张异常截图，在限时内重新获取真实画面并校验 Dev CLI 返回的摘要。
- Linux 打包后曾在高负载下 12 秒内尚未绘制首帧。解压后单独启动，使用 CLI 等待真实窗口节点和有效布局再检查。此结果不能证明启动性能达标。

## 离线复核本轮证据

在源码目录中用 Python 3.11 或更新版本运行下面的命令。证据 ZIP 附有同一份 `verify_core_evidence.py` 及其 `e2e/foundation_motion.py` 依赖，解压后请保持相对路径。只检查报告与截图时省略 `--downloads`。`--pixels` 使用 Pillow 读取 PNG 并测量指示条，不安装 Pillow 时省略该选项。如果同时提供开发包目录，工具还会逐个核对 Linux 和 Android 下载文件的 SHA-256，再从每份 APK 读出两份 ELF，检查架构和 LOAD 段的 16 KiB 对齐，并用记录的偏移与长度重新计算四个嵌入脚本的 SHA-256。签名与 ZIP 对齐只核对构建时的检查结果，复测需使用 Android Build Tools 的 `apksigner verify --verbose` 和 `zipalign -c -P 16 4`。

```sh
python3 tools/verify_core_evidence.py /path/to/Cavetto-Dev-CLI-evidence.zip --downloads /path/to/packages --pixels
```

本轮同一份 Rust 订阅共 10 次流程、222 次已确认路由的输入。包含 5 次常规流程、4 次签名流程和修复 Web 桥后 1 次 Chromium 签名与动画组合流程。四次独立导航检查另有 8 次输入。Chromium 使用仓库短文章时另走过 25 次输入，保存 79 字节，复核时与 Rust 文章分开。ZIP 还包含组件和动画、调试器、无窗口示例、能力矩阵等报告。87 张有效截图之外，保留了一张 X11 空白失败帧。检查器针对本轮快照验证报告之间的一致性。它不能鉴定证据来源，也不会把已记录的结果转移到另一版本或设备上。

### 使用相同的订阅复测

证据包内的 `inputs/rust-blog.xml` 来自 [Rust Blog Atom](https://blog.rust-lang.org/feed.xml)。以下命令以本地文件导入本轮快照，无需访问最新订阅。最终组合流程执行 26 次 Dev CLI 输入，包含翻页、导航反向、保存与恢复、试运行失败、升级、回滚、卸载、重装、归档与移除。新版本与旧版本导出的文章均为 1,174 字节。使用默认测试文件时首篇只有一页，会跳过翻页。

```sh
python3 tools/e2e/run-foundation-cli.py --motion --signed --feed /path/to/inputs/rust-blog.xml \
  --web-bridge target/debug/cavetto-web-bridge --browser chromium --out target/reports/combined-web
```

## K07 本地保存任务增量

本轮的[任务验收快照](core-save-tasks.json)和独立证据包记录了对同一份 Rust 订阅的复测，覆盖 Linux 隔离 X11 桌面和三个浏览器。每个目标都是新库，均执行 35 次 Dev CLI 输入。测试在真实的库写入锁上制造竞争。锁的持有者在测试脚本中，写入与回读均由实际存储实现处理。没有向产品代码加入人为延迟。

| 目标 | 存储 | 等待后再观察 | 取消后新增文件 | 重试、归档回读 | 五次导航至 Host 首帧（毫秒） |
|---|---|---|---|---|---|
| Linux x86_64 | 应用私有目录 | 同一任务与修订 | 0 | 1,174 字节 | 未记录 |
| Chromium 156 | OPFS | 同一任务与修订 | 0 | 1,174 字节 | 17,088、11,316、12,310、11,896、10,707 |
| Firefox 153 | OPFS | 同一任务与修订 | 0 | 1,174 字节 | 19,823、17,479、17,413、16,899、16,156 |
| WebKit 26.5 | IndexedDB | 同一任务与修订 | 0 | 1,174 字节 | 36,513、29,380、33,688、40,122、27,479 |

1. Reader 采集引用后，Board 发起保存。先验证选择位置前取消。再次选择 Documents 后，任务 1 进入等待。切换导航布局，离开 Files，在 Board 再次点击 Save as。返回 Files 时仍是任务 1，修订号为 1，已准备 0 字节，总计 1,174 字节。Reader 中不能找到该任务或取消控件。
2. 取消后等到终态回执，再检查原目录或浏览器存储没有创建导出文件。任务 1 的终态修订号为 3。首轮测试发现空回执没有文本高度，在终态出现前不能据此判断失败。首轮界面在取消后仍显示 Finished 和源大小，现已明确提示未创建文件。证据保留首次失败日志、歧义截图与回滚时的空白帧。
3. 重试创建任务 2。释放竞争锁，原生端完成临时文件写入与无覆盖提交，浏览器完成字节校验及实际存储。最终修订号分别为 6 和 5。各端均独立回读导出，摘要为 `257fee929404f99139f8dbca08ffc9fd429a06165a6eb2bece1a63a9e3b5ee02`。其后继续测试丢失完成记录、外部更改、冲突、签名试运行故障、更新回滚、重装、归档与移除。
4. 四个目标分别验证 90 毫秒时的导航反向。虚拟时钟只在显式推进时安排动画重绘，持续活动的轨道不会独自驱动静止时钟。四次运行的 48 张截图各有 Dev CLI 描述文件。每组两张中间帧可用离线检查器的 `--pixels` 选项测量。采集的是 Host 布局和画面，不能推导物理显示时延。

使用证据包的 `inputs/rust-blog.xml`，按下列命令复测。默认测试文件只有一页，跳过翻页。此轮只在上述四个目标验证保存竞争。后续移动端竞争测试由独立脚本接入。

```sh
python3 tools/e2e/run-foundation-cli.py --task --motion --signed --feed /path/to/inputs/rust-blog.xml --out target/reports/k07-native
python3 tools/e2e/run-foundation-cli.py --task --motion --signed --feed /path/to/inputs/rust-blog.xml \
  --web-bridge target/debug/cavetto-web-bridge --browser firefox --out target/reports/k07-firefox
python3 tools/verify_core_evidence.py /path/to/Cavetto-K07-Dev-CLI.zip --downloads /path/to/K07 --pixels
```

组件套件在 Linux 桌面和 Chromium 分别复跑，覆盖 10 组浮层、弹簧、补间动画、共享元素、过渡与重新挂载、时钟和轨迹。两端另有 10 张截图。Foundation 的 7 项测试、GPUI Host 渲染器的 4 项测试以及 54 项 Python 工具测试通过。新增的 GPUI 断言确认虚拟时钟下活动轨道仍可读，固定时间不会触发下一帧请求。解压独立 Linux 开发包后，在临时数据目录中启动桌面和动画窗口，Dev CLI 分别读到文章标题和组件标题栏的有效布局。Web 服务的 COOP、COEP 及两份脚本和引擎模块摘要与预期一致。Web 应用交互在浏览器套件独立执行。Linux 桌面和 Web 桥、原生 APK 与首批构建的摘要分别保存。Android 两个架构均需补充使用新包的界面、触摸和生命周期实测，首批无窗口数据不转作本轮验证。

同一代 Workspace 只允许一个活动保存任务。Files 订阅最新快照，切走后仍能在返回时读取。中间状态可以合并，修订号仅在单个任务内比较。原生单元测试还覆盖取消与提交竞争、晚观察者和被占用的库。等待者取消时不修改当前写入者的日志。提交已经开始后只接受存储回执。这里没有提供通用 Task 事件流、跨进程重放、多任务历史、远程存储或系统后台执行保证。

## 本地 K07 阶段按 #48 验收点跟踪

| 验收点 | 已有可复查行为 | 仍需完成 |
|---|---|---|
| K01、K08 | 启动、导航、切换侧栏与顶栏，重启保留选择 | 可安装 Skin、独立撤销授权、跨进程任务恢复 |
| K02、K03 | Ed25519 验签、固定接口依赖和身份检查、试运行激活，各实例单独运行，拒绝过期输入 | 独立提供方与可选依赖协商、更完整的权限和资源租约 |
| K04、K05 | Shell 和一个活跃提供方组合，节点编号隔离，按身份限制操作，Files 拥有选择器 | 多根焦点和捕获、提供方动画轨道命名空间、通用意图路由 |
| K06、K07 | 本地文件导入、按内容引用、异步保存、任务快照与重新观察、确认前取消、确认后提交前取消、冲突与回读、中断后核验 | 在线订阅、远程目标、通用事件游标与多任务恢复 |
| K09–K11 | 超时中断、试运行故障恢复、同格式更新回滚、卸载保留数据、重新安装及开发授权轮换 | 内存强限制、系统撤权、跨格式迁移、移动端安装及恢复 |
| K12–K14 | Dev CLI 输入、读场景、截图、刷新、动画轨迹、跨端报告 | 调试器接入真实应用、完整回放、六端实机输入与生命周期、负载和物理呈现指标 |
