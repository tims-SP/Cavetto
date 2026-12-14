# Cavetto 图形后端研究交接（R6 · Flutter GPU / GPUI / LVGL）

> 2026-12-14 交接快照。本文是实验进度、复现入口与待验收清单，不是新的架构契约或产品支持声明。当前 Cavetto 唯一生产 UI 后端仍为 GPUI；以 [UI Backend Architecture](UI_BACKEND_ARCHITECTURE.md)（CTR-UI-BACKEND-ARCH，最初 PR [#44](https://github.com/tims-SP/Cavetto/pull/44)）为所有权与采用边界。主仓库只收录本研究交接，不引入实验适配器、Flutter 依赖或稳定 ABI。

## 0. 下一窗口从这里继续

**用户已批准执行 R6.2 + R6.3 的第 1–28 项。** 优先解决复杂路径性能、字形图集直接接入，尽可能消除重复计算、内存复制及 GPU 上传。出现问题定位、修复、重新验证；全部验收后才进入 R6.4。不因通过率弱化像素、资源生命周期或性能门槛。

- 实验仓库：[tims-SP/github-actions-lab](https://github.com/tims-SP/github-actions-lab)
- 工作分支：[`codex/gpui-advanced-r4-20261214`](https://github.com/tims-SP/github-actions-lab/tree/codex/gpui-advanced-r4-20261214)
- 最新实验 commit：[19e6811b85a2b7532177761d96932864ad1295ab](https://github.com/tims-SP/github-actions-lab/commit/19e6811b85a2b7532177761d96932864ad1295ab)
- 最新 CI：[Run 49212017174](https://github.com/tims-SP/github-actions-lab/actions/runs/49212017174)，**失败，停在 C++ Host 编译**，Job 151393686014。
- 最近完整通过：[Run 49209544313](https://github.com/tims-SP/github-actions-lab/actions/runs/49209544313)，18 组配对验证，commit [9de741655af76baae1239156f8d059b7749c1545](https://github.com/tims-SP/github-actions-lab/commit/9de741655af76baae1239156f8d059b7749c1545)。
- 中间扩展实测：[Run 49210824844](https://github.com/tims-SP/github-actions-lab/actions/runs/49210824844)，commit [1a1fdc5da11e37cbccf1680c711aab06ea43e4ff](https://github.com/tims-SP/github-actions-lab/commit/1a1fdc5da11e37cbccf1680c711aab06ea43e4ff)，14 组像素/计数通过，但整个 CI 因两个 UBO 用例退出阶段资源错误失败。

### 第一个必须修复的阻塞

在最新 commit 的 `experiments/impeller-scene-r6/resource_host.inc`，`cavetto_path_batches` 新增原生 batch uniform 写入处：

```cpp
auto serial=gpu_host->presents.load(),done=gpu_host->CompletedPresent();
```

Run 49212017174 日志：

```text
Finished release profile [optimized] target(s) in 1m 26s
gpu-host.cpp:355:2: error: inconsistent deduction for ‘auto’: ‘unsigned int’ and then ‘long unsigned int’
```

Rust producer / GPUI 原生对照已编译；Flutter AOT 与 Shader 尚未编译，此次没有运行渲染。最小候选修复是统一为 `uint64_t` 或拆成两个明确类型声明，例如：

```cpp
const uint64_t serial = gpu_host->presents.load();
const uint64_t done = gpu_host->CompletedPresent();
```

**交接时未修改这行或重新运行。** 先修复并提交到现有 Lab 分支，检查 HEAD 防止覆盖其他窗口更新，随后运行现有完整矩阵。不要从头重复 R1–R6.1，也不要在 Cavetto 主仓库提前实现后端。

## 1. 研究方向、已确定的边界

- 最初比较 GPUI / Flutter / LVGL，目标是实际可插拔的图形执行边界，而非移植整套不同 GUI 框架。不要强制所有后端使用一个 Rust 布局引擎；Cavetto 最终可能引入统一布局，但当前应复用成熟的 GPUI 计算模块，消除重复计算，保留后端特有能力。
- GPUI 保持整体，优先使用现有 Scene、PathBuilder、PaintedPath、CosmicTextSystem、AtlasState、PrimitiveBatch。仅在明确需要时使用 Lab 临时观测/导出补丁，不抢先抽离 GPUI。现有 `lab_tiles_identity` 是实验探针，不应冻结成产品 API。
- Flutter 路线优先：Flutter GPU 自定义渲染（方案 A）与 Vulkan Embedder（方案 B）组合。在同一个 Vulkan device 上借用 GPUI 生产的原生 Buffer，直接绘制到交换链；不通过 Flutter Widgets/RenderObject 再布局，也不通过 Canvas 或 CPU 像素回读作为实际渲染。
- 本轮已有借用 `DeviceBuffer.borrowVulkan` / `Texture.borrowSwapchain` 的小型 Engine/Dart 实验补丁；这些**不是 Flutter 上游稳定承诺的公共借用 API**。公开 Flutter GPU 绘制、Uniform Buffer、区域纹理复制等 API 与临时借用补丁分开记录。未直接接入 Impeller Standalone SDK；用户已明确不研究不稳定的 Impeller 私有接口，也不重新研究 Skia。
- `Scene` 数据复用 ≠ GPUI 原生 renderer 已创建的 GPU Texture 共享 ≠ GPU 物理总线零流量。路径 UBO 实验消除的是 **额外路径表传输和转换**，仍有原生 CPU 写入映射 Buffer、必要的曲线 coverage GPU 运算和小量 batch 参数。文字首次生成及 cache miss 仍需上传字形区域。
- 生产采用不是当前交付；根据真实产品目标和收益决定是否抽离、是否采用。R6.4–R8 是后续候选验收范围，不得在 1–28 尚未通过时自行推进。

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
- Smoke 启用 Vulkan validation + synchronization validation，perf 关闭 validation；关闭验证层只用于性能，不能替代 clean smoke。
- GitHub artifact 附完整 CSV/JSON、RGB、原始日志、engine/GPUI pin、构建信息；artifact 可能过期，应在下一窗口尽早下载/归档，已过期则按固定 commit 复现。不要仅引用 README 声称通过。

| 阶段 | 最可靠证据 | 状态及意义 |
|---|---|---|
| R1–R5 | Lab 分支历史及此前的对照记录 | 历史功能、路径传输、帧率研究；不可替代 R6 UBO 直绑路线的验证。R4 的高级绘制能力仍需在最终直通路径复测。 |
| Flutter GPU/Embedder 资源借用 | [Engine AOT 49182286663](https://github.com/tims-SP/github-actions-lab/actions/runs/49182286663) | 可复用实验构建；依赖借用补丁，不等于公开生产接口稳定性。 |
| R6.1 动态 dirty-range coalescing | [49191868809](https://github.com/tims-SP/github-actions-lab/actions/runs/49191868809)，[artifact 16708269022](https://github.com/tims-SP/github-actions-lab/actions/runs/49191868809/artifacts/16708269022)，commit a731bea | 严格 smoke、配对矩阵通过；记录动态 Buffer 方案。 |
| R6.2 初次复杂路径 | [49199831014](https://github.com/tims-SP/github-actions-lab/actions/runs/49199831014) | 800×480、16 路径真实窗口像素通过；文本初次字体匹配失败。 |
| R6.2 高负载瓶颈 | [49200263957](https://github.com/tims-SP/github-actions-lab/actions/runs/49200263957) | 1080P/96 路径/210 帧终帧像素通过，但 Flutter 11.99 FPS、GPUI 59.73 FPS；文本 atlas 初始化 Vulkan RenderPass 嵌套错误。 |
| R6.2 RGBA32F 优化 | [49208003408](https://github.com/tims-SP/github-actions-lab/actions/runs/49208003408) | 1080P 路径约 59.35 FPS，终帧 2,073,600 像素超差 0；文本 pipeline descriptor 残留导致验证失败。 |
| R6.2/R6.3 UBO + 基础文本 | [49209544313](https://github.com/tims-SP/github-actions-lab/actions/runs/49209544313)，[evidence 16715892705](https://github.com/tims-SP/github-actions-lab/actions/runs/49209544313/artifacts/16715892705)，[compiled 16716021916](https://github.com/tims-SP/github-actions-lab/actions/runs/49209544313/artifacts/16716021916) | **18 配对全部通过**，包括同步、终帧 RGB、资源计数、实际呈现及 clean shutdown。现阶段完整通过基线。 |
| R6.2/R6.3 连续扩展 | [49210824844](https://github.com/tims-SP/github-actions-lab/actions/runs/49210824844)，[evidence 16717141773](https://github.com/tims-SP/github-actions-lab/actions/runs/49210824844/artifacts/16717141773)，[compiled 16716867645](https://github.com/tims-SP/github-actions-lab/actions/runs/49210824844/artifacts/16716867645) | 10 smoke + 4 perf 配对数值/RGB 通过；整个 CI 失败，资源销毁错误（见 §5）。 |
| 最新候选 | [49212017174](https://github.com/tims-SP/github-actions-lab/actions/runs/49212017174)，[失败证据 16717356306](https://github.com/tims-SP/github-actions-lab/actions/runs/49212017174/artifacts/16717356306) | Rust 构建成功；C++ 编译失败；所有后续测试未执行。 |

### 3.1 关键瓶颈和修复结果

- 原始路径字节纹理按像素多次读/解码，1080P 下 11.99 FPS。将填充/裁剪准备挪到 vertex，直接使用 RGBA32F 原始浮点向量，明显改善。Flutter public render-pass 无直接 GPUI 原生 storage buffer 绑定入口的现成验证方案；转而使用 UBO 分段。16 KiB uniform block 的 shader-bundle 编译被上限 6208 B 拒绝，[Run 49208567945](https://github.com/tims-SP/github-actions-lab/actions/runs/49208567945)；6 KiB 范围 + 对齐后的分批参数成功。
- 路径 UBO 分段直接绑定原生映射的 curve/paint Buffer，不转换为纹理，也不上传曲线表。不是 GPUI 原生 WGPU Buffer 被另一个独立 device 任意跨设备共享；是同 Vulkan device 与受控 buffer 归属。
- 字体候选：使用 GPUI CosmicTextSystem 自身主字体与 fallback，不能强行选择不含 Latin `m` 的 Arabic/Emoji 字体作为 primary。fixture 采用 DejaVu Serif、Noto Sans CJK SC、DejaVu Sans 及 Emoji fallback，包含 Latin 连字/组合字符、CJK、阿拉伯文和 Emoji。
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

### 3.3 连续更新实测（Run 49210824844；数值/终帧通过，整轮失败）

| 1080P、210 帧 perf | GPUI FPS / P99 ms | Flutter FPS / P99 ms | 超差像素 | Flutter 原生 CPU 写入 B |
|---|---:|---:|---:|---:|
| 96 路径连续变形 | 48.64 / 23.07 | 59.02 / 25.34 | 0 | 81,796,280 |
| 每帧仅 1/96 路径变动 | 50.86 / 21.88 | 59.01 / 26.06 | 0 | 30,019,624 |
| 48 行长文本滚动 | 59.78 / 18.09 | 60.01 / 18.39 | 0 | 48,791,853 |
| 48 行字号变化 | 59.71 / 18.07 | 59.97 / 17.99 | 0 | 12,309,990 |

- 局部变动：96 初始路径 + 209 次单路径更新 = 305 次路径分箱及局部打包；比原生 renderer 每帧 append 的 20,160 次少 98.49%。缓存命中 19,855 次；场景实例 native 基线 84,584,208 B；Flutter 仍有 84,550,608 B 的全局路径表重新拼接及 1,880,968 B padding 写入；peak mapped 557,312 B，4 个原生分配。**不能将缓存命中误称为不再拼接或零内存操作。**
- 连续变形所需的新几何理应计算一次；禁止的是重复同一计算。同比两端本轮均从同一 producer 逻辑生成，Flutter consumer 不再 bin/shape/raster。
- 高分辨率滚动/字号变化的文字整形数分别为 5/21，字形 raster 154/236，atlas 上传 37,738/123,351 B（均为运行全过程）；存在大量后续 cache hit，见 `summary-perf.json`。
- 终帧最大通道差 1，所有上述截图超差 0；局部更新/连续路径一度出现退出阶段 Vulkan 错误，不能把 14 组数值通过当成完整 CI 成功。P99 仍有尾部抖动。

## 4. 已批准的前 28 项：逐项状态和验收

状态：**已验证（限定环境/用例）** = 有完整清洁测试或独立通过证据；**部分** = 已有证据、但剩余子项或整个门槛未闭环；**未验证** = 新代码未运行，或尚未实现。以下编号沿用用户批准的任务清单，不重新扩大范围。

| # | 项目 | 当前状态 | 下一步验收 |
|---:|---|---|---|
| 1 | 高负载路径性能瓶颈 | 已验证（R6 baseline） | RGBA32F/UBO 对照原生，1080P 单次动态约 60 FPS；回归最新连续版。 |
| 2 | 路径纹理解码优化 | 已验证 | 原始浮点向量、vertex paint 准备、像素/性能回归。 |
| 3 | Storage Buffer vs 数据纹理 | 部分 | 原生 storage、RGBA32F、6 KiB UBO 同环境已对比；**Flutter 直接 Storage Buffer 并未验证**，公开 render pass 若缺接口则记录边界，不依赖私有 Impeller 强行实现。 |
| 4 | 消除额外 GPU 路径表复制 | 已验证（UBO） | GPU curve/paint copy=0；仍区分 CPU 映射写和 batch metadata；持续更新 clean gate 尚待新版本。 |
| 5 | 连续复杂路径形变 | 部分 | 210 帧实测终帧一致，连续高负载退出失败；复验最新 smooth 轨迹、至少代表性中间帧像素另测且不污染性能。 |
| 6 | 局部路径增量更新 | 部分 | 305 次局部 pack、19,855 cache hit；旧版仍 flatten 全表；新 stable per-path slots/spans 尚未通过构建。验证只有 dirty path 重写、边界和内存上界。 |
| 7 | 路径缓存失效/资源回收/Buffer 复用 | 部分/阻塞 | 原生 mapped pool 退出 allocated=freed；Flutter Vulkan 子对象销毁失败；修复并验证缓存、fence、命令和绑定对象 clean shutdown。 |
| 8 | 渐变、图案填充 | 未验证 | 最新 shader port / `features` fixture（sRGB/Oklab linear gradient、slash、checkerboard）已提交，尚无 shader/runtime 结果；逐项像素对照。 |
| 9 | 复杂路径重叠和多层裁剪 | 部分 | 基础 ContentMask 裁剪已验；最新叠加半透明及相交多级矩形 clip 尚未运行；不能把矩形 mask 当任意 ClipPath/复杂遮罩。 |
| 10 | 分辨率/图元负载矩阵 | 部分 | 静态/单次变化 800×480 与 1080P，18 配对基线通过；补最新连续/局部/features 全矩阵，检查性能尾延迟。 |
| 11 | atlas 初始化 Vulkan RenderPass 错误 | 已验证 | 分开提交 RenderPass + clearBindings + region copy reader fence；基础动态验证通过，新版回归。 |
| 12 | GPUI 文本布局直接消费 | 已验证（样本） | consumer 吃原始 sprites，未再次 shape/raster；完整 Window 文本能力未声称支持。 |
| 13 | 字形位置、尺寸、基线、字间距 | 部分 | 现有样本最终像素一致；继续对 fractional placement、不同字号与基线、字距及实际 batch order 补结构证据。 |
| 14 | 中文排版 | 已验证（样本） | CJK fixture 通过；不等于所有断行/纵排。 |
| 15 | 阿拉伯文与双向文本 | 部分 | Arabic 句子样本通过；补混合 RTL/LTR、数字/标点、双向 run 的明确验收。 |
| 16 | 连字与组合字符 | 部分 | `office ffi affine café` 样本通过；单独断言 glyph/run 等计数或确认实际连字/组合，而非只看字符串存在。 |
| 17 | 字体 fallback | 部分 | 实际 Emoji fallback 样本通过；补缺字、多 fallback 链和字体变化的缓存失效。 |
| 18 | 彩色 Emoji atlas | 已验证（样本） | polychrome sprite 和 Emoji pixels；新版 atlas kind/page 回归。 |
| 19 | 灰度 AA atlas | 已验证 | monochrome sprite + 区域上传 + pixels；新多页回归。 |
| 20 | LCD 子像素 AA | 未验证 | GPUI 原生双源混合；Flutter 公共混合因子无直接双源表达，已提交同一 pass 内两次混合候选，按不重叠 glyph 分组，至少匹配像素、测 draw/成本；不能冒称原生双源或性能对齐。 |
| 21 | Gamma 校正 | 部分 | 白色/默认 gamma 样本通过；彩色文字非黑背景 `text_color` 与 LCD gamma 候选新代码未运行。 |
| 22 | 字形 cache hit | 已验证 | 48 行 changed: 1,141 hit；scroll/zoom 更大 hit 已测，更新/淘汰时检查准确。 |
| 23 | 新字形局部 GPU 上传 | 已验证（单次变化） | 总 17,963 B；新增 2,231 B，未整图集重传；持续 zoom/scroll 逐帧上传账本回归。 |
| 24 | atlas 多页与扩容 | 未验证 | 1024×1024 per page, `multipage` 20 行×40 CJK 44px fixture；实际页数≥2，不允许仅 mono+emoji 两种 atlas 算多页。 |
| 25 | atlas 淘汰、资源回收 | 未验证 | `evict` 0/70/140 帧，真实 AtlasState.remove，空页逻辑 ID 回收，Texture fence 安全，物理 VkImage create/destroy 追踪与 clean shutdown。 |
| 26 | 动态字号及内容变化 | 部分 | 单次内容 baseline 和连续字号数值/终帧通过；最新 atlas 资源版回归；不要强制重新 shape 已命中的 size/text key。 |
| 27 | 长文本滚动及文本布局动画 | 部分 | scroll 210 帧文字位移/裁剪、zoom 已测；补真实换行/reflow 或变化布局的持续动画、代表性中间像素。 |
| 28 | GPUI 与 Flutter 文本性能完整对比 | 部分 | 800/1080P、12/48 行静态/一次变化/scroll/zoom 已测；多页、LCD、淘汰、混合 bidi 与布局测试仍待。 |

不把上述 28 项简化成一个通过率：若受接口限制无法无损实现（如 LCD 双源混合、Storage Buffer 公共入口），要交付实际替代方案、性能/正确性证据、剩余差异和用户决定，不伪造成功。

## 5. Iteration 11 失败及 Iteration 12 候选修复

Run 49210824844 的数字与终帧校验 `R6_ALL_PASSED 10`、`R6_ALL_PASSED 4` 成功；但整个 workflow 没通过：
- 1080P sparse smoke：在 `RESOURCE_READY` / 原生 pool cleanup 后，`VUID-vkDestroyDevice-device-05137` 多个 VkCommandBuffer 尚未销毁。
- 1080P continuous perf：`vkDestroyDescriptorPool: Invalid device [VUID-vkDestroyDescriptorPool-device-parameter]` 导致 abort。
- 其余基础及文本滚动/字号用例真实完成，未将它们的像素结果作废；但整体生命周期门槛不能降级。

当前 commit 19e6811 已提交的候选代码（**未通过实际构建/运行**）：

1. **消除空上传 CommandBuffer**：仅有 texture region copy 时 lazy create/submit；避免每次无上传 UBO revision 创建不提交对象。此为针对日志的修复假设，根因尚需实测证明。
2. **原生 UBO batch metadata pool**：host 生成对齐后的参数并复用 fence-safe mapped ranges；Dart 读 batch range 外部 typed view，避免每帧新建 Dart-owned metadata DeviceBuffer。分别统计 payload、metadata staging/写入、比较 bytes 及零填充。
3. **Stable sparse path slots/spans**：路径局部 pack 按真实 GPUI tile identity 缓存；仅 dirty 路径写其 paint/curve/tile slot，增长时新分配，未用 slack 不绘制；从实际 Scene 顺序构建 spans，UBO 绑定 6KiB 分批。需检查漏绘/顺序/越界、pool 峰值、碎片/增长、draw call 和 memcpy/compare 成本。
4. **平滑连续 shape profile**：真实每帧变形，而非只在第105帧更新一次。
5. **多页字形 atlas**：3 种类型、page ID、局部上传、真 AtlasState.remove + empty-page 回收事件；使用 GPUI `Scene::batches()` 维持 order，不强制 monochrome 后 polychrome。
6. **LCD**：每个无重叠 glyph group 在同一 RenderPass 做 mask 衰减/foreground add 两次绘制，保留绘制顺序；native baseline 使用 dual-source。变换、交叠须保守拆组，不支持的情况显式指出。尚需测 RGB 量化误差和 draw 成本。
7. **高级 path paint**：sRGB/Oklab 渐变、斜纹、checkerboard、透明重叠、矩形 clip 交集，沿用 GPUI Paint/Tile/Curve 数据；未验证任意 clip path。
8. **GPU 物理 atlas 追踪**：匹配 atlas-sized sampled VkImage 的 create/destroy hook；与逻辑 page 账本共同核查，若 hook 未实际命中不能声称物理回收。资源销毁应在 device destruction 前完成，不能依赖忽略 VUID。

## 6. 下一窗口执行顺序、复现与完成条件

### P0 修复与真实验证（按阻塞推进）

- [ ] 修复 §0 的 C++ 类型推导，保持当前功能代码，检查 Rust/C++/Shader/AOT 全部 compile，通过后归档 native-r6-scene / compiled-r6-scene。
- [ ] **先跑失败用例**：continuous 1080P + sparse 1080P（GPUI native / Flutter UBO）；保留 validation 和 consumer fence，确保 210 次 present/submit/callback、0 错误、0 leak、真实退出。不得删除验证层，不得改成截图模拟。
- [ ] 以同一矩阵验证稳定稀疏 slot/span：path_bins=path_packs=305、19,855 cache hit（96×210−305）；相对旧版 30,019,624 B CPU 写入、84,550,608 B concat 及 557,312 B peak 的真实改进/取舍；原生 slot slack、增长、退役、比较开销单独列，不能只报复制下降。UBO `path_table_gpu_upload_bytes=0` 必须保持。
- [ ] 验证 new text `text_color`, `subpixel`, `multipage`, `evict`；若出错先保留第一失败用例，再修译码、顺序、采样、Blend、atlas 同步及页生命周期；不将 LCD 等同灰度 AA。
- [ ] 验证 new path `features` 在 RGBA32F + UBO 两方案，检查 shader varyings/颜色空间及路径排序，逐点对齐。
- [ ] 补齐 §4 中 bidi、长文本换行/reflow、字体变化、关键帧像素/元数据等明确剩余子项；用测试证明真实行为与计数。必要时基于原生 Scene 替代实现，不为通过率牺牲健壮性。
- [ ] 同样 Runner、同一 fixture 完整 regression matrix，smoke+perf 均成功；逐条更新 1–28 状态、结果和证据。必要时升级测试工具加快独立失败复现，但不扩充架构。

### 最短可靠复现

Lab 当前 [workflow](https://github.com/tims-SP/github-actions-lab/blob/19e6811b85a2b7532177761d96932864ad1295ab/.github/workflows/impeller-scene-r6.yml) 在工作分支相关文件 push 时触发；权威 [matrix.tsv](https://github.com/tims-SP/github-actions-lab/blob/19e6811b85a2b7532177761d96932864ad1295ab/experiments/impeller-scene-r6/matrix.tsv) 列出 21 个场景（总 25 组 paired 比较：每组 1 个原生对照，path 部分含 2 个 Flutter 候选；以实际 TSV 重新计算为准）。Smoke 和 perf 环境分别执行。实验源码在 `experiments/impeller-scene-r6/`：

| 文件 | 职责 |
|---|---|
| `producer.rs` | 真实 GPUI path/text/AtlasState、Scene batches、packing/slot/metadata 与计数 |
| `gpui_native.rs` | GPUI WGPU 实际 X11 窗口原生对照（非 mock/headless） |
| `resource_host.inc`, `make_host.py` | 复用 Vulkan Embedder Host、映射资源池、fence、UBO 及 physical atlas 追踪 |
| `main.dart` | Flutter GPU AOT 直接消费原始 Buffer / texel copy / page/batch / swapchain |
| `path.vert/.frag`, `ubo.vert/.frag` | 与 GPUI winding/coverage 和 paint 语义对齐的 shader |
| `mono.vert/.frag`, `poly.vert/.frag`, `subpixel_mask.frag`, `subpixel_color.frag` | 三种字形绘制 |
| `instrument.py` | 固定 GPUI pin 的实验观测 patch，不是 Cavetto 产品功能 |
| `run_case.sh`, `verify.c`, `analyze.py`, `matrix.tsv` | 真窗口呈现、终帧捕获、严格像素/计数/完成/同步关卡、场景矩阵 |

已具备编译产物时，在 workflow 创建的等效隔离 runtime（Xvfb，working directory 为 Lab checkout，native host/Flutter bundle 和 evidence/build-mode.txt 准备好）中按下述方式集中复现：

```bash
export VK_INSTANCE_LAYERS=VK_LAYER_KHRONOS_validation
export VK_LAYER_ENABLES=VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT
bash experiments/impeller-scene-r6/run_case.sh vulkan gpui_native 1920 1080 96 smoke path sparse 1
bash experiments/impeller-scene-r6/run_case.sh vulkan flutter_ubo 1920 1080 96 smoke path sparse 1
# 对 matrix.tsv 中选择的新增场景使用同样的 case 流程。
# 完整矩阵 artifacts 齐备后：
python3 experiments/impeller-scene-r6/analyze.py evidence full
```

按 [Development Workflows](DEVELOPMENT_WORKFLOWS.md) 与 [SSH debug guide](SSH_DEBUG_GUIDE.md) 选择最短可靠反馈环：如果完整 CI 试错耗时过长，优先用可用的 Actions runner SSH/Tailscale 在线复用环境诊断（需具备已配置授权及实际可用入口）；否则复用有效编译 artifacts，精确重编修改部分，最终仍跑干净完整 CI。不要用重复整套构建代替故障定位。

### 完成标准

1. 每个原生/Flutter真实呈现用例提交、消费与 callback 210/210；validation 无错误、资源安全释放、wind/atlas 计数真实。shutdown 的任何 VUID/对象泄漏是失败，即使 screenshot/summary 数值通过。
2. 终帧 RGB 基线容差 3（已有 max1）；新增效果、动态中间帧与实际 order/caching 以明确样本验证；不得放宽容差或跳过异常。采集与计时分离。
3. 记录每项 compute 次数、cache hit、回退/unsupported、CPU producer 拼接/rebase/compare/copy/padding、原生 allocation/reuse/retire、metadata upload、GPU copy regions/payload、render pass、draw count、真实 FPS/P99/近似掉帧、RSS；分辨 CPU staging、映射 writes、GPU 内部传输与物理显存/总线指标。
4. 在相同 Runner/相同 workload 对照实际性能；先守住基线 60Hz 及可接受尾延迟，再讨论高负载。若兼容实现更昂贵、固定能力限制或平台缺失，明确报告，不将胜出 FPS 当作高刷新率实体 GPU 上普适结论。
5. 前 28 项闭环或由用户明确接受不可消除的差异前，**不进入 R6.4**。仅新的证据表明有产品收益时进入后续阶段。

## 7. 前 28 项之后的候选验收范围（原编号保留，尚未授权直接实现）

| 阶段 | 待验证项 |
|---|---|
| R6.4（29–38）GPU 资源复用 | 29 已有 GPU Texture 直接共享；30 glyph atlas Texture 直接共享；31 图片纹理/缓存共享；32 GPU Buffer 持久复用；33 Buffer 局部更新；34 生命周期同步；35 引用计数回收；36 动态传输；37 CPU 写/GPU upload/GPU 内部 copy 分账；38 device lost/resource recovery。32–37 已有 R6.2 局部证据，不代表完整泛化。 |
| R6.5（39–52）高级图形功能 | 39 2D matrix；40 3D/透视；41 多级 ClipPath；42 Alpha Mask；43 Gradient Mask；44 内容 blur；45 backdrop blur；46 blend modes；47 color matrix；48 阴影/发光；49 多层透明合成；50 自定义 Shader；51 Render Target/中间纹理复用；52 多效果组合 Pass 和性能。均需在最终 GPU 直通路线重新验证，不能仅引用旧 R4。 |
| R6.6（53–63）综合动画 | 53 持续布局动画；54 路径变形；55 Hero；56 交互驱动；57 大列表；58 文本图片混合滚动；59 blur/mask 动画；60 粒子/图元；61 多窗口/Surface；62 60/90/120Hz；63 长时间运行、泄漏、稳定性。 |
| R7（64–71）硬件平台 | 64 Linux 实体 GPU；65 Windows GPU；66 Android Vulkan；67 macOS Metal；68 iOS Metal；69 Web 对应路径与边界；70 GPU 厂商兼容；71 GPU 时间、显存、功耗。不能以 llvmpipe 数值代替。 |
| R8（72–81）LVGL/三后端收束 | 72 复杂路径数据；73 文本布局/字体结果；74 glyph atlas；75 硬件加速接入口；76 高级图形；77 动画；78 局部刷新增量；79 MCU 实机；80 GPUI/Flutter/LVGL 功能与性能矩阵；81 计算与绘制职责收束。另有 CPUI/Dear ImGui 候选调研，可单独评估，不纳入当前 28 项强行开发。 |

## 8. 可直接交给新会话的执行提示

读取本文件、Cavetto AGENTS.md / UI_BACKEND_ARCHITECTURE.md、GitHub Actions Lab 现有分支最新 commit 和 run。继续 R6.2/R6.3 前 28 项：先修复 19e6811 C++ `auto` 编译错误，独立复验连续/稀疏 UBO 销毁错误，验证新 stable path spans、lazy commands、native batch metadata、multi-page/evict/LCD 及 path gradient/pattern/overlap/clip。以实际 GPU 绘制与原生 GPUI 对比，同环境记录重复计算、缓存命中、CPU 写/比较/复制、GPU upload/copy、FPS、P99、掉帧、RSS 和资源生命周期。必须实际运行、出现异常就修复重新验证；不要为通过率降低健壮性，不要提前抽离 GPUI、研究 Standalone Impeller 或改成 Skia。完成 1–28 全部验收后再向我汇报剩余候选阶段。将后续运行结果、commit、artifact 和问题状态同步回本交接 PR，方便跨会话继续。
