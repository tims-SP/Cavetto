# cavetto-host-video

> [架构定位](Cargo.toml) · `L2-services` · `DOM-CAP` · `CMP-HOST-VIDEO`

## 职责

原生端由 [`Player`](src/player.rs) 管理解码和音频输出，通过 `Status` 报告播放状态。[`cast`](src/remote.rs) 处理投屏请求。[`TimedCaptions::parse`](src/captions.rs) 读取 SRT 和 WebVTT 字幕，按播放时间查询字幕内容。

## 调用方与边界

[Foundation 播放适配](../cavetto-foundation-host/src/providers/playback.rs)将[工作台](../../docs/product/features/FTR-ECO-002-foundation-workspace.md)获准播放的条目绑定到播放会话。[Web 宿主](../cavetto-rune-web-host/src/page.rs)只复用本库的字幕解析，Web 解码器另行构建。媒体访问遵循[能力与平台规范](../../docs/specs/capability-and-platform.md)。

## 测试与验证入口

原生构建通过 [build.rs](build.rs) 调用[媒体构建脚本](../../tools/build_media.py)。备齐媒体依赖后，在仓库根运行 `cargo test --locked -p cavetto-host-video --lib captions`，检查字幕时间、重叠和跳转。该命令不验证设备出声或投屏。
