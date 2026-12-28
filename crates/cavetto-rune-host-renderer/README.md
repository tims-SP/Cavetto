# cavetto-rune-host-renderer

> [架构定位](Cargo.toml) · `L4-adapter` · `DOM-SCN` · `CMP-HOST-RENDERER`

## 职责

[`RuneView` 和 `view`](src/lib.rs) 将宿主发布的 Scene 转为 Rune 视图。[输入路由](src/input.rs)通过 [`UiEventSink`](../cavetto-scene-mutation/src/ui_backend.rs) 回传事件。宿主在绘制后调用 `frame_drawn_with_viewports` 记录已绘制的视口，避免把场景提交当成绘制完成。

## 调用方与边界

[原生开发宿主](../cavetto-dev-host/src/main.rs)使用 [`RuneUiBackend`](src/backend.rs)。[Web 宿主](../cavetto-rune-web-host/src/page.rs)直接接入共享视图和绘制回调。事件和场景归属见[场景与宿主规范](../../docs/specs/scene-and-host.md)，绘制和输入约束见 [Rune 后端规范](../../docs/specs/rune-backend.md)。

## 测试与验证入口

在仓库根运行 `cargo test --locked -p cavetto-rune-host-renderer --lib`，检查嵌套拖动、虚拟列表滚动和重载。真实画面的比对方式见[视觉回归测试](../../docs/product/features/FTR-TST-009-visual-regression-testing.md)。
