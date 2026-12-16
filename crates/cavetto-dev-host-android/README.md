# cavetto-dev-host-android

> 架构定位：`L6-dev-composition` · `DOM-PLT` · `CMP-PLATFORM-MOBILE` · **Android 开发宿主组装入口**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- Android 开发宿主：在 L6 组装 Zed v1.30.2 `cavetto-gpui-android-backend` + `gpui_wgpu`、`cavetto-gpui-host-renderer`、`DevRuntimeCore` 与 `SqliteEvidenceStore`（MobileSandboxSqlite），并直接调用 `cavetto_gpui_android_backend::set_android_app(app)` 完成平台接线（EX-003 方案 B）。

## 非职责与边界
- 不实现渲染器或 Android 后端细节；不进入生产/基准组装。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：Android 开发宿主入口与平台接线。

## 测试与验证入口
- Android 开发宿主构建/运行（需 Android 工具链、`.zed-source` 与设备/AVD）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
