# cavetto-dev-host

> 架构定位：`L6` · `DOM-SCN` · `CMP-HOST-RENDERER` · **应用宿主组装入口，连接 SpiderMonkey、Rune 与开发工具**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 桌面、iOS 和 Android 共用 `start_host`。应用持有运行时和 JS 工作线程，Web Bridge 接入同一个运行时实现。可选的 `control-server` 只负责 RPC 和 MCP 连接。
- Linux 桌面发行入口为 `src/bin/cavetto.rs`。在仓库根执行 `node tools/build.mjs --all` 后运行 `cargo build --locked --release -p cavetto-dev-host --no-default-features --features bundled-desktop --bin cavetto`。它包含发布 JS、清单和默认订阅，运行时不从工作目录加载代码。用 `target/release/cavetto --check` 离线检查资源，再运行 `target/release/cavetto` 验证窗口。自选订阅传 `--feed <XML>`，独立用户配置传 `--data-dir <目录>`。
- 发行入口只调用 `start_host` 和窗口后端，编译时排除 `control-server`。开发控制、外部 JS 和就绪文件由 `cavetto-dev-host` 提供。二者共用应用生命周期和安装包资源校验。
- 无控制服务构建可使用 `cargo build --locked -p cavetto-dev-host --no-default-features --features spidermonkey`。

## 非职责与边界
- 不在本单元内实现平台专用启动（Android 由 `cavetto-dev-host-android` 补齐）；不实现业务应用。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：宿主组装与生命周期；`build.rs`：资源/构建接线；`tests/`：宿主集成测试。

## 输入积压和调试

每个宿主的 `JsQueue` 由自己的 JS 工作线程按收件顺序取出指令。相邻的原生拖动位置或虚拟列表范围只有在应用代次、窗口、Scene 修订、事件阶段、来源节点、监听节点和修饰键都相同时才能合并。文本输入、拖动起止和取消事件保持原顺序。控制指令和回放不会覆盖真实用户输入。

队列已有 256 条待处理指令时，新的 RPC 和回放请求返回 `JS_QUEUE_OVERLOADED` 错误信息。原生离散输入仍可进入队列，因此 256 不是整个队列的硬上限。输入在 JS 侧被拒绝前，窗口可能已经改变了焦点或滚动位置。此时请先重新观察界面。工作线程提前退出时，未执行的带应答请求收到 `JS_QUEUE_CANCELLED`。会话状态的 `data.telemetry.js_queue` 包含待处理数、原生输入积压、最早等待时长、累计合并、拒绝与取消次数。

[原生暂停调试](../../docs/specs/dev-runtime-control-plane.md#41-控制者和暂停标识)通过独立的调试通道解除暂停。应用退出时先关闭调试入口，再等待 JS 线程退出。

## 测试与验证入口
- 使用仓库指定的 Rust 工具链和 Cargo 锁定的 Rune 依赖。在仓库根运行 `cargo test --locked -p cavetto-dev-host --lib js_queue` 验证队列。运行 `cargo test --locked -p cavetto-dev-host --test responsiveness` 验证工作线程、独立应用和调试服务。该测试使用离屏表面，不能替代实际窗口验收。
- 完成开发构建后，使用 `python3 tools/e2e/run-xvfb-e2e.py --expect-scope-debug` 验证 Linux X11 窗口、实际指针输入、断点和 CLI/MCP。开发构建准备和系统依赖见[仓库说明](../../README.md)。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
