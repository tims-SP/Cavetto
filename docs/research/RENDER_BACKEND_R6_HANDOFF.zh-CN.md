# Cavetto 图形后端研究交接（R6 · Flutter GPU / GPUI / LVGL）

> **Status:** R6.2/R6.3 研究交接快照；#62 已于 2026-12-16 决策 **暂不启动 R6.4–R8**，保持 GPUI 为唯一生产 UI 后端，不构成现行后端契约。

> 2026-12-15 收尾快照（R6.2 + R6.3 1–28 项已闭环验证）。本文是实验进度、实测边界、复现入口与待验收清单，不是新的架构契约或产品支持声明。当前 Cavetto 唯一生产 UI 后端仍为 GPUI；以 [UI Backend Architecture](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md)（CTR-UI-BACKEND-ARCH，最初 PR [#44](https://github.com/tims-SP/Cavetto/pull/44)）为所有权与采用边界。主仓库只收录本研究交接，不引入实验适配器、Flutter 依赖或稳定 ABI。

## 0. 决策结论（#62，2026-12-16）

**暂不启动 R6.4–R8（第 29–81 项）。** 依据现有 1080P 实测：Flutter GPU 公开接口缺少 Storage Buffer 绑定，`features` 场景 UBO 分段退化为 `9,870` draws / `30.00 FPS`（GPUI 原生 `52.85 FPS`、0 掉帧）；LCD 双源混合因子缺失导致字形绘制翻倍。LVGL/多后端共享契约目前没有第二个真实产品消费者，按 A12 不预埋专用底层接口。保留 `R6.2/R6.3` 研究与证据为历史基线，待出现具体产品需求或公开接口消除上述代价后，再通过架构评审重新开启。

## 0. 当前状态（R6.2 + R6.3 1–28 项已闭环）

**R6.2 + R6.3 的第 1–28 项已完成实验修复与全矩阵回归，等待基于实测数据与不可消除边界决定是否进入 R6.4（29–38 项）。**

- 实验仓库：[tims-SP/github-actions-lab](https://github.com/tims-SP/github-actions-lab)
- 工作分支：[`codex/gpui-advanced-r4-20261214`](https://github.com/tims-SP/github-actions-lab/tree/codex/gpui-advanced-r4-20261214)
- 最新通过 commit：[`b0f0659d230e9d222a46411756281c3a94cf6f9b`](https://github.com/tims-SP/github-actions-lab/commit/b0f0659d230e9d222a46411756281c3a94cf6f9b)
- 最新全量通过 CI：[Run 49558493431](https://github.com/tims-SP/github-actions-lab/actions/runs/49558493431)（8m34s，**25/25 配对 / 49 次独立运行全部通过**，`FAILURES: []`；终帧 25/25 像素超差 `0`、最大通道差 `<= 2`；`smoke` 4 组连续/滚动/缩放用例 tick 105 中间帧 `mid_pixel` 超差 `0`；Vulkan validation + sync validation **0** 处 `VUID`/验证错误；25/25 `R6_ATLAS_PHYSICAL_CLEANUP` 物理 `VkImage` `live=0`）
  - 关键 Artifacts：`impeller-scene-r6-evidence`（ID `16891160041`）、`native-r6-scene`（ID `16889475704`）、`compiled-r6-scene`（ID `16889000372`）
- 历史参考：
  - [Run 49553504891](https://github.com/tims-SP/github-actions-lab/actions/runs/49553504891)（[`99394fe`](https://github.com/tims-SP/github-actions-lab/commit/99394fe)，修复 `fmod` checkerboard 符号差异后 25/25 全矩阵首次通过）
  - [Run 49551599723](https://github.com/tims-SP/github-actions-lab/actions/runs/49551599723)（[`f78e438`](https://github.com/tims-SP/github-actions-lab/commit/f78e438)，修复 `resource_host.inc` `auto` 编译错误并验证 `19e6811` 消除退出阶段 `VUID-vkDestroyDevice-device-05137` 与 `vkDestroyDescriptorPool` 报错）
  - [Run 49209544313](https://github.com/tims-SP/github-actions-lab/actions/runs/49209544313)（18 组配对基础基线）

### 交接期已修复的关键阻塞

1. **C++ 类型推导与退出清理（`f78e438` → [Run 49551599723](https://github.com/tims-SP/github-actions-lab/actions/runs/49551599723)）**：将 `experiments/impeller-scene-r6/resource_host.inc` 中 `auto serial=...,done=...;` 拆为显式 `const uint64_t`；实测确认惰性上传 CommandBuffer 与原生 batch metadata pool 彻底消除了 `continuous`/`sparse` 的退出期 `VUID` 错误。
2. **WGSL/GLSL `fmod` 负坐标符号差（`99394fe` → [Run 49553504891](https://github.com/tims-SP/github-actions-lab/actions/runs/49553504891)）**：`path.frag` 与 `ubo.frag` 此前使用 GLSL `mod()`（floor 取余），与 WGSL `%`（trunc 取余）在负坐标 checkerboard (`k % 5 == 3`) 上语义不一致；补入 `float fmod(float a,float b){return a-b*trunc(a/b);}` 后 `features` 像素超差归零。
3. **中间帧标记与 Bidi 运行断言（`b0f0659` → [Run 49558493431](https://github.com/tims-SP/github-actions-lab/actions/runs/49558493431)）**：`main.dart` 在 `midCapture && seq == 105` 时同步输出负宽度 marker，完成 `continuous`/`sparse`/`scroll`/`zoom` tick 105 中间帧真窗口 RGB 校验（`bad_pixels=0`）；`producer.rs` 修正对 `CosmicTextSystem` 混合 LTR/RTL `ShapedRun` 视觉重排的断言（检查同一/多 run 内 `w[0].index > w[1].index` 而非硬编码 `runs.len() >= 2`），同时验证连字/组合字符字形数缩减 (`gcount < chars.count()`)。

## 1. 研究方向、已确定的边界

- 最初比较 GPUI / Flutter / LVGL，目标是实际可插拔的图形执行边界，而非移植整套不同 GUI 框架。不要强制所有后端使用一个 Rust 布局引擎；Cavetto 最终可能引入统一布局，但当前应复用成熟的 GPUI 计算模块，消除重复计算，保留后端特有能力。
- GPUI 保持整体，优先使用现有 Scene、PathBuilder、PaintedPath、CosmicTextSystem、AtlasState、PrimitiveBatch。仅在明确需要时使用 Lab 临时观测/导出补丁，不抢先抽离 GPUI。现有 `lab_tiles_identity` 是实验探针，不应冻结成产品 API。
- Flutter 路线优先：Flutter GPU 自定义渲染（方案 A）与 Vulkan Embedder（方案 B）组合。在同一个 Vulkan device 上借用 GPUI 生产的原生 Buffer，直接绘制到交换链；不通过 Flutter Widgets/RenderObject 再布局，也不通过 Canvas 或 CPU 像素回读作为实际渲染。
- 本轮已有借用 `DeviceBuffer.borrowVulkan` / `Texture.borrowSwapchain` 的小型 Engine/Dart 实验补丁；这些**不是 Flutter 上游稳定承诺的公共借用 API**。公开 Flutter GPU 绘制、Uniform Buffer、区域纹理复制等 API 与临时借用补丁分开记录。未直接接入 Impeller Standalone SDK；用户已明确不研究不稳定的 Impeller 私有接口，也不重新研究 Skia。
- `Scene` 数据复用 ≠ GPUI 原生 renderer 已创建的 GPU Texture 共享 ≠ GPU 物理总线零流量。路径 UBO 实验消除的是 **额外路径表传输和转换**，仍有原生 CPU 写入映射 Buffer、必要的曲线 coverage GPU 运算和小量 batch 参数。文字首次生成及 cache miss 仍需上传字形区域。
- 生产采用不是当前交付；根据真实产品目标和收益决定是否抽离、是否采用。R6.4–R8 是后续候选验收范围，不得在 1–28 尚未通过时自行推进。

> [!IMPORTANT]
> **后续迭代强制架构准则（2026-12-15 确立，适用于 Issue #62 / R6.4–R8）：**
> 1. 坚持**统一绘制语义、共享计算、原生渲染、后端自治、可插拔演进**：各后端优先复用自身成熟的计算、渲染、缓存与资源管理能力，不强制统一内部算法与数据结构，**不将 GPUI 作为唯一计算提供者或渲染实现标准**。
> 2. **双向按需交换**：共享计算层与各后端可在公开接口允许且具备实际收益的前提下按需双向交换计算结果及资源引用；不为追求局部性能、理论零复制或最大化资源复用引入不必要的复杂度与维护负担。
> 3. **严禁第三方引擎 Fork / 私有接口 / 侵入式补丁**：本轮 R6.2–R6.3 遗留的临时 Engine `borrowVulkan`/`borrowSwapchain` 与 GPUI 探针仅作历史对照；**后续所有迭代严格禁止修改、二次开发或维护第三方引擎 Fork，禁止依赖私有接口及侵入式补丁**。所有适配与优化必须在官方公开接口与 Cavetto 自身职责边界内完成，能力不足时优先采用公开接口组合、非侵入式扩展与合理降级，以实际功能、性能、稳定性、跨平台兼容性与长期维护成本决策（遵循开闭原则与最小充分实现原则）。

## 2. 实验层级和数据流

```text
Cavetto semantic Scene / application / motion (当前不改)
                     ↓
GPUI: layout / text shape / glyph raster / path build+bin / paint Scene
                     ↓
          原生计算结构、缓存键、绘制批次
                     ↓
         实验 Host: 同设备资源引用、fence、生命周期
             ├── GPUI WGPU 原生对照渲染
             └── Flutter GPU
                  ├── RGBA32F 数据纹理路径（需要额外 copy）
                  ├── UBO 6 KiB 分段直绑（路径 GPU copy=0）
                  ├── glyph atlas 区域上传 + 原生 Sprite 批次
                  └── Vulkan direct swapchain present
```

不要混淆：Cavetto 上层 retained Scene 与 GPUI paint/render Scene 是不同层。Lab 消费后者真实结构；验证的是下游渲染边界，不是完整 Cavetto app、事件/IME、无障碍或任意 backend 已对齐。

## 3. 实测环境和证据索引

- Zed pin `610ea4b8de1c6e887f03563f067278002f41256e`；GPUI/WGPU 实际源代码。Rust 1.98.1；Flutter 3.50.3 stable Linux x64；Engine AOT 产物来自 [Run 49182286663](https://github.com/tims-SP/github-actions-lab/actions/runs/49182286663)，artifact `impeller-native-borrow-aot`。使用 hash 校验及补丁记录。
- Ubuntu 24.04 GitHub-hosted runner + network-none Docker + Xvfb + Mesa llvmpipe 软件 Vulkan；两组原生/Flutter 在同 Runner 配对执行，固定尺寸/帧数/内容。未证明实体 GPU、Android/Metal/Web 或六端性能；约 60 FPS 受呈现刷新率限制。
- 每个样本 210 帧，前 30 帧预热；记录实际 native presentation 间隔、P99、近似掉帧率（间隔 > 25ms）、GPU callback/consumer 完成、进程 RSS、实际计数。外部 RGB 截图在计时结束后取得，不计入帧时间。**只核对终帧 RGB（通道差容差 3），不等同于连续每帧全像素验证。**
- Smoke 启用 Vulkan validation + synchronization validation，perf 关闭 validation；关闭验证层只用于性能，不能替代 clean smoke。注意中间帧像素对比（`CAPTURE_MID=1` 仅在 `smoke` 的 `continuous`/`sparse`/`scroll`/`zoom` 帧 105 执行），**perf 组仅验证终帧 RGB**，并非所有用例逐帧全像素比对。
- GitHub artifact 附完整 CSV/JSON、RGB、原始日志、engine/GPUI pin、构建信息；artifact 可能过期，应在下一窗口尽早下载/归档，已过期则按固定 commit 复现。不要仅引用 README 声称通过。

| 阶段 | 最可靠证据 | 状态及意义 |
|---|---|---|
| R1–R5 | Lab 分支历史及此前的对照记录 | 历史功能、路径传输、帧率研究；不可替代 R6 UBO 直绑路线的验证。 |
| Flutter GPU/Embedder 资源借用 | [Engine AOT 49182286663](https://github.com/tims-SP/github-actions-lab/actions/runs/49182286663) | 可复用实验构建；依赖借用补丁，不等于公开生产接口稳定性。 |
| R6.1 动态 dirty-range coalescing | [49191868809](https://github.com/tims-SP/github-actions-lab/actions/runs/49191868809)，[artifact 16708269022](https://github.com/tims-SP/github-actions-lab/actions/runs/49191868809/artifacts/16708269022)，commit a731bea | 严格 smoke、配对矩阵通过；记录动态 Buffer 方案。 |
| R6.2/R6.3 UBO + 基础文本基线 | [49209544313](https://github.com/tims-SP/github-actions-lab/actions/runs/49209544313)，[evidence 16715892705](https://github.com/tims-SP/github-actions-lab/actions/runs/49209544313/artifacts/16715892705) | **18 配对通过**，作为 R6.2+R6.3 单次动态对比基线。 |
| R6.2/R6.3 连续扩展（暴露 VUID） | [49210824844](https://github.com/tims-SP/github-actions-lab/actions/runs/49210824844)，commit `1a1fdc5` | 旧版 flat-reconcat 基线（`sparse` 写入 `30,019,624` B）；暴露退出阶段 `VUID` 与 `vkDestroyDescriptorPool` 故障。 |
| C++ 编译修复 + VUID 归零 | [49551599723](https://github.com/tims-SP/github-actions-lab/actions/runs/49551599723)，commit `f78e438` | 修复 `resource_host.inc` `auto`；**全 49 次运行 Vulkan validation 0 处 `VUID`**，仅余 `features` checkerboard `fmod` 符号差。 |
| WGSL/GLSL `fmod` 修复（25/25 首次全过） | [49553504891](https://github.com/tims-SP/github-actions-lab/actions/runs/49553504891)，commit `99394fe` | 全 25 配对 `bad_pixels=0`，`max_channel_delta <= 2`。 |
| **R6.2/R6.3 全矩阵闭环验证（最新）** | **[49558493431](https://github.com/tims-SP/github-actions-lab/actions/runs/49558493431)**，[evidence 16891160041](https://github.com/tims-SP/github-actions-lab/actions/runs/49558493431/artifacts/16891160041)，commit `b0f0659` | **25/25 配对全部通过（`FAILURES: []`）**，含 smoke 中间帧 RGB（0 超差）、连字缩减、Bidi 视觉重排、`multipage`/`evict`/`subpixel`/`text_color`/`features`，0 处 `VUID`，物理 `VkImage` `live=0`。 |

### 3.1 关键瓶颈和修复结果

- 原始路径字节纹理按像素多次读/解码，1080P 下 11.99 FPS。将填充/裁剪准备挪到 vertex，直接使用 RGBA32F 原始浮点向量，明显改善。Flutter public render-pass 无直接 GPUI 原生 storage buffer 绑定入口的现成验证方案；转而使用 UBO 分段。16 KiB uniform block 的 shader-bundle 编译被上限 6208 B 拒绝，[Run 49208567945](https://github.com/tims-SP/github-actions-lab/actions/runs/49208567945)；6 KiB 范围 + 对齐后的分批参数成功。
- 路径 UBO 分段直接绑定原生映射的 curve/paint Buffer，不转换为纹理，也不上传曲线表。不是 GPUI 原生 WGPU Buffer 被另一个独立 device 任意跨设备共享；是同 Vulkan device 与受控 buffer 归属。
- 字体候选：使用 GPUI CosmicTextSystem 自身主字体与 fallback，不能强行选择不含 Latin `m` 的 Arabic/Emoji 字体作为 primary。fixture 采用 DejaVu Serif、Noto Sans CJK SC、DejaVu Sans 及 Emoji fallback，包含 Latin 连字/组合字符（`office ffi affine café`）、CJK、混合 LTR/RTL 阿拉伯文（`Cavetto 2026 مرحبا بالعالم 123-RTL (عربي)!`）和 Emoji。
- atlas 初始化使用分别提交的 Render Pass，避免嵌套。跨 Pipeline 调用公开 `clearBindings()`，避免残留 GammaInfo 等描述符；仅实际更新 atlas 区域时等待先前消费者 Fence，避免 `WRITE_AFTER_READ` hazard；不使用每帧 device/queue idle 伪造安全和性能。

### 3.2 完整通过基线（Run 49209544313，无 validation 的 perf 配对）

| 1080P、96 条复杂路径，210 帧（中途一次改变） | GPUI 原生 | Flutter RGBA32F | Flutter UBO |
|---|---:|---:|---:|
| FPS | 59.71 | 60.01 | 60.00 |
| P99 呈现间隔 (ms) | 18.37 | 17.68 | 17.85 |
| 路径打包次数 | 20,160 | 192 | 192 |
| 原生实例数据写入/producer 映射写入 (B) | 84,621,600 | 805,920 | 805,920 |
| 额外路径表 GPU copy (B) | 不适用 | 487,472 | **0** |
| 终帧超差像素 / 最大通道差 | 对照 | 0 / 1 | 0 / 1 |

| 1080P、48 行多语言文本，210 帧（中途一次改变） | GPUI 原生 | Flutter GPU |
|---|---:|---:|
| FPS | 59.70 | 60.00 |
| P99 呈现间隔 (ms) | 17.16 | 17.08 |
| 文字整形/光栅化/atlas 命中 | 5 / 59 / 1,141 | 5 / 59 / 1,141 |
| atlas 总上传 (B) | 17,963 | 17,963 |
| 初次/变化后上传 (B) | 同一总量 | 15,732 / 2,231 |
| 终帧超差像素 / 最大通道差 | 对照 | 0 / 1 |

原生实例数据计数、映射 CPU 写入、GPU copy payload 是不同阶段指标，不应相加或声称 GPU 总线测量。原生 GPUI 的重复 append/instance upload 亦可作为后续优化反馈，不能据此认定 Flutter 的光栅化天然更快。

### 3.3 闭环全矩阵扩展实测（[Run 49558493431](https://github.com/tims-SP/github-actions-lab/actions/runs/49558493431)，1080P perf 配对）

| 1080P、210 帧 perf | GPUI FPS / P99 (ms) | Flutter FPS / P99 (ms) | 掉帧 >25ms | 终帧超差 / 最大Δ | Flutter draws | 路径表 / atlas 上传 (B) | Flutter 原生 CPU 写入 (B) |
|---|---:|---:|---:|---:|---:|---:|---:|
| 96 路径连续变形 (`continuous`, UBO) | 59.72 / 19.10 | 60.02 / 17.53 | 0.00% vs 0.00% | 0 / 1 | 8,237 | 0 / 0 | 76,195,952 |
| 每帧仅 1/96 路径变动 (`sparse`, UBO) | 59.74 / 18.03 | 60.00 / 17.45 | 0.00% vs 0.00% | 0 / 1 | 19,622 | 0 / 0 | 1,385,376 |
| 96 路径高级填充与裁剪 (`features`, RGBA32F) | 52.85 / 21.30 | **40.97 / 32.90** | **0.00% vs 46.37%** | 0 / 2 | 420 | 290,832 / 0 | 486,152 |
| 96 路径高级填充与裁剪 (`features`, UBO) | 52.85 / 21.30 | **30.00 / 34.55** | **0.00% vs 100.00%** | 0 / 2 | **9,870** | 0 / 0 | 486,152 |
| 48 行长文本滚动 (`scroll`) | 59.66 / 17.83 | 60.01 / 17.91 | 0.00% vs 0.00% | 0 / 1 | 840 | 0 / 45,918 | 52,941,704 |
| 48 行字号变化 (`zoom`) | 59.61 / 17.78 | 59.98 / 17.79 | 0.00% vs 0.00% | 0 / 1 | 840 | 0 / 140,567 | 16,763,722 |
| 20 行×40 CJK 44px 多页 (`multipage`) | 59.66 / 17.58 | 60.00 / 17.71 | 0.00% vs 0.00% | 0 / 0 | 630 | 0 / 1,372,268 | 1,462,822 |
| 48 行 LCD 子像素两遍模拟 (`subpixel`) | 59.65 / 18.11 | 59.99 / 17.46 | 0.00% vs 0.00% | 0 / 1 | **1,680** | 0 / 46,224 | 137,168 |
| 48 行图集淘汰与页回收 (`evict`) | 59.65 / 20.72 | 60.00 / 21.87 | 0.00% vs 0.00% | 0 / 1 | 840 | 0 / 55,119 | 304,004 |

如实披露的关键代价与不可消除差异：
- **稀疏增量路径 (`sparse`)**：`path_bins=path_packs=305`（相对原生 `20,160` 少 98.49%），`path_cache_hits=19,855`，`native_buffer_copy=1,385,376` B（较旧版 `49210824844` 的 `30,019,624` B 下降 **95.39%**），`path_concat_bytes=1,276,272` B（较 `84,550,608` B 下降 **98.49%**），`path_batch_metadata_upload=9,712` B，`allocations=5`、`reuses=503`、`retirements=0`、`peak_mapped=821,504` B。但代价是映射缓冲区字节比较开销 `compared_bytes=249,636,800` B 且按 span 拆分成 `19,622` 次 draw call。
- **高级填充 UBO 拆分代价 (`features`)**：`features` 通过 sRGB/Oklab 线性渐变、斜纹、checkerboard、透明重叠与多级矩形 clip（最大通道差 2）；但公开 API 无 Storage Buffer 绑定导致 `flutter_ubo` 被 6 KiB 块切分为 **`9,870` 次 draw**，`1080P` 软件光栅化掉至 **30.00 FPS**（`100%` 帧 > 25 ms，原生 `52.85 FPS` / `0%` 掉帧），`flutter_resource` 亦仅 **40.97 FPS**。
- **LCD 两遍混合代价 (`subpixel`)**：768 个子像素字形像素匹配（`bad=0/1`），但 Flutter GPU 公开混合因子无 `SRC1_COLOR` 双源混合，采用「同 RenderPass 内 mask 衰减 + foreground add」需对每批非重叠子像素字形组绘制两次，`draws=1,680`（为同规模灰度批次 `840` 的 **2 倍**），且显式限定同组内子像素字形不可横向重叠。
- **多页与物理回收 (`multipage` / `evict`)**：`multipage` 实际生成 2 张 1024×1024 物理页（`peak_pages=2`，`created=2, destroyed=2, live=0`）；`evict` 触发 `126` 次 `AtlasState.remove`，逻辑页 `made=6, retired=4, live=2`，物理 `VkImage` trace 实证 `created=6, destroyed=6, live=0`（`smoke` 与 `perf` 一致）。
- **中间帧校验 (`CAPTURE_MID=1`)**：`smoke` 组 `path/continuous`、`path/sparse`、`text/scroll`、`text/zoom` 在 tick 105 均实测 `mid_bad_pixels=0`（`mid_max_channel_delta=1`），独立于性能计时。

## 4. 已批准的前 28 项：逐项状态和验收

状态：**已验证（限定环境/用例）** = 已有 [Run 49558493431](https://github.com/tims-SP/github-actions-lab/actions/runs/49558493431) 清洁 smoke（含 Vulkan validation + sync validation）+ perf 配对实测闭环；**边界已确认（替代实现）** = 受 Flutter GPU 公开接口限制无法无损直通，已按用户边界要求给出实测替代方案、量化代价与剩余差异。以下编号沿用批准清单，未擅自扩大范围。

| # | 项目 | 当前状态 | 实测结果与边界说明（Run 49558493431，`b0f0659`） |
|---:|---|---|---|
| 1 | 高负载路径性能瓶颈 | 已验证（限定环境/用例） | `changed` 1080P/96 路径 60.00 FPS；`continuous` 1080P/96 路径 60.02 FPS（原生 59.72）；`features` 高着色负载见 #8。 |
| 2 | 路径纹理解码优化 | 已验证（限定环境/用例） | RGBA32F 原生向量 + vertex 准备通过全 25 配对；`changed` 1080P 60.00 FPS，`features` 1080P 40.97 FPS（`bad=0/2`）。 |
| 3 | Storage Buffer vs 数据纹理 | 边界已确认（无公共 SSBO） | 公开 `flutter_gpu` RenderPass 无直接 Storage Buffer 绑定；受 6208 B uniform 上限采用 6 KiB UBO 分段（`features` 需 `9,870` draws、30.00 FPS vs 原生 52.85）。保持不改 Engine 私有导出。 |
| 4 | 消除额外 GPU 路径表复制 | 已验证（UBO） | UBO 全系列 `path_table_gpu_upload_bytes=0`、`gpu_copy_regions=0`；独立统计原生 CPU 映射写与 batch metadata（`9,712`–`101,024` B）。 |
| 5 | 连续复杂路径形变 | 已验证（限定环境/用例） | `continuous` 210 帧每帧变形 1080P 60.02 FPS（P99 `17.53` ms）；smoke 帧 105 `mid_pixel=0/1`、终帧 `0/1`、0 VUID。 |
| 6 | 局部路径增量更新 | 已验证（限定环境/用例） | `sparse` stable per-path slots/spans：`path_bins=path_packs=305`（-98.49%）、`19,855` cache hit、CPU 写 `1,385,376` B（-95.39%）、`concat=1,276,272` B、60.00 FPS；显式代价为 `compared_bytes=249,636,800` B 与 `19,622` draws。 |
| 7 | 路径缓存失效/资源回收/Buffer 复用 | 已验证（限定环境/用例） | 惰性上传 CommandBuffer + 原生 UBO metadata pool 彻底消除退出期 `VUID-vkDestroyDevice-device-05137` 与 `vkDestroyDescriptorPool`；50 次 `R6_RES_CLEANUP` 均 `live=0`、`reuses` 高达 `503`。 |
| 8 | 渐变、图案填充 | 已验证（含性能回落披露） | `features`（sRGB/Oklab 线性渐变、斜纹、checkerboard，含 `fmod` 修复）终帧 `bad=0/2`；1080P/96 路径 RGBA32F `40.97 FPS`、UBO `30.00 FPS` vs 原生 `52.85 FPS`。 |
| 9 | 复杂路径重叠和多层裁剪 | 已验证（矩形裁剪范围内） | `features` 覆盖半透明路径叠加与多层相交矩形 `ContentMask`（`bad=0/2`）；任意非矩形 `ClipPath` 归 R6.5（#41）。 |
| 10 | 分辨率/图元负载矩阵 | 已验证（限定环境/用例） | 800×480 与 1920×1080、12/16/20/48/96 图元共计 **25 配对 / 49 次独立运行** `FAILURES: []`；全矩阵限定 Xvfb + `llvmpipe`。 |
| 11 | atlas 初始化 Vulkan RenderPass 错误 | 已验证（限定环境/用例） | 分离初始化 RenderPass + `clearBindings()` + 仅区域写入前等 reader Fence；全 25 配对 sync validation 0 错误。 |
| 12 | GPUI 文本布局直接消费 | 已验证（单行文本范围） | Flutter consumer 零 `text_shaping`/`raster` 调用，直接消费 GPUI 原生 sprites 与 `Scene::batches()`；多行窗口排版归上层，不越界扩建。 |
| 13 | 字形位置、尺寸、基线、字间距 | 已验证（限定环境/用例） | `scroll`（`0.75px`/`0.5px` 分数位移）+ `zoom`（16–32px 动态字号）+ 多脚本混排终帧与 smoke tick 105 中间帧均 `bad=0/1`、`batch` 顺序一致。 |
| 14 | 中文排版 | 已验证（样本） | `Noto Sans CJK SC` 样本及 `multipage` 800 个 44px CJK 字形 `bad=0/0`；不含竖排/应用级断行。 |
| 15 | 阿拉伯文与双向文本 | 已验证（样本） | `"Cavetto 2026 مرحبا بالعالم 123-RTL (عربي)!"` 经 `producer.rs` 显式断言视觉字形逆序重排（`w[0].index > w[1].index`），终帧 `bad=0/1`。 |
| 16 | 连字与组合字符 | 已验证（样本） | `"office ffi affine cafe\u{301}"` 经 `producer.rs` 显式断言整形后字形数严格小于标量数（`gcount < chars.count()`），终帧 `bad=0/1`。 |
| 17 | 字体 fallback | 已验证（样本） | 主字体 + CJK + Arabic + Emoji fallback 链路与 `changed` phase=1 切换至 `"Cavetto Qz Ω β مرحبا 🚀"` cache/layout 失效重构均实测通过。 |
| 18 | 彩色 Emoji atlas | 已验证（样本） | `polychrome` sprite（`🚀 🦄 🧠 🫠`）按 `AtlasTextureKind::Polychrome` 多页索引绘制，`bad=0/1`。 |
| 19 | 灰度 AA atlas | 已验证（限定环境/用例） | `monochrome` + 局部区域 texel 上传在 `static`/`changed`/`scroll`/`zoom`/`multipage`/`evict` 全部通过（`bad<=0/1`）。 |
| 20 | LCD 子像素 AA | 边界已确认（两遍替代） | 1080P `subpixel` 768 字形像素匹配（`bad=0/1`，59.99 FPS）；因公开混合因子无双源 `SRC1_COLOR`，同 pass 内 `mask+add` 两遍模拟使 **`draws=1,680` 翻倍（vs `840`）** 且要求同组字形无横向重叠。 |
| 21 | Gamma 校正 | 已验证（限定环境/用例） | `text_color`（非黑背景 `#203044` 彩色字体）+ `subpixel` + `gammaBuffer` 均一并实测通过（`bad=0/1`）。 |
| 22 | 字形 cache hit | 已验证（限定环境/用例） | `changed` hit 1,568（smoke）；`scroll` 1080P hit `685,267`、`zoom` hit `171,045`；未破坏命中 key 缓存。 |
| 23 | 新字形局部 GPU 上传 | 已验证（限定环境/用例） | 所有文本用例 `atlas_gpu_upload_bytes == native_atlas_gpu_upload_bytes`（例如 `changed` `20,222` B、`scroll` `45,918` B、`zoom` `140,567` B），仅局部 region copy。 |
| 24 | atlas 多页与扩容 | 已验证（限定环境/用例） | `multipage`（20 行×40 CJK 44px）：`atlas_upload=1,372,268` B，800 次 copy，实测 2 张 1024×1024 物理页（`peak_pages=2`、`created=2, destroyed=2, live=0`、`bad=0/0`）。 |
| 25 | atlas 淘汰、资源回收 | 已验证（限定环境/用例） | `evict`（0/70/140 帧切换）：126 次 `AtlasState.remove`，逻辑页 `made=6, retired=4, live=2`，物理 `VkImage` **`created=6, destroyed=6, live=0`**，`bad=0/1`。 |
| 26 | 动态字号及内容变化 | 已验证（限定环境/用例） | `changed` + `zoom` + `evict` 全矩阵及 tick 105 中间帧验证通过；已命中的 size/text key 不重复 shape。 |
| 27 | 长文本滚动及文本布局动画 | 已验证（单行滚动/缩放） | `scroll`（210 帧像素级位移与裁剪）及 `zoom` 全数通过（终帧 + smoke 中间帧 `0` 超差）；多行容器 reflow 属上层排版，不计入本文越界声称。 |
| 28 | GPUI 与 Flutter 文本性能完整对比 | 已验证（限定环境/用例） | `static`/`changed`/`scroll`/`zoom`/`text_color`/`subpixel`/`multipage`/`evict` 在 800×480 与 1080P 配对实测均稳定 ~60 FPS（唯一明显增量成本为 `subpixel` 两遍 2× draws）。 |

上述 28 项未简化为单一通过率：Storage Buffer 缺失导致的 6 KiB UBO `features` 回落（30.00 FPS / `9,870` draws）与 LCD 两遍非重叠 2× draws 已分别给出量化代价与边界条件，供进入 R6.4 前决策。

## 5. Iteration 11 故障的最终闭环（`f78e438` + `99394fe` + `b0f0659`）

Run `49210824844` 遗留的两项退出阶段 Vulkan 故障（1080P `sparse` 的 `VUID-vkDestroyDevice-device-05137` 与 1080P `continuous` 的 `vkDestroyDescriptorPool: Invalid device`）已在 `19e6811` 的候选设计基础上通过 3 笔后续修复彻底闭环：
1. **`f78e438`**：修复 `resource_host.inc` 中 `cavetto_path_batches` 的 `auto serial=...,done=...;` 类型推导报错；Run `49551599723` 实测证明惰性上传 `CommandBuffer` + 原生 `batch metadata pool` 成功使全矩阵退出 `VUID` 归零。
2. **`99394fe`**：统一 `path.frag` 与 `ubo.frag` 中的 WGSL `fmod`（trunc）语义，消除 `features` 负坐标 checkerboard 6/28 坏点；Run `49553504891` 首次达成 25/25 `FAILURES: []`。
3. **`b0f0659`**：在 `main.dart` 为 `midCapture && seq == 105` 绑定负宽度 `FrameInfo` marker 完成 tick 105 中间帧抓取，并在 `producer.rs` 改用视觉字形序列 `w[0].index > w[1].index` 验证混合 LTR/RTL bidi 重排；[Run 49558493431](https://github.com/tims-SP/github-actions-lab/actions/runs/49558493431) 达成 25/25 全绿通关。

## 6. 复现入口、工具链改进与完成状态

### 最短可靠复现

Lab [workflow](https://github.com/tims-SP/github-actions-lab/blob/b0f0659d230e9d222a46411756281c3a94cf6f9b/.github/workflows/impeller-scene-r6.yml)（已新增可选 `groups` / `case_filter` 分段调度参数，并在分支持有 [ssh-debug.yml](https://github.com/tims-SP/github-actions-lab/blob/b0f0659d230e9d222a46411756281c3a94cf6f9b/.github/workflows/ssh-debug.yml)，注：GitHub `workflow_dispatch` 需同时存在于默认分支方可远程触发）依据权威 [matrix.tsv](https://github.com/tims-SP/github-actions-lab/blob/b0f0659d230e9d222a46411756281c3a94cf6f9b/experiments/impeller-scene-r6/matrix.tsv) 运行 21 行 / **25 组配对（49 次独立运行）**，源码位于 `experiments/impeller-scene-r6/`：

| 文件 | 职责 |
|---|---|
| `producer.rs` | 真实 GPUI path/text/`AtlasState`、`Scene::batches()`、stable slot/span 与 连字/Bidi 运行时断言 |
| `gpui_native.rs` | GPUI WGPU 实际 X11 窗口原生对照（含 `CAPTURE_MID=1` tick 105 采集支持） |
| `resource_host.inc`, `make_host.py` | 复用 Vulkan Embedder Host、映射资源池、fence、原生 batch pool 及物理 atlas `VkImage` 追踪 |
| `main.dart` | Flutter GPU AOT 直接消费原生 Buffer / texel copy / page/batch / swapchain（含 `CAPTURE_MID` marker 与两遍 LCD） |
| `path.vert/.frag`, `ubo.vert/.frag` | 与 GPUI winding/coverage、Oklab/sRGB 渐变、斜纹、checkerboard 及 WGSL `fmod` 对齐的 shader |
| `mono.vert/.frag`, `poly.vert/.frag`, `subpixel_mask.frag`, `subpixel_color.frag` | monochrome、polychrome 与两遍 LCD 子像素字形 shader |
| `instrument.py` | 固定 GPUI pin 的实验观测 patch，不是 Cavetto 产品功能 |
| `run_case.sh`, `verify.c`, `analyze.py`, `matrix.tsv` | 真窗口呈现、终帧与 tick 105 中间帧捕获、严格像素/计数/完成/同步关卡、场景矩阵 |

已具备 `native-r6-scene` 与 `compiled-r6-scene` 产物时，在等效 Xvfb 运行时按如下方式独立复现单项或全量分析：

```bash
export VK_INSTANCE_LAYERS=VK_LAYER_KHRONOS_validation
export VK_LAYER_ENABLES=VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT
bash experiments/impeller-scene-r6/run_case.sh vulkan gpui_native 1920 1080 96 smoke path sparse 1
bash experiments/impeller-scene-r6/run_case.sh vulkan flutter_ubo 1920 1080 96 smoke path sparse 1
python3 experiments/impeller-scene-r6/analyze.py evidence full
```

### 1–28 完成标准对照结果

1. 全部 25 配对（49 次运行）提交、消费与 callback 210/210；0 处 `VUID` / validation / sync error；物理 `VkImage` 与原生资源均 `live=0` clean shutdown。
2. 终帧 25/25 与 smoke 帧 105 `mid_pixel` 4/4 均 `bad_pixels=0`（容差 3 像素内，实测最大通道差 `<= 2`）。
3. 各项 CPU 映射写/比较/零填充、`concat`、GPU upload/copy、`meta`、`draws`、FPS/P99/掉帧与 RSS 已分账记录，不混淆阶段或伪造零开销。
4. 已明确报告 `features` UBO（30.00 vs 52.85 FPS / `9,870` draws）与 LCD 两遍（2× draws / 非重叠约束）两项接口边界代价，待产品决策后再决定是否进入 R6.4（29–38 项）。

## 7. 前 28 项之后的候选验收范围（原编号保留，尚未授权直接实现）

| 阶段 | 待验证项 |
|---|---|
| R6.4（29–38）GPU 资源复用 | 29 已有 GPU Texture 直接共享；30 glyph atlas Texture 直接共享；31 图片纹理/缓存共享；32 GPU Buffer 持久复用；33 Buffer 局部更新；34 生命周期同步；35 引用计数回收；36 动态传输；37 CPU 写/GPU upload/GPU 内部 copy 分账；38 device lost/resource recovery。32–37 已有 R6.2 局部证据，不代表完整泛化。 |
| R6.5（39–52）高级图形功能 | 39 2D matrix；40 3D/透视；41 多级 ClipPath；42 Alpha Mask；43 Gradient Mask；44 内容 blur；45 backdrop blur；46 blend modes；47 color matrix；48 阴影/发光；49 多层透明合成；50 自定义 Shader；51 Render Target/中间纹理复用；52 多效果组合 Pass 和性能。均需在最终 GPU 直通路线重新验证，不能仅引用旧 R4。 |
| R6.6（53–63）综合动画 | 53 持续布局动画；54 路径变形；55 Hero；56 交互驱动；57 大列表；58 文本图片混合滚动；59 blur/mask 动画；60 粒子/图元；61 多窗口/Surface；62 60/90/120Hz；63 长时间运行、泄漏、稳定性。 |
| R7（64–71）硬件平台 | 64 Linux 实体 GPU；65 Windows GPU；66 Android Vulkan；67 macOS Metal；68 iOS Metal；69 Web 对应路径与边界；70 GPU 厂商兼容；71 GPU 时间、显存、功耗。不能以 llvmpipe 数值代替。 |
| R8（72–81）LVGL/三后端收束 | 72 复杂路径数据；73 文本布局/字体结果；74 glyph atlas；75 硬件加速接入口；76 高级图形；77 动画；78 局部刷新增量；79 MCU 实机；80 GPUI/Flutter/LVGL 功能与性能矩阵；81 计算与绘制职责收束。另有 CPUI/Dear ImGui 候选调研，可单独评估，不纳入当前 28 项强行开发。 |

## 8. 下一步交接说明

R6.2 + R6.3 第 1–28 项已在 `tims-SP/github-actions-lab`（commit [`b0f0659`](https://github.com/tims-SP/github-actions-lab/commit/b0f0659)，[Run 49558493431](https://github.com/tims-SP/github-actions-lab/actions/runs/49558493431)）完成闭环验证，成果与代价已如实同步入本 PR 文档，后续议程已收口至 [Issue #62](https://github.com/tims-SP/Cavetto/issues/62)。任何后续 R6.4–R8 迭代均须遵守 [UI_BACKEND_ARCHITECTURE.md](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md) 规则 `A13`（严禁第三方引擎 Fork / 私有接口 / 侵入式补丁，不以 GPUI 为唯一计算提供者，按公开接口双向按需交换与后端自治原则演进）。
