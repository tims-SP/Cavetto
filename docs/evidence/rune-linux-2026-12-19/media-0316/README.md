# Linux 内嵌视频窗口实测 · 0316

2026-12-20 UTC。Linux x86_64，Xvfb + xfwm4 的 1152 × 1050 客户区。CLI 查询已绘制控件，所有点击均来自 X11 XTEST。两次完整流程通过，另一次连续暂停测试在字幕切换时发现漏点，见下方失败记录。0316 是构建批次。此处画面采用当时高 172 的视频槽，后续自适应布局须重新验证。

## 完整流程

| 应用脚本与报告 | 暂停 | 快进后及重启时 | 恢复播放后第一次读数 | 清除字幕变化像素 | 非零 PCM 样本 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Release](release/report.json) | 34.3 s | 44.3 s | 45.4 s | 652 | 4,444,168 |
| [Debug](debug/report.json) | 12.5 s | 22.5 s | 23.9 s | 650 | 2,311,756 |

每轮两次启动、63 次真实点击、17 张原始客户区截图、两次正常退出。19 个视频按钮事件均按顺序逐次核对目标、场景修订号与独立回执。两轮的失败派发、过期派发和发布失败计数均为零。两轮还执行了图片编辑导出、中文读书摘录和书签恢复，核对导出内容、重复写入保护和原始文件摘要。

- [第一帧](release/frame-0.png)和[第二帧](release/frame-1.png)取自同一宿主窗口。程序校验 15 fps 夹具的饱和度、颜色数量和分段色标，运动摘要排除了时钟控件、色标及字幕。
- [暂停](release/paused.png)与[再次采样](release/paused-still.png)的画面摘要相同。[清空字幕](release/cleared.png)改变了原字幕框内的像素。[前进 10 秒](release/seek.png)后出现了新色标和新字幕，暂停时再次核对画面及位置均未移动。
- 离开页面后，宿主释放了对应原文件的描述符。[重启后的播放列表](debug/restored-playlist.png)未自动播放，点击后[恢复](debug/resumed.png)，再次[暂停](debug/restored-pause.png)和[继续](debug/unpaused.png)。播放中离开也释放了文件。
- 使用 ALSA 的 null 从设备和受限 FIFO 观测实际输出的双声道 f32 PCM。启动、恢复与继续播放时均检测到非静音内容。各暂停采样区间无非零样本，全程无非法样本。null 设备没有物理时钟，样本数包含回调中的静音，不能据此推算音频延迟或判断扬声器表现。

## 连续单击压力

每轮仅发送一次暂停点击，之后只读计数器和状态。表中失败结果独立保留，未自动补点。

| 构建与时间线 | 结果 |
| --- | --- |
| [0259 · 失败](transport/0259/failure.json) | 第一次点击，派发失败计数从 0 增至 1。[暂停按钮仍显示](transport/0259/failure.png)。 |
| [0316 · 第一轮](transport/0316-pass/report.json) | 连续 10 个播放与暂停周期全部通过。共 25 次点击，24 个视频按钮事件，4 次暂停的事件修订号比定位按钮时高 1。 |
| [0316 · 第二轮失败](transport/0316-boundary/failure.json) | 第 4 次暂停前为修订 34，19.0 秒。单击后失败计数增至 1，JS 派发序号停在 12。下一修订读到 20.1 秒，[画面仍在播放第 3 段](transport/0316-boundary/failure.png)。 |

两轮 0316 压力测试使用相同的宿主和 Release 脚本。第二轮的失效时段跨过 20 秒字幕分界。此版本的 [media_tick](../../../../crates/cavetto-dev-host/src/sm_host/media_tick.rs) 只接受旧帧中位置、播放主体和相关文字仍匹配的按键，字幕变动不在允许范围。记录表明当时发生了派发失败，未对内部拒绝分支单独插桩。第一轮的时间线还含额外 trace 查询，时序与第二轮有别。

## 复验

[输入摘要](inputs.json)记录冻结的源码基线、五份覆盖文件、驱动版本和各次启动负载。其余运行输入及每张 PNG 的 SHA-256 在两份完整报告中。实测使用同一个未优化的开发宿主、SpiderMonkey 和 Rune CPU 路径。PATH 中没有 mpv，命令行 FFmpeg 只负责生成夹具。结论限于此版本的 Linux 开发宿主。正式安装包、物理声卡、GPU、浏览器和其他系统需各自验收。

先按[运行指南](../../../../README.md#run-cavetto-from-source)与[媒体依赖](../../../product/features/FTR-ECO-002-foundation-workspace.md)准备环境。从含本记录的仓库根目录执行，另建临时检出以复现当时的实现。37bccbb 中对应五份 Rust 源文件均与冻结快照相同。原始二进制和再构建的二进制摘要可能不同。

```sh
set -eu
probe="$PWD/docs/evidence/rune-linux-2026-12-19/media-0316/pause_cycles.py"
proof=$(mktemp -d)
git worktree add --detach "$proof/source" 37bccbba9f85d98d6181f94b24f077ab0cba6061
(
  cd "$proof/source"
  npm ci
  cargo build --locked -p cavetto-dev-host --bin cavetto-dev-host -p cavetto-dev-cli --bin cavetto-dev
  export RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null VK_ICD_FILENAMES=/dev/null
  for profile in release debug
  do
    node tools/build.mjs --profile="$profile" --all
    python3 tools/e2e/run-linux-media.py --profile "$profile" --out "$proof/$profile"
  done
  PYTHONPATH="$PWD/tools/e2e" python3 "$probe" --profile release --out "$proof/transport"
)
```

[连续暂停探针](pause_cycles.py)是第二轮所用驱动。它在首次漏点处以非零状态返回，并保留失败报告。负载、绘制时机与字幕边界会影响是否复现。
