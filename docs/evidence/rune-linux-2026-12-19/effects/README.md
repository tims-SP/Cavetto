# Linux 合成效果与旋转输入

2026-12-19 23:52 至 2026-12-20 00:05 UTC。Debian 13 x86_64，单独 Xvfb、xfwm4 和 XTEST，客户区 960 × 680，缩放 1。两次启动都使用同一个原生调试 Host、控制 CLI 和 UI Kit 调试包。CPU 路径设置 `RUNE_CPU_FIRST=only` 和 `VK_DRIVER_FILES=/dev/null`。另一条设置 `RUNE_CPU_FIRST=0` 和 `WGPU_BACKEND=vulkan`，进程映射有 Mesa 的 `libvulkan_lvp.so`。二者都在软件上执行。物理 GPU、Wayland 和正式包性能另需验收。

| 对象 | SHA-256 |
| --- | --- |
| cavetto-dev-host | `92867ac76450fd09b9a7cc4354e3e0de3053cf0663ae33f81f9070730eb019cd` |
| cavetto-dev | `ca0fcba4647a4e9cd5522caf7c11902c02218d1086a7068cbb1060500fd3b1ef` |
| uikit-showcase.debug.js | `bd5995736b73f7fe878980b66c1dbe3275a0ed052e2317300924f45dcce02b56` |

在 Compositor 页记录 `render.stats`、控件边界和第一次客户区截图。在客户区点 (75, 443)，应只增加 Stage misses。再点 (161, 499)，应只增加 Rotated clicks。第二次截图中两项由 0 变为 1。按同一帧的原始黑白对照求水平方向亮度差。下表给出相距边界 3 和 28 像素处的近端和远端结果。每处采样为 3 × 5 邻域的 RGB 平均值。

| 路径 | 原始近端 | 内容模糊近端 / 远端 | 背景模糊近端 / 远端 | 50% 分组重叠处与蓝色区域 RGB |
| --- | ---: | ---: | ---: | --- |
| [CPU 数据](cpu.json) · [点击前](cpu-before.png) · [点击后](cpu-after.png) | 224 | 78.67 / 224 | 94.33 / 223 | 两处均为 (19, 20, 146) |
| [软件 Vulkan 数据](gpu.json) · [点击前](gpu-before.png) · [点击后](gpu-after.png) | 224 | 84.34 / 224 | 94.67 / 224 | 两处均为 (19, 20, 147) |

每条路径的两帧均通过同一组像素断言，含清晰对比面、旋转前后位置和不透明度重叠区。两条路径的 `omitted_content_blurs` 都为 0。CPU 确认使用 1 次软件内容模糊。统计的可见模糊节点数因后端实现而异，不据此推断逐像素一致。

在仓库根执行 `python3 -m unittest tools.tests.test_xvfb_renderer` 可从这四张原始截图独立复核摘要、采样和统计。重新运行当前工作树的完整命令见[开发与 CI 操作手册](../../../specs/devtools-and-ci-runbook.md)。这些图来自一个聚焦上述交互的独立原生进程。应用当前的日期控件和移动面板已经继续演进。

本次仅验收这一组像素和命中。首次 Vulkan 采样未在期限内绘出目标页，保留为失败。在并发构建时，完整测试曾在 Vulkan 滚动阶段收到 `HOST_ACTION_RESULT_UNKNOWN`，CPU 旧版 SDK 循环在第 8 步失败。不能从此处的样本推断 20 次动作、跨平台基线或启动性能已经通过。两份 JSON 的首帧时间分别约 5.2 秒和 52.0 秒，受调试构建、着色器和共享 CPU 负荷影响。

## 后续 CPU 整套复验

2026-12-20 00:11 至 00:13 UTC，以同一 Host 和 UI Kit 包运行上文的 CPU 命令。测试采用按每次实际分发结果取证的 `66749c5` 版 TS 套件。可复核[原始报告](linux-x86_64-uikit-full.json)和[本轮真实窗口](linux-x86_64-uikit-compositor.png)。首次运行和重载后的第 2 代都画出了三种合成效果。XTEST 分别命中旋转前的位置和旋转后的按钮，前者只计舞台点击。滚动时舞台的纵坐标从 421.25 变到 344，再回到 421.25。

20 次 SDK 输入对应事件序号 9 至 28、场景版本 7 至 26，20 个独立绘制帧全部确认。25 个计时样本包含 5 次前置点击，往返中位数约 2,027 毫秒，第 95 百分位约 3,259 毫秒。共享 CPU 上的调试版响应明显偏慢。此报告仅证明本轮输入、绘制和像素结果。它没有 CI 运行和提交身份，不能充当 CI 或发布性能证据。
