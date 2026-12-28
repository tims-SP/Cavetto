# Test SDK、CLI 和 MCP 的同会话对照

在 Linux X11 和 Chromium 156.0.8078.79 的 Web Preview 中分别启动 Settings。每个平台的三个入口都读取同一个测试会话，在请求前后核对同一应用代次。测试使用离线安装的私有 `@cavetto/test-sdk@0.1.0`，包 SHA256 为 `ce0a149fef553822143efd1cd091a96563b142bc2b4175a17a094ef9e7ee07a1`。候选源码见 `786a52ad`，原生 Host、CLI 和 Web Bridge 来自 `90ab7622` 的发行开发工具，Settings 调试脚本含 `804e7395` 的 Solid 渲染器。摘要和输入标识见 [receipts.json](receipts.json)。

| 同一操作 | Linux 窗口 | Web Preview |
| --- | --- | --- |
| 观察不存在的根节点 | NODE_NOT_FOUND | NODE_NOT_FOUND |
| 正常运行时读取调试快照 | DEBUG_ERROR | UNSUPPORTED_CAPABILITY |
| 目标的作用域调试和源码断点标志 | 均启用，未请求暂停 | 均不支持 |
| 正常观察，错误前后均可读 | 175 节点，修订 1，帧序 2 | 175 节点，修订 1，帧序 3 |
| 当前画面来源 | window_frame | canvas_readback |
| PNG | 960 × 680，57,166 字节 | 1100 × 770，79,471 字节 |

**回执语义**。两个错误在 SDK 中都返回 `ok=false`。CLI 退出 2 并返回同样错误码。MCP stdio 进程正常退出 0，工具回执中的 `isError=true`，`structuredContent.ok=false`，文本内容解析后与结构化结果相等。三端均保留 `retryable=false`。同平台的三张 PNG 摘要相同。现场用相同会话及代次核对截图记录，读取字节并验证长度、摘要和尺寸，另对 CLI 的 PNG 解码和核对配套 JSON。归档移除了会话标识、原图和完整操作回执。

**复现顺序**。分别在空测试用户目录启动 Linux 宿主、Web Preview 桥及独立浏览器上下文，均限环回。等待 `theme-toggle-btn` 可见。按下表每行顺次使用已安装 SDK、CLI 和 MCP。MCP 调用使用 `tools/call` 和表中方法名，参数与 SDK 相同。无需暂停、写变量或另取控制租约。

| 顺序 | Test SDK | CLI | Runtime 方法 |
| --- | --- | --- | --- |
| 1、9 | `status()` | `status` | `session.status` |
| 2 | `sessionCapabilities()` | `capabilities` | `session.capabilities` |
| 3 | `call("debug.targets.list")` | `debug targets` | `debug.targets.list` |
| 4、7 | `observe({rootId:"theme-toggle-btn"})` | `observe --root-id theme-toggle-btn` | `ui.observe` |
| 5 | `observe({rootId:"missing-sdk-comparison-root"})` | `observe --root-id missing-sdk-comparison-root` | `ui.observe` |
| 6 | `call("debug.snapshot")` | `debug snapshot` | `debug.snapshot` |
| 8 | `capture()` 并 `readArtifact` | `capture --mode window --out screen.png` | `ui.capture_frame`、`evidence.artifact.read` |

**首败和复验**。Linux 首次成功。Web 前两次在 Chromium 启动时退出，第二次诊断为临时目录过长，触发 SingletonSocket 路径限制。缩短目录后，第三次在等待目标时失败，没有进入三入口检查。保留其错误类别未知。第四次仅修改本地夹具，让 Playwright 在 SDK 等待期间继续处理环回请求，页面正常启动。两个平台又各自独立运行了一次，摘要分别与上次成功运行一致。相同摘要在文件中合并保存，不能据此独立认证运行次数。报告保留七次尝试各自的原始脱敏摘要校验和。

执行 `python3 -B verify.py` 可复核两组各 27 个检查点和 9 个变异反例。此处只验证保存的对照记录。没有重画截图或再次运行客户端。本次未验证暂停中的帧求值、独立 VM 离线回放、标注截图、Golden 视觉验收、硬件 GPU、静态 Web 产品或其他平台。
