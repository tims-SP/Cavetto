# Linux 原生音频输出验证

2026-12-20 02:55–02:56 UTC，Linux x86_64 6.18.64、Debian GCC 14.2.0、libasound2t64 1.2.14-1+deb13u1。音频适配器来自 `108a924`，测试驱动来自 `e6f8889`。两次从 Cargo 调试构建目录 `141c444a4fa7b17f`、`752fad9b19422821` 取得的 `libcavetto_media.a` 内容相同。两次独立进程的报告也逐字节相同，保留一份[原始报告](summary.json)。归档和探针的 SHA-256 见报告。

## 实测结果

| 阶段 | 左声道 | 右声道 | 输入帧 | 实际非静默帧 |
| --- | ---: | ---: | ---: | ---: |
| 播放并暂停 | 0.125 | −0.375 | 4,800 | 4,800 |
| 暂停期间写入，跳转时丢弃 | 0.75 | −0.75 | 2,048 | 0 |
| 重新填充并继续播放 | −0.25 | 0.5 | 2,400 | 2,400 |

[探针](../../../../tools/e2e/audio_probe.c) 通过设备 ABI 写入 48 kHz、双声道、交错 f32。测试子进程用私有 ALSA 配置，将 file PCM 的数据送入有界 FIFO，底层设备为 null。[读取器](../../../../tools/e2e/audio_probe.py) 核对每个非静默样本的数值、左右次序、先后顺序及总数。收到各段最后一帧后才允许播放器暂停。两个声道合计 14,400 个非零样本，越界或非有限值 0 个，绝对峰值 0.5。跳转前的待播样本没有泄漏到下一段。空设备没有硬件时钟，填充的静默数量随调度变化。

## 复验

先用与目标桌面相同的工具链及 Cargo 配置构建，核对实际链接的归档路径。如果有多个构建目录，用对应构建日志和 SHA-256 匹配。下面的目录编号仅适用于本次记录。选择一个不存在的输出目录。

```sh
archive=target/debug/build/cavetto-host-video/141c444a4fa7b17f/out/libcavetto_media.a
sha256sum "$archive"
python3 tools/e2e/run-linux-audio.py --archive "$archive" --out target/pcm-check
python3 -m unittest tools.tests.test_linux_audio
```

[驱动](../../../../tools/e2e/run-linux-audio.py) 使用系统 C 编译器和本地 ALSA 运行库，独立链接同一静态归档中的音频对象。无需修改系统默认设备或安装 ALSA 开发头。六个监视器单元测试涵盖拆分读写、静默和非法样本、回调失败、帧不完整、路径歧义、声道互换、重复帧、旧帧及顺序。

本记录覆盖软件设备实际接收的 PCM。Linux 系统默认 PCM 通过发行版提供的 ALSA 插件接入 PipeWire 或 PulseAudio。实际桌面解码、实体扬声器的音量和延迟、音视频同步、设备拔插、其他平台输出及正式安装包需分别验收。
