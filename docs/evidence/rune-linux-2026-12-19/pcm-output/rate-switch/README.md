# Linux 播放速度与设备恢复

2026-12-20 03:26 UTC，Debian 13 x86-64、Linux 6.18.64、ALSA 1.2.14、rustc 1.100.1。使用 [`Player` 探针](../../../../../crates/cavetto-host-video/examples/audio_probe.rs) 和 [双通道监测程序](../../../../../tools/e2e/player_probe.py)（`bad7aca`）。[原始报告](summary.json) 的 SHA-256 为 `5d083a0cf17d5dda164ac20496af8ae42ea13f1a3888a4e60b641ab8bcf7f072`。

本次用 rustc 将探针单独链接到 Cargo 调试构建生成的 `libcavetto_host_video-e42902bd502cd551.rlib`，其 SHA-256 为 `10b5cc1193f06c6ebadcf6627650a0f32fe04b82e80c0148ce34c3acc56b4ac3`。采样和跳转检查另用 Cargo 输出的 `libcavetto_media.a`。报告记录这份静态归档、两个探针二进制及测试源文件的摘要。两项测试各自启动独立进程。

## 实测条件和结果

用 FFmpeg 7.1.5 生成 25 秒 MPEG-4 与 AAC 测试文件，包含每秒 18 帧的变化画面和 440 Hz 音调。播放端通过公开的 `Player::launch_file` 读取文件，已链接的播放器自行解码。画面由离屏回调逐帧检查。ALSA 根据协商出的采样率、通道和格式，将 48 kHz 与 96 kHz 的双声道浮点输出分别交给两个私有 FIFO。

| 模式 | 画面推进（秒） | 实耗（秒） | 画面变化数 | 48 kHz 非零样本 | 96 kHz 非零样本 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1× | 1.611 | 1.621 | 29 | 154,176 | 0 |
| 2× | 1.611 | 0.794 | 29 | 0 | 146,880 |
| 恢复 1× | 1.611 | 1.610 | 29 | 152,448 | 0 |
| 音频设备重新打开失败 | 1.611 | 1.611 | 29 | 0 | 0 |

每次切换后先推进至少 0.5 秒媒体时间，让上个输出排空，再独立测量约 1.6 秒媒体时间。2× 模式也会改变音高。播放器在 6.556 秒处暂停后，测试仅替换子进程的 ALSA 配置，移除测试设备。暂停期间画面与位置不变，恢复时 `audio_missing` 为真，画面继续到 8.722 秒。关闭后探针确认传给播放器的画面回调已释放。

ALSA 的 null 从设备没有物理播放时钟。非零样本数覆盖指定的观察区间，不能用来推算硬件延迟。此处仅验证播放器控制接口和离屏回调。窗口控件、真实扬声器、系统热插拔、其他平台和正式安装包仍须分别验收。

## 复验

先按照[媒体输出说明](../README.md#复验)准备静态媒体依赖、软件 PCM、C 编译器和本地测试用的 FFmpeg。示例程序只由驱动在临时目录内启动。

```sh
cargo build --locked -p cavetto-host-video --example audio_probe
python3 tools/e2e/run-linux-audio.py --archive "$archive" \
  --player target/debug/examples/audio_probe --out target/pcm-player-check
python3 -m unittest tools.tests.test_linux_audio
```

把 `archive` 设为上述示例构建实际生成的 `libcavetto_media.a` 路径。多份构建并存时可通过 Cargo 的 `build-script-executed` 事件确认。编译选项、工具链和运行调度会改变二进制摘要与实测数值。
