# M3-TOOLS 截图写出与操作拒绝

2026-12-28 本机首轮。Linux X11 虚拟显示与 Chromium 156.0.8078.79 Web Preview 各自新建一个隔离会话。每端的已安装 SDK、CLI 和 MCP 在同一会话、同一代依序操作 `settings-solid`。每端 12 项，24/24 符合预期，含 10 次有意触发的拒绝。这个 100% 只计本组样本。

工具与原生宿主、Web Bridge 来自 `90ab762247c4db20a98223c317644c412cf88ec1`。本地离线安装的 `@cavetto/test-sdk@0.1.0` 使用本轮修订后的声明，集成基准为 `786a52adfa7456ee8918046f25a08082fd602386`。两端共用同一份 Settings 调试包。JSON 的 `inputs` 给出实测包、已安装入口、驱动、应用及相关平台文件的 SHA-256。运行前后对照了输入清单。

| 现场操作 | 两端行为 |
| --- | --- |
| 空的专用输出目录中先写入无关的 `reserved.json`，内容为 `{"demo":true}` 后接一个 LF，再执行 `cavetto-dev capture --mode window --out reserved.png` | CLI 退出 1，标准输出为空，错误末尾为 `refusing to overwrite unrelated JSON`。原 JSON 摘要不变，无对应 PNG |
| SDK 调用 `capture.render` 与 MCP 调用同名工具，宽 0 高 160。CLI 执行 `cavetto-dev capture --mode offscreen --width 0 --height 160 --out rejected.png` | 三入口均返回 `ok=false`、`INVALID_ARGUMENT`、`retryable=false`，未返回产物。CLI 退出 2，无配套文件。MCP 进程退出 0，工具回执 `isError=true`，文本解析后等于结构化回执 |
| 取初次窗口截图的真实宽高，三入口分别重做渲染，CLI 写出 `screen.png` 与 `screen.json` | 三次均成功，SDK、MCP 读回产物，CLI 回执与配套 JSON 相等。同端三次 PNG 摘要相同 |
| 对该 `screen.png` 重试宽 0 高 160，再使用相同目标正常截取窗口 | CLI 首次退出 2，PNG 与 JSON 各自摘要不变。随后退出 0，操作标识已更新，产物类型由 `render_png` 变为 `frame_png` |

Linux 为 960×680，窗口取自 `window_frame`，渲染取自 `offscreen_scene`。Web 为 1100×770，两种操作均取自 `canvas_readback`。最终 PNG 在现场解码，缩放到 40×29 后分别有 182 和 164 种颜色。两端复查 `theme-toggle-btn` 仍显示 `Light Mode`，节点数 175、场景修订 1，帧号分别从 2 到 8、从 3 到 15。

CLI 的配套 JSON 冲突属于本地输出检查，可能已取得宿主产物。尺寸错误来自运行时几何校验。MCP 进程退出成功时仍须检查工具级结果。相同摘要只描述本次静态画面。未验证任意尺寸的 Web 离屏重绘、物理屏幕像素、文件系统故障回滚、Golden 或其他平台。

在此目录执行 `python3 -B verify.py`。仅用标准库核验两份原始脱敏摘要、占位字节、错误与成功条件、同端图像摘要和两端共有输入。随后跳过外层文件哈希，对两端各注入 12 项单独变异，要求逐项拒绝。未保留原图、原始通信或用户目录。文件与回执比对发生在现场，离线检查只能复核记录及其一致性。
