# Linux 开发宿主 0342 的内嵌播放回归

2026-12-20 UTC，使用 `a24f04e` 对应的应用与宿主源码。开发宿主 `78dae45e`、CLI `92cccced`、Release 视频 JS `440e19f7`。Linux X11 使用 Xvfb、XTEST，CPU 绘制。测试用 FFmpeg 生成合成视频，宿主用内嵌解码器。音频以私有 ALSA 文件设备和 FIFO 计量，不代表物理扬声器。

| 场景 | 观测 |
| --- | --- |
| [媒体流程](media/report.json) | 63 次点击，两次正常退出。4.3 秒单击暂停，前进至 14.3 秒，重启恢复 14.3 秒。清字幕改变 682 个可见像素。 |
| [字幕快速切换](pause/report.json) | 每 750 毫秒切换单行、三行和空档。25 次点击中包括 10 次单击暂停，按键中心始终在 (65, 690)，每次均在 4 秒门槛内确认，无重试。 |
| [音频输出消失](loss/report.json) | 16 次点击。暂停后撤掉私有 PCM，继续播放和重新打开都给出提示，画面可继续更新。断开时零样本，恢复后重开有 143,004 个非零样本。 |

[审查后复验](pause/consistent.json)要求单行、三行与空白各至少出现一次，且每次点击前字幕与按钮的场景修订号相同。原报告最后一次取样横跨两次修订，不能证明该轮两者同帧。新一轮 10 次均满足同修订要求，坐标仍为 (65, 690)，没有重试点击。

前三份报告均核对原生分发序列、退出状态、输入和画面摘要。上一版[跨字幕失败](../media-0316/transport/0316-boundary/failure.json)保留。另一轮 0330 测试在 48.5 秒暂停后前进到 58.5 秒，原 60 秒片源剩余时长无法支撑重启后操作。测试片延长到 120 秒，保留原暂停时限、定位幅度、逐段颜色与字幕检查。断声时另有一次丢点击，单独用上述断声场景复验。

## 复现

在已准备静态媒体依赖、Rust、FFmpeg、Xvfb 与 X11 测试工具的 Linux 上运行。每次使用新的输出目录。

```sh
node tools/build.mjs --all
cargo build --locked -p cavetto-dev-host -p cavetto-dev-cli --features cavetto-dev-host/bundled-desktop --bin cavetto-dev-host --bin cavetto-dev
export RUNE_CPU_FIRST=only
for suite in media pause audio-loss
do
  python3 tools/e2e/run-linux-$suite.py --host "$PWD/target/debug/cavetto-dev-host" \
    --cli "$PWD/target/debug/cavetto-dev" --profile release --out "$PWD/target/check-$suite"
done
```

不同负载会影响确认时间。宿主测试依赖开发控制接口。正式安装包、不同输入法和硬件的持续操作仍需另验。
