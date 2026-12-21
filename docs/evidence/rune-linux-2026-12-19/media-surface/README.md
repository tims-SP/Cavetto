# Linux 内嵌媒体显示验收

2026-12-20 UTC，代码基线 `684e925`。独立 Xvfb、xfwm4、XTEST 和真实 `RuneUiBackend` 窗口。[探针](probe.rs)通过宿主的 [`UiMediaStream`](../../../../crates/cavetto-scene-mutation/src/ui_backend/media.rs::UiMediaStream) 发布人工构造的 RGBA8 帧。[驱动](observe.py)先截取 X11 客户区，再查询渲染统计，防止查询意外唤醒窗口。每条路径各保留 13 张原始截图、63 个 RGB 采样和两次真实指针点击，进程由 Alt+F4 正常关闭。容差为每通道 3，本次两条路径实测最大误差均为 0。

| 路径 | 空槽至首张图像的绘制序号，Scene 修订号仍为 1 | 图片 |
| --- | --- | --- |
| [CPU，SoftwareCpu](cpu/trace.ndjson) | 1 → 2 | [横向](cpu/01_landscape.png) · [纵向](cpu/04_portrait.png) · [释放](cpu/10_drop.png) |
| [软件 Vulkan，llvmpipe LLVM 19.1.7](gpu/trace.ndjson) | 1 → 3 | [缩放](gpu/03_resize.png) · [换源](gpu/08_replace.png) · [第二个应用](gpu/12_sibling.png) |

两个应用均声明 `video-output`，局部节点号均为 2。点击分别命中命名空间 7 和 9。窗口从 240 × 320 调到 360 × 340，槽高 172，祖先只显示上方 90。逐项检查横竖画面、短帧拒绝、连续 96 帧后的最终画面、同流刷新、同场景换源、旧流迟到、最后生产者释放、跨应用绑定拒绝、第二个应用独立接收和离开清空。每条记录的 `observed` 包含横坐标、纵坐标、期望 RGB 和实测 RGB。采样及散列均来自该步对应的 PNG。

首次软件 Vulkan 试跑移除了机器所需的 ICD 路径，窗口创建报 `Vulkan loader unavailable`。恢复本机真实 Vulkan 驱动路径后重跑，驱动核对窗口报告的渲染器。计时包含共享机器负载、窗口启动、点击和截屏，不用作性能门槛。本记录只验证显示和输入，未覆盖视频解码、音频、正式安装包、物理 GPU 或其他平台。

## 复验

在安装好本项目 Linux 构建依赖、Python Pillow、Xvfb、D-Bus、xfwm4、xdotool、xprop、ImageMagick 与 Vulkan 驱动的检出中操作。下面用临时 Git 工作树放置 Cargo 示例，保持原检出不变。若 Vulkan ICD 位于非系统目录，先按机器情况设置 `VK_DRIVER_FILES`。本次记录使用与工作区相同依赖的独立 rustc 调试链接，归档保留其 ELF 和输入摘要。重新构建的 ELF 摘要可能不同。

```sh
proof=$(mktemp -d)
git worktree add --detach "$proof/source" HEAD
(
  set -eu
  cd "$proof/source"
  media=docs/evidence/rune-linux-2026-12-19/media-surface
  examples=crates/cavetto-rune-host-renderer/examples
  mkdir -p "$examples"
  cp "$media/probe.rs" "$examples/media_surface_probe.rs"
  export CARGO_TARGET_DIR="$proof/target"
  cargo build --locked -p cavetto-rune-host-renderer --example media_surface_probe
  for renderer in cpu gpu
  do
    python3 "$media/observe.py" --exe "$CARGO_TARGET_DIR/debug/examples/media_surface_probe" \
      --renderer "$renderer" --out "$proof/$renderer"
  done
  rm "$examples/media_surface_probe.rs"
)
git worktree remove "$proof/source"
```

在 `$proof/cpu` 和 `$proof/gpu` 查看独立运行的 `trace.ndjson`、PNG 及进程日志。未安装对应驱动时保留失败，不能用另一种渲染路径代替。
