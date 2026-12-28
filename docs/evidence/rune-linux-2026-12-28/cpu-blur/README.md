# 软件内容模糊的切换、超限与恢复

[M1-CPU-BLUR](../../../product/catalog.json) · [FTR-SCN-006](../../../product/features/FTR-SCN-006-rune-compositor-transform-blur.md) · 2026-12-28 UTC

候选 `09b4e11c45f10ec618de9fdeb5ddd4aba7219e2c`。Linux x86_64 使用独立 Xvfb 窗口。三个 Web Preview 使用本机浏览器和独立 Worker。各端共享同一份 UI Kit 调试应用，使用 Rune 的 SoftwareCpu 路径，像素比为 1。客户端、脚本、字体、WASM 和应用的 SHA-256 见[归档清单](summary.json)。

| 运行环境 | 两次点击坐标 | 超限修订 / 帧 | 恢复修订 / 帧 | 样本 |
| --- | --- | --- | --- | --- |
| Linux X11 | 214, 222 | 12 / 34 | 13 / 35 | [初始](linux/baseline.png) · [超限](linux/omitted.png) · [恢复](linux/restored.png) |
| Chromium 156.0.8078.79 | 214, 262.5 | 9 / 38 | 10 / 41 | [跳过提示](chromium/omitted-hud.png) · [恢复](chromium/restored-hud.png) |
| Firefox 153.0 | 214, 262.5 | 9 / 46 | 10 / 50 | [跳过提示](firefox/omitted-hud.png) · [恢复](firefox/restored-hud.png) |
| WebKit 26.5 | 214, 262.5 | 9 / 31 | 10 / 34 | [跳过提示](webkit/omitted-hud.png) · [恢复](webkit/restored-hud.png) |

## 验收方法

[适配层](../../../../crates/cavetto-rune-host-renderer/src/compositor.rs)使用 Rune 公开合成接口处理隔离层。每端先取初始画面，再按「关、开、交换前景色」执行两轮，最后连续点击同一块 112 × 48 样本两次。对比每一步的原始截图、输入目标、同代修订和实际绘制计数。每端有 9 张画面，三个浏览器另各有两张状态提示截图。

- 初始半径 6。距分界线 3 像素处的亮度差约 78.67，清晰对照为 224。关闭后样本和清晰对照逐像素相同，原样本中 4,300 个像素发生变化。重新启用后与初始样本相同，交换前景色后的画面与镜像对照相同。
- 请求半径 65 时超出 64 的上限。实际内容模糊数、CPU 完成数和遗漏数依次为 0、0、1。样本保持清晰，Web Preview 提示跳过一层。此帧只用于验证降级。
- 回到半径 6 时计数依次为 1、1、0，样本逐像素恢复，浏览器提示消失。兄弟清晰图层、背板和透明组在全部步骤中与各自初始样本相同。

## 复核

安装仓库测试依赖并启用 Python 断言。在仓库根运行以下命令。离线检查读取固定清单中的帧和计数，校验图片摘要，重放捕获顺序并比较完整区域。

```sh
python3 -B -m unittest tools.tests.test_blur_archive tools.tests.test_effect_pixels
cargo test --locked -p cavetto-rune-host-renderer --lib
```

本次 Python 12 项和渲染器 141 项通过。重新采样使用 [X11 脚本](../../../../tools/e2e/run-xvfb-e2e.py) 的 `--framework uikit --uikit-renderer cpu --steps 20`，以及 [Web 脚本](../../../../tools/e2e/run-web-rendering.py) 的默认效果检查，逐个选择 `--browser chromium`、`firefox`、`webkit`。WebKit 使用所安装浏览器包的启动脚本作为 `--executable`。正式静态 Web、硬件 GPU、移动端、其他桌面系统和超大窗口不在本次范围内。
