# Cavetto 移动端与文章引用复验

> **Status:** 移动端验证证据快照（修订范围限定）；现行状态以 [产品目录](product/catalog.json) 为准。

GitHub 上的 Android 及 iOS 构建、系统检查和首次失败单列于[跨平台验收与运行包](CORE_ACTIONS.zh-CN.md)。

本轮沿用 [K07 本地保存版本](CORE_VERIFICATION.zh-CN.md#k07-本地保存任务增量) 的应用、SpiderMonkey、GPUI 和 Dev CLI。脚本变更用于连接目标、驱动业务和记录失败。对应 [#48 交付计划](CAVETTO_CORE_IMPLEMENTATION_PLAN.md) 的 K01、K05–K08 和 K13。每个目标独立记录。Linux 桌面窄窗口和浏览器不能作为移动系统通过依据。

## 文章引用与布局恢复

以下四个目标各运行三次启动、21 次 Dev CLI 输入和 5 次窗口截图。启动一使用原文，收藏两次只有一条暂存引用。在 Files 未确认位置时离开，再次进入只能看到取消回执，磁盘或站点资料库没有新增导出文件。返回 Board 并确认保存，切换侧栏后，仅在隔离的测试资料库将已存的布局选择改成无效类型。

第二次启动把正文中的 Original 改为 Revised，保留标题和链接。Shell 回到默认顶栏，Board 标记旧引用不可用。点击另存时，未出现位置选择器，原文件保持不变。重新采集得到第二条引用。新正文单独保存，确认两个文件逐字节匹配。第三次启动恢复原文。两条引用中只有原文可解析。移除两条暂存记录后，从 Files 清单和实际存储再次确认两个文件均保留。

| 目标 | 存储 | 三次启动至 Host 首帧（毫秒） | 结果 |
|---|---|---|---|
| Linux x86_64 隔离 X11 | 私有目录 | 未记录 | 通过 |
| Chromium 156 | OPFS | 20,130、15,275、13,741 | 通过 |
| Firefox 153 | OPFS | 36,536、31,467、26,751 | 通过 |
| WebKit 26.5 | IndexedDB | 48,829、43,393、40,318 | 通过 |

两份导出分别为 67 字节和 66 字节，SHA-256 分别为 `78acea3db99b358c2826cc2bb508024d065f8c83dc33df23b648d18ae0849346` 和 `4e0c0d79c806ec21a283eabbd4a2b500d1022aa6d12e0ebf362141cd8a21b6a1`。每次均采用真实的本地测试 RSS，读写限于临时目录和独立站点数据。浏览器均由 Linux 上的 Playwright 启动。WebKit 首次未通过系统依赖检查。用动态加载器确认工作区的 `libGLESv2.so.2` 可以加载后，通过本地动态库路径并跳过 Playwright 预检复试，完整流程通过。运行期间另有 Android 软件模拟负载。计时不代表物理显示时延。

```sh
python3 tools/e2e/run-foundation-cli.py --references --out target/reports/references-native
for browser in chromium firefox webkit
do
  python3 tools/e2e/run-foundation-cli.py --references --web-bridge target/debug/cavetto-web-bridge \
    --browser "$browser" --out "target/reports/references-$browser"
done
```

## 窄窗口对照与首次失败

Linux 使用 384 × 779 逻辑像素的隔离 X11 桌面，debug 包和与移动开发包相同的示例订阅。初次驱动未显式指定框架，桌面 Host 按 `--feed` 载入四个应用，但能力矩阵中的框架字段沿用 `solid`。现已显式传入 `--framework foundation` 并检查目标字段。带新检查的首次复测与 WebKit 同时运行，Host 在 10 秒内没有收到热重载完成回执。保留这次失败，不推断目标是否在超时后完成切换。退出浏览器负载后使用原超时单独复测，30 次 Dev CLI 输入、9 张截图、两次启动、一次热重载、保存取消与重试、摘要和文件回读均通过。此结果不排除负载下再次超时。

```sh
python3 tools/e2e/run-foundation-cli.py --width 384 --height 779 --profile debug \
  --feed apps/foundation/welcome.xml --task --motion --out target/reports/mobile-control-retry
```

## 移动系统验收入口

仅用于隔离测试环境。先按[构建说明](CORE_VERIFICATION.zh-CN.md)准备 SDK、工具链、开发包和 Dev CLI。

```sh
python3 tools/e2e/run-android-e2e.py --engine spidermonkey --framework foundation \
  --abi x86_64 --profile debug --android-system --out-dir target/reports/android
python3 tools/e2e/run-ios-e2e.py --engine spidermonkey --framework foundation \
  --profile debug --ios-system --out-dir target/reports/ios
```

两个系统脚本都启用 `--motion` 和 `--task`。移动端用系统截图，Dev CLI 核对引擎、应用、命中节点和场景修订，系统侧另读沙盒中的真实文件。每次冷启动保存一份矩阵。每次输入成功后以原子替换写入 `mobile-session.json`，使后续失败不抹去前序记录。仅完整通过后才生成 `report.json`。

- Android 使用全新竖屏可调试 AVD，系统模式检查模拟器身份及已有安装。通过 `adb input tap` 按真实布局中心点击，按 HOME、重回前台并检查进程与文章，锁定横屏和竖屏后恢复原旋转设置。竞争写入者使用 `run-as` 和系统 `flock` 临时占用真实保存锁。未确认目标为模拟器前不会启动该组控制。
- iOS 使用 Xcode 当前可用的 iOS 16 或更新 iPhone 配置，新建一次性 Simulator。切到系统设置后再回到原进程，比较去掉状态栏的两次画面差异和文章标题。保存竞争依赖 macOS 与 Simulator 共享的数据容器和 `flock`。只关闭和删除本次创建的模拟器。本地 Linux 工作区没有 Xcode，Apple 构建在 GitHub 上运行。后台切换和脚本单元测试不能代替系统触摸。
- Android 和 iOS 的开发包仍使用内嵌应用包。签名业务包安装更新、系统撤权、真实后台任务、真机手势与物理呈现均需另行验证。
