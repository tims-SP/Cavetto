# cavetto-gpui-web-host

> 架构定位：`L6-prod-composition` · `DOM-PLT` · `CMP-PLATFORM-WEB` · **浏览器 WASM 宿主组装入口（gpui_web + Host Renderer）**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 浏览器 WASM 宿主：单线程 Stable Rust 的 `gpui_web` + `cavetto-gpui-host-renderer`，编译为 `cdylib`（wasm32-unknown-unknown），支持 Chrome WebGL2/WebGPU canvas 渲染、双向真实 Pointer/Keyboard 分发、GPUI prepaint bounds 捕获与 GCP 0.1 telemetry。

## 非职责与边界
- 不包含 DevTools/开发桥；不承载 Android/iOS 平台逻辑。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：WASM 宿主入口、浏览器事件与渲染适配。

## 测试与验证入口
- WASM Release 构建与 Chrome 运行（需 `.zed-source` 与 Web 测试环境）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
