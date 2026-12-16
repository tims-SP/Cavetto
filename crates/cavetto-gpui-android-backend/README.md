# cavetto-gpui-android-backend

> 架构定位：`L4-adapter` · `DOM-PLT` · `CMP-PLATFORM-MOBILE` · **Zed GPUI v1.30.2 的 Android 平台后端适配**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 实现官方形态的 Android 平台后端：基于 android-activity（NativeActivity）、NDK NativeWindow 与上游 `gpui_wgpu`（WgpuRenderer + CosmicTextSystem），提供 `set_android_app` 等平台接线。

## 非职责与边界
- 不承载业务应用、不实现 Scene 渲染协议；平台接线由 L6 组装入口调用，不应被其他 L4 适配器反向依赖。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：Android 平台后端与窗口/渲染适配；位于固定 Zed GPUI v1.30.2 补丁集边界内。

## 测试与验证入口
- `cargo check -p cavetto-gpui-android-backend --target aarch64-linux-android`（需 Android Rust 工具链与 `.zed-source`）；真机/AVD 验收见六端测试环境。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。
