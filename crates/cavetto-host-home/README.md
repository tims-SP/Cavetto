# cavetto-host-home

> [架构定位](Cargo.toml) · `L2-services` · `DOM-CAP` · `CMP-HOST-HOME`

## 职责

[`Layout`](src/lib.rs) 管理[工作台首页](../../docs/product/features/FTR-ECO-002-foundation-workspace.md)的组件布局，最多保留 20 项。`Layout::edit` 处理排序、复制、缩放、隐藏和移除。遇到未知组件版本时可在本地修复布局，`export_json` 会拒绝导出不兼容的版本。

## 调用方与边界

[首页](../../apps/foundation/home.tsx)发起编辑，[Foundation 宿主](../cavetto-foundation-host/src/providers.rs)负责读写布局。当前布局读取出错时，`restore_with` 依次尝试上次布局和内置布局。`validate_save` 校验草稿并判断旧布局能否作为备份。导入布局不能授予[宿主能力](../../docs/specs/capability-and-platform.md)。

## 测试与验证入口

在仓库根运行 `cargo test --locked -p cavetto-host-home --lib`，检查复制后的独立标识、版本兼容和损坏回退。
