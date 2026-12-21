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

## 冷启动时首次滚动与渲染路径选择

2026-12-20 UTC，在同一台 4 vCPU 共享机器和独立的 Xvfb 桌面上，每种条件各启动一次调试进程，分别使用空的应用数据和缓存目录。四次使用同一个临时 Host、CLI 和调试包。临时 Host 只在 `all` 组通过 Rune 公开接口预热 `PrewarmEffects::ALL | PrewarmEffects::SECONDARY`。仓库没有保留实验开关。三组强制 Mesa Vulkan 的窗口均先验证了 GPU 路径和实际绘制。自动组保留可用的 Mesa 驱动，让 Rune 选择路径。详见[各阶段观测、输入和截图摘要](selection/measurements.json)。

| 条件 | 首张窗口图 | 首次点击后确认绘制 | 合成页确认绘制 | 第一次滚动回执 | 读到新坐标 | Host 累计 CPU 时间 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 软件 Vulkan，960 × 680，`none` | 17.052 | 18.718 | 37.194 | 5.181，结果未知 | 17.806 | 37.36 |
| 软件 Vulkan，960 × 680，`all` | 18.991 | 20.965 | 43.559 | 5.153，结果未知 | 21.347 | 46.00 |
| 软件 Vulkan，先 960 × 830，`large` | 30.478 | 33.405 | 104.538 | 0.610，成功 | 0.761 | 49.77 |
| 自动选择，960 × 680，`auto` | 9.366 | 12.427 | 15.823 | 0.959，成功 | 1.067 | 6.75 |

单位为秒。前三列从启动进程开始，包含查询、稳定性等待和截图开销。随后两列从发出单次 `act showcase-scroll-body --action scroll --value '[0,-120]'` 开始。5 秒内无法确认时，CLI 返回 `HOST_ACTION_RESULT_UNKNOWN`。后续只读查询首次发现纵坐标从 421.25 变为 344 的时间是绘制延迟上界，两次超时均未重发滚动。最后一列取自读取新坐标并截图后的 `/proc/<pid>/stat`，只计宿主进程用户态与内核态 CPU 时间。机器负载见每条采样的 `load`，这一轮不用于比较正式版性能。

三组软件 Vulkan 在 [960 × 680 滚动前](selection/gpu-effects.png)与[滚动后](selection/gpu-after.png)分别得到相同的像素文件。大窗口组先[完整绘出混合模式面板](selection/visible-blends.png)，再缩到同样大小。它把等待提前到打开合成页时。初始可见的面板高度在大窗口是 62，在 680 高的自动组只有 0.75。Rune `dbc123f` 的 `layers_core/prewarm.rs` 所列预热效果未覆盖 Multiply 和 Screen，`layers/encode.rs` 会按可见层的混合模式准备管线。这个对照和首次使用管线的开销相符，未逐个测得着色器耗时。现有预热未能避免超时，强制软件 Vulkan 的首次滚动仍未通过。未对所有用户启用额外预热，也未改变 5 秒截止时间。

自动组在[滚动后](selection/auto-after.png)、反向滚动和随后约 12 秒的静置采样后仍报告 `SoftwareCpu`。该观测仅适用于此软件设备。

### 使用工作树正式入口复验自动选择

本节另用调试 Host `25f855ec` 和调试包 `91214634`。在 `4d6ce26` 的 `tools/e2e/run-xvfb-e2e.py` 命令中选择 `--framework uikit --uikit-renderer auto --steps 20`。测试移除渲染器环境覆盖，保留系统驱动发现。输入摘要在上文数据的 `suite` 中，运行前后均未改变。

[原始报告](selection/linux-x86_64-uikit-full.json)和[实际客户区截图](selection/linux-x86_64-uikit-compositor.png)记录了旋转命中与错位点击、两种模糊、分组透明度、往返滚动和 20 次有事件及绘制帧对应的 SDK 输入。绘制计数 16、18、20 对应的三次采样均为 `SoftwareCpu`。包含预备操作的 25 次往返中位数约 839 毫秒，第 95 百分位约 1,893 毫秒。这份本地结果不计入强制 CPU 或 GPU 的 CI 验收，也不覆盖场景回放、物理 GPU 或正式发行性能。
