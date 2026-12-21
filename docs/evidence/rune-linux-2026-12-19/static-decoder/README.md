# Linux 与 WASI 静态视频解码对照

2026-12-20 03:02–03:06 UTC。在 Linux x86_64 运行 [C 探针](../../../../tools/tests/video_native.c) 和 [Node 里的 WASI 探针](../../../../tools/tests/video_decoder.cjs)，两端使用同一份 C 解码器和固定配置的 FFmpeg 8.1.4。测试提交为 `4a8ce89`，当时工作树里的具体源码、静态库和工具链见[构建摘要](build.json)。原生探针的动态库依赖只有 libm 和 libc。

[原生记录](native.json)和 [WASI 记录](wasm.json)覆盖六个 4 秒短片。每个句柄先播完，再分别定位到 1.765 秒、0.440 秒、3.975 秒和 0 秒，每次都解码到结尾。两端分别把定位后每帧的 RGBA 和显示时间与顺序播放的对应帧核对，含每秒 2 帧的末帧。30 组共 1,075 帧，所有组的首帧与完整画面序列摘要、首尾时间、读入量及音频帧数均相同。

两端共比较 2,663,783 个 48 kHz 立体声帧。20 组 PCM 摘要逐位一致，其中 10 组无音轨。两份 AAC 片段的十组原始浮点摘要不同。5,327,566 个声道值中有 1,294 个不同，最大绝对差约 1.49×10⁻⁸，全体均方根误差约 7.88×10⁻¹¹。联合测试要求每个值相差不超过归一化有符号 24 位 PCM 的一个步长 2⁻²³，并保留各自完整摘要。单独改变一个样本会被摘要检查拒绝，同时更新该段摘要后仍会被逐样本检查拒绝。

零字节短读、越界返回值和播放中断读均按错误处理。读取恢复后可从同一控制句柄重新定位。用 ASan、UBSan 和泄漏检测复跑 C 适配层和测试驱动，JSON 与临时 PCM 均逐字节一致。预编译的 FFmpeg 静态库本身未插桩。这里只验证解码器，浏览器画布、实体扬声器、音画同步、正式安装包及其他平台另验。

## 复验

从仓库根目录用 Bash 运行。准备 Python 3.11+、GCC、GNU make、Node 24 和 WASI SDK 35，设置 `WASI_SDK_PATH`。首次用 `python3 tools/build_media.py fetch` 填充经校验的源码缓存。系统 ffmpeg 和 ffprobe 仅供[生成样本](../../../../tools/e2e/make-video-fixtures.py)使用。不同批次的 Matroska 和 WebM 容器标识可能变化，应对两端传入同一批文件。本次重新生成后只有这两个输入文件的摘要改变，解码结果相同。旋转及宽像素衍生片不计入这六片。

```bash
set -eu
out=$(mktemp -d)
python3 tools/e2e/make-video-fixtures.py --out "$out/clips"
triple=x86_64-unknown-linux-gnu
python3 tools/build_media.py native --offline --host "$triple" --target "$triple" >"$out/paths"
ff=$(head -n 1 "$out/paths")
src=crates/cavetto-host-video/native
gcc -std=c11 -Wall -Wextra -Werror -O2 -I"$src" -I"$ff/include" \
  tools/tests/video_native.c "$src"/{convert,decoder}.c \
  -Wl,--start-group "$ff"/lib/lib{avformat,avcodec,swscale,swresample,avutil}.a \
  -Wl,--end-group -lm -latomic -pthread -o "$out/video_native"
"$out/video_native" "$out/clips" "$out/native.f32" >"$out/native.json"
python3 tools/build_media.py wasm --offline --out "$out/cavetto_video.wasm"
node tools/tests/video_decoder.cjs "$out/cavetto_video.wasm" \
  --native-pcm "$out/native.f32" "$out/native.json" "$out/clips" >"$out/wasm.json"
sha256sum "$out"/{native.json,wasm.json,cavetto_video.wasm,native.f32}
```

插桩复验把 GCC 的 `-O2` 换成 `-O1 -g -fsanitize=address,undefined -fno-omit-frame-pointer -fno-pie -no-pie`，设置 `ASAN_OPTIONS=detect_leaks=1:halt_on_error=1` 与 `UBSAN_OPTIONS=halt_on_error=1`。为两个输出使用不同的新文件名。C 探针拒绝覆盖已有 PCM。
