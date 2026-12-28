# 同一提交的 Linux 与 Web Preview 交互包

2026-12-28 UTC · 本机 Linux x86_64 · `90ab762247c4db20a98223c317644c412cf88ec1` · M1-CI 与 M1-RUNE

**两份解包后的示例都能启动，Solid 设置页的真实点击都能切换主题。** Linux 用私有 Xvfb 中的 X11 客户端窗口，Web Preview 用本机 Linux 桥和 Chromium 156.0.8078.79。首次 Web 点击误投标题，点击检查超时。下面保留首败、诊断和独立复跑。

| 下载包 | 字节 | SHA-256 |
| --- | ---: | --- |
| Cavetto-90ab7622-linux-x86_64.tar.gz | 57,452,006 | `82a1ce18244e98489af7a81d9dc02d9d82bd9e62dc2da46308e304e7e7e2ecc5` |
| Cavetto-90ab7622-web-wasm32.tar.gz | 52,694,155 | `1621649994a204e7dfae8267affb75a4f8684bd7d0e0a78ca4df4f56e8386268` |

[打包工具](../../../../tools/package_interactive.py)组合 Release 宿主和调试 JavaScript。两包里的 Solid 设置、Redux 设置和 UI Kit 示例所对应的 JS、清单及源码映射共九项逐项同哈希，与构建输出一致。按[跨平台工作流](../../../../.github/workflows/cavetto-cross-platform-runtime.yml)在 Linux 归档前对 CLI 与宿主运行 `strip`。复核时用 GNU strip 2.44 从两份原始二进制分别生成临时副本，摘要与包内相同。Web 桥直接匹配原始二进制。Web 另核对了 24 份包内运行资源和 12 份预览源码资源。两包下载副本与原压缩包逐字节相同，包内 13 及 48 个文件分别匹配解包清单。

### 解包后实测

- Linux 运行 `./run-interactive.sh`，点击窗口内 (52, 62)。960 × 680 画面中 647,568 个像素达到主题变化阈值。另以 `redux` 和 `uikit` 参数各启动一次，核对[Redux](linux-redux.png)和 [UI Kit](linux-uikit.png) 可见内容。三个窗口均正常关闭，退出码为 0。后两者未在此轮操作控件。
- Web 将整包解压到新目录，运行 `python3 serve-web.py`，用 Chromium 打开脚本打印的本机地址。视口 1280 × 900，缩放 1 倍。预览需要运行本地桥。此轮启动了默认 Solid 示例。
- [预览视图](../../../../crates/cavetto-rune-web-host/src/page.rs)为顶部工具栏预留 40 个逻辑像素。校正后点击页面 (52, 102)，浏览器记录了受信任的 Canvas 指针和点击事件。Scene 修订从 1 增至 2，1,094,654 个像素达到变化阈值。重新打开预览后驱动确认启动标识变化。首次和重开均为一个 SpiderMonkey 实例、175 个节点，启动时修订为 1。

| 运行入口 | 点击前 | 主题切换后 |
| --- | --- | --- |
| X11 | [暗色](linux-solid-before.png) | [亮色](linux-solid-after.png) |
| Web Preview | [暗色](web-before.png) | [亮色](web-after.png) |

### 首败与反例

第一次在 Canvas 内按 (52, 62) 点击，等待应用变化 20 秒后超时，退出码 1。独立诊断以相同坐标再现超时。仅诊断与校正复跑记录了浏览器受信任事件。诊断时 Scene 修订停在 1，帧号从 3 变成 4。[误点后](web-miss.png)只有顶部计数字样变化，应用区域逐像素不变。三次 Web 点击前的 PNG 完全相同，仅保留一份。诊断的五次采样图也相同，仅保留最后一份。

校正坐标后，[过渡帧](web-pending.png)仍未完成主题切换。去掉顶部 40 像素，应用区只在按钮所在矩形 (16, 49) 到 (87, 75) 内变化，右下边界不含在内。先后两组标题和按钮区左上 200 × 80 个像素在两端逐字节对齐，Web 在 0 至 80 像素的候选位移中仅下移 40 像素可以吻合。原点击落在标题区。首败属于验收脚本坐标错误，复跑只改了探针。

### 离线复核与限制

在本目录使用 Python 3.12 和仓库测试依赖 Pillow。第一条命令核验[记录](summary.json)、[校验清单](SHA256SUMS)和八张原图，并在内存里检查错误输入。第二条可选命令按 Linux、Web 顺序指定两份压缩包，先查大小与摘要，再按流检查清单、执行标记、JS 和映射引用，不解包、不启动程序。

```sh
python3 -B verify.py --self-test
python3 -B verify.py --archives Cavetto-90ab7622-linux-x86_64.tar.gz Cavetto-90ab7622-web-wasm32.tar.gz
```

[校验器](verify.py)复用[主题测量规则](../../../../tools/e2e/run-linux-debugger.py)的计算口径。对整幅图的 RGB 绝对差转灰度，值至少为 32 的像素须超过总数的四分之一。误点图和过渡图都只有 31 个像素达到阈值。记录中 `probe` 是本次临时驱动源码摘要，`samples` 依次为采样序号、Scene 修订和帧号。截图和记录可复算视觉结果，无法独立还原输入来源或证明签名。

Linux 点击未同步留存 JS 事件和 Scene 修订。重开预览仅记录新启动检查与引擎证明。此处不覆盖正式独立网站、桌面安装包、物理 GPU、干净 CI、其余平台及完整调试或重挂载验收。单凭此记录不能关闭 M1-CI 或 M1-RUNE。
