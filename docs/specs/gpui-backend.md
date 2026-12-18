# GPUI UI 后端与渲染集成规范

> **Status:** 现行契约与长期演进边界（合并原 `UI_BACKEND_ARCHITECTURE.md`、`GPUI_UPSTREAM_INTEGRATION_PLAN.md`、`RENDERING_CAPABILITY_ROADMAP.md`；对应 `CTR-UI-BACKEND-ARCH`、`CTR-GPUI-UPSTREAM-PLAN`、`FTR-SCN-002/006`、[`FTR-PLT-006`](../product/feature-catalog.md#ftr-plt-006)）。

## 系统位置与跨域耦合

- **分层归属**：`cavetto-gpui-host-renderer`、[`cavetto-gpui-android-backend`](../../crates/cavetto-gpui-android-backend/src/android/dispatcher.rs::AndroidDispatcher)（L4 可替换适配器）；`cavetto-gpui-web-host`（L6 Web 组装）；上游来源固定在 [`tools/upstream/gpui.toml`](../../tools/upstream/gpui.toml) 与 [`architecture-policy.json`](../architecture-policy.json) `gpui_exception`。
- **必须联检的邻居**：
  - 改补丁脚本或 `gpui.toml` → 必须同步更新 `architecture-policy.json` 哈希并经 [`docs_catalog.py --check`](../../tools/docs_catalog.py::verify_code_ref) 校验与架构评审。
  - 改合成层/变换/模糊/坐标 → 必须联检 [Scene & Host](scene-and-host.md)（命中逆变换与几何投影对齐）与 [Motion 规范](motion.md)。
- **核心代码符号**：[`RootHostView`](../../crates/cavetto-gpui-host-renderer/src/backend.rs::RootHostView)、[`GpuiUiBackend`](../../crates/cavetto-gpui-host-renderer/src/backend.rs::GpuiUiBackend)、[`RenderPixelFormat`](../../crates/cavetto-gpui-host-renderer/src/render_target.rs::RenderPixelFormat)、[`TransformMatrix2d`](../../crates/cavetto-scene-mutation/src/ui_backend.rs::TransformMatrix2d)、[`AndroidDispatcher`](../../crates/cavetto-gpui-android-backend/src/android/dispatcher.rs::AndroidDispatcher)、[`prepare_gpui_source.py`](../../tools/prepare_gpui_source.py::main)。

---

## 1. 长期 UI 后端自治边界（`CTR-UI-BACKEND-ARCH`）

- **唯一现行后端**：[GPUI](../../crates/cavetto-gpui-host-renderer/src/backend.rs::RootHostView::render) 是当前唯一生产与开发 UI 后端，但 **GPUI 不是 Cavetto 的产品身份或渲染标准**。不要求立即实现第二后端，但不得将 `gpui*` 类型泄漏至 L1–L3、[Core](../../crates/cavetto-core/src/lib.rs::Core) 或应用层。
- **后端自治原则**：统一绘制语义（[Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene)/[Mutation](../../crates/cavetto-scene-mutation/src/lib.rs::Mutation::Create)/[Motion](motion.md)/[UI Kit](../ui-kit/README.md) 契约）、共享必要计算，但每个后端复用各自成熟的排版、渲染、缓存与 GPU 资源管理；禁止强迫外部引擎改写内部数据结构或以理论零拷贝为由引入私有 API。

---

## 2. 固定 Zed 上游与受控补丁集（`EX-GPUI-UPSTREAM`）

- **唯一编译基线**：固定为 `https://github.com/zed-industries/zed` Tag [`v1.30.2`](../../tools/prepare_gpui_source.py::main)（Commit `610ea4b8de1c6e887f03563f067278002f41256e`），记录在 [`tools/upstream/gpui.toml`](../../tools/upstream/gpui.toml)，由 [`prepare_gpui_source.py`](../../tools/prepare_gpui_source.py) 校验与准备到被忽略的 `.zed-source/` 目录。
- **严禁全仓 fork 或引入第二份 GPUI 依赖**：不得把 GPUI-CE / Sonora 作为 Cargo 依赖直接接入（它们仅作为只读设计参考）。
- **受控补丁脚本集合（禁止静默增删改）**：
  - [`tools/patch_zed_android.py`](../../tools/patch_zed_android.py::main)（Android 平台调度与 `gpui_wgpu` 集成）
  - [`tools/patch_zed_compositor.py`](../../tools/patch_zed_compositor.py)（最小合成层与离屏渲染边界）
  - [`tools/patch_zed_segmenter.py`](../../tools/patch_zed_segmenter.py)（分段/文本能力适配）
  - [`tools/patch_zed_macos.py`](../../tools/patch_zed_macos.py::main)（仅无头/虚拟化 macOS CI 显式 opt-in `GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK=1` 回退，不改物理 Mac 行为）
  - [`tools/patch_zed_apple_present.py`](../../tools/patch_zed_apple_present.py::main)（仅采样/探针任务的 Metal 呈现计时插桩，不进普通运行时）
- **退出条件**：当上游公开能力或替代后端覆盖合成层、2D 变换与滤镜后，评估缩减或退出该例外。

---

## 3. 合成器、2D 变换与渲染能力路线

- **最小合成层与 2D 变换（[`FTR-SCN-006`](../product/features/FTR-SCN-006-gpui-compositor-transform-blur.md)）**：
  - 子树离屏隔离仅对确需隔离的组分配渲染目标，维护明确绘制序、嵌套裁切与 Group Opacity（不同于子节点各自乘透明度）。
  - 2D 仿射变换必须同步更新布局/语义几何边界与**逆变换命中测试**（[`inverse_apply`](../../crates/cavetto-scene-mutation/src/ui_backend.rs::inverse_apply)）；仅像素移动不算完成。
  - **[Content Blur](../../crates/cavetto-scene-mutation/src/ui_backend.rs::TransformMatrix2d::inverse_apply) 与 [Backdrop Blur](../../crates/cavetto-scene-mutation/src/ui_backend.rs::TransformMatrix2d::inverse_apply) 严格分离**：内容模糊只作用于隔离后子树自身；背景模糊采样目标区域之前的背景，严禁自采样反馈环。
- **六端真实能力分级**：Linux / macOS / iOS / Windows / Android (Vulkan 优先、GLES 回退) / Web ([`gpui_web`](runtime-and-core.md#11-wasi-worker-调试边界ctr-spidermonkey-runtime) WebGL2/WebGPU) 各自独立验证并诚实报告 `supported` / `degraded` / `unsupported`（WebGL2 限制不可用 WebGPU 掩盖，Android GLES 需单独实测）。
- **能力积压优先级（P0–P3 摘要）**：先充分暴露固定 GPUI 已有原语（梯度、阴影、Path、裁切），再演进离屏合成与滤镜，最后处理高级排版/3D 透视；上层可独立完成的效果（噪点叠层、静态渐变高亮等）不阻塞渲染器主线。
