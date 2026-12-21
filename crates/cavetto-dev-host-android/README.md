# cavetto-dev-host-android

> 架构定位：`L6` · `DOM-PLT` · `CMP-PLATFORM-MOBILE` · **Android 宿主组装入口**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 在 [Android 入口](src/lib.rs) 通过 RuneActivity 注册 JNI，在界面线程调用 `start_host`。宿主使用 `RuneUiBackend`、内嵌应用包及 Android 私有 `filesDir` 下按框架分开的数据目录。

## 非职责与边界
- 不实现渲染器或 Android 后端细节。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：Android 宿主入口与平台接线。

## 测试与验证入口
- 配好 Android SDK、NDK、Rust 目标和设备或 AVD 后，按[平台验证指南](../../docs/specs/devtools-and-ci-runbook.md)启动 [Android 套件](../../tools/e2e/run-android-e2e.py)。宿主机上的元数据测试不能验证 Android 窗口或输入。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
