# cavetto-dev-host

> 架构定位：`L6` · `DOM-SCN` · `CMP-HOST-RENDERER` · **桌面与 iOS 共用的宿主组装入口（接线 SM、GPUI 与 DevTools）**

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

## 测试与验证入口
- `cargo test -p cavetto-dev-host`；端到端通过 `cavetto-dev-cli`/MCP 驱动（需 Rust 工具链与 `.zed-source`）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
