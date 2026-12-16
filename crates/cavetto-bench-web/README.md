# cavetto-bench-web

> 架构定位：`L6-bench-composition` · `DOM-PLT` · `CMP-PLATFORM-WEB` · **Web WASM 独立 Release 基准宿主入口**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 提供纯 `gpui_web` WASM 基准宿主：零 dev bridge/RPC，组装 `cavetto-gpui-host-renderer` 与 Scene 在浏览器中运行 Release 基准。

## 非职责与边界
- 不接入 Web 开发预览桥或调试协议；不承载生产应用功能。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：WASM 基准宿主入口与资源接线。

## 测试与验证入口
- `wasm32-unknown-unknown` Release 构建与浏览器运行（需 `.zed-source` 与 Web 测试环境）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
