# cavetto-bench-android

> 架构定位：`L6-bench-composition` · `DOM-PLT` · `CMP-PLATFORM-MOBILE` · **Android 独立 Release 基准宿主入口**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 在 Zed v1.30.2 `gpui_android` 线（经 `cavetto-gpui-android-backend`）上提供独立纯 Release 基准宿主：零 `cavetto-dev`/HTTP/Inspector/Debugger 依赖，每个 APK 内嵌一个框架的 SpiderMonkey JS bundle。

## 非职责与边界
- 不接入 DevTools/RPC/调试能力；不服务开发交互；不承载生产应用功能。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：Android 基准宿主组装与资源接线。

## 测试与验证入口
- Android arm64 基准构建与运行（需 Android 工具链、`.zed-source` 与设备/AVD）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
