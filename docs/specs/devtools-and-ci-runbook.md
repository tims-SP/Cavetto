# DevTools、CI 调试与验收操作手册

> **Status:** 现行工程导航与验收规则（合并原 `DEVELOPMENT_WORKFLOWS`、`ITERATIVE_TESTING_AND_DEBUGGING`、`GUI_TESTING_DEBUGGING_ITERATION_PLAN`、`DEVTOOLS_IMPLEMENTATION_PLAN`、`SSH_DEBUG_GUIDE`、`ACCEPTANCE`）。具体功能状态以 [`catalog.json`](../product/catalog.json) 为准，不以本手册覆盖源码。

## 系统位置与跨域耦合

- **分层归属**：`cavetto-dev-cli`（L5 CLI 入口）、`tools/`（构建/矩阵/打包/采集/SSH 与 E2E 脚本）、`.github/workflows/`（六端与性能 CI 门禁）。
- **必须联检的邻居**：
  - 改目标构建、打包或门禁口径 → 必须联检 [`tools/matrix_spec.json`](../../tools/matrix_spec.json) 与对应 `.github/workflows/*.yml`。
  - 改 `cavetto-dev` CLI 行为 → 必须联检 [DevTools 控制面](dev-runtime-control-plane.md)（所有操作走共享 [`CavettoRuntime`](../../crates/cavetto-runtime/src/lib.rs::CavettoRuntime::new)，不在 CLI 单独保留状态）。
- **核心代码符号**：[`Cli`](../../crates/cavetto-dev-cli/src/main.rs::Cli)、[`Cmd`](../../crates/cavetto-dev-cli/src/main.rs::Cmd)、[`collect_standard_baseline.py`](../../tools/collect_standard_baseline.py::main)、[`collect_perf_baseline.py`](../../tools/collect_perf_baseline.py::main)、[`verify_package.py`](../../tools/verify_package.py::main)。

---

## 0. 开发流程与验证批次

**现行默认：批量实现、风险驱动验证、集中调试与独立验收。** 目标是最短时间交付正确、可运行、可维护的真实功能，而非增加测试次数、代码行数或局部通过记录。适用于人和 Agent 的日常开发；它调整实施、反馈和验收的时机，不修改 [根指南](../../AGENTS.md#新增代码与历史偏差) 的架构硬约束、可信基线检查、独立复核或 §2 的六端验收口径。

### 0.1 工作批次及阶段

任务拆分、代码实现、测试、Commit 和发行粒度相互独立。按功能内聚性、依赖和不确定性决定批次，不规定行数、时长、任务数或必须提交的中间产物。已有设计、接口和验收契约足够时直接复用，不重复规划。下面是较大变更的默认顺序，不是所有小修复的强制流水线；允许根据新证据回退或合并阶段。

| 阶段 | 执行方式 | 进入后续工作的条件 |
|---|---|---|
| 目标与边界 | 核对当前 BASE、需求、复用路径、所属边界、影响范围和必须保留的行为；先明确最终验收标准，不强制预写所有测试 | 工作范围、现行契约和验收依据明确；完成根指南要求的开工检查 |
| 关键风险验证 | 仅分析或实验可能推翻设计的技术、接口、性能、平台和数据安全约束；使用最小真实证据，选型明确后停止 | 关键假设已有足够依据；剩余风险可在实施中解决 |
| 批量实现 | 连续实现完整业务能力或子系统，按实际需要执行低成本检查及语义审查；可按可读变更提交，不等同于全面验收 | 实现批次具有完整语义；无未经授权的替代契约或假功能 |
| 集中构建与集成 | 按影响选择构建目标，汇总诊断，按共因、依赖和责任模块批量修复；修复后按范围重跑 | 当前目标能够构建、链接、启动并进入待验证的真实功能路径 |
| Debug 与功能验证 | 优先用现有 CLI、Test SDK、观测、回放和测试；从冒烟及根因定位到契约、数据、集成、E2E、视觉、性能和异常场景，按影响选择 | 本次实际行为、失败/恢复路径及共享使用方有足够证据；未验证项明确 |
| 集中清理 | 从完整 diff 查重复实现、临时接口、占位、无用测试、越层和不必要的抽象；只清理与本次目标有因果关系的问题 | 仅保留真实需要的实现与验证资产；受影响行为重新验证 |
| 合入与发行 | 按根指南执行同 SHA 架构检查、独立复核、相应平台真实 Host 验收、回归及干净 CI；如涉及发行另做产物与用户流程验收 | 所有适用硬门禁和验收条件满足，证据绑定候选版本；合入不等于发行 |

实施期可接受明确标记的未完成中间状态（包括暂未构建、链接或运行），仅限隔离开发批次；不得把这种状态标为交付、以占位/掩盖错误的方式获得绿灯、弱化现有回归断言或合入不完整实现。保持发布和受信共享基线可用，不能以本流程豁免安全、权限、数据完整性和依赖边界。

### 0.2 按成本与风险调度反馈

- **开发内快速检查**：类型、语法、静态检查和有判别力的局部测试，按需持续执行；关键易错契约、算法和已知 Bug 可采用测试先行。Debug-First 是测试可调试性要求，不要求每次编写生产代码前先编写测试。
- **工作批次验证**：内聚功能成形后集中运行相关编译、契约和单元测试；多个改动可共享一次昂贵构建。受影响范围需有依据，不能因为采样通过或 Linux 先行就宣称全平台通过。
- **真实集成验证**：使用真实宿主与共享控制面验证跨模块业务路径、状态、输入、渲染、数据和失败恢复；用必要的原生端、Web 或真实设备证据验证实际边界。
- **正式合入/发行验证**：执行根指南和 §2 的全部适用门禁。快速、抽样、Mock、Fixture、预览、局部回放和预计算结果不替代完整验收；签名、包和平台要求按现行契约及发行目标核对。

不默认对每个小函数、文件、子任务运行完整 CI 或重写测试。遇到重复失败时，先保留首败现场，再按诊断根因聚类，修复共同实现或共同规则，批量重验证；构建与测试的昂贵操作按实际资源协调，避免多个执行席位对相同候选重复启动全量操作。不同变更、环境或不稳定失败不能凭旧结果直接跳过必要验证。

测试优先复用现有资产；临时探针、观测和 Debug 记录不自动转为永久测试。需稳定验证公共契约、真实跨模块交互、重要回归或补实质验收缺口时，才新增可维护的长期测试。所有测试的首败、证据与回放仍按 [Evidence 与测试](evidence-replay-and-testing.md) §3 执行。

### 0.3 不同任务及多席位协作

| 任务 | 默认策略 |
|---|---|
| 已知 Bug、明确局部改动 | 复现、修复、相关回归，避免人为扩大流程 |
| 新业务功能、完整子系统 | 按内聚业务能力批量实现，待完整路径成形集中验证 |
| 迁移、兼容性、较大重构 | 固定已知行为参照与公共契约，关键规则先小范围试验，批量实施并用已有真实测试或差分验证 |
| 不确定技术路线、底层架构/性能 | 先验证会影响整体方案的高风险假设，再实施；必要时按风险缩小反馈批次 |
| 平台适配、UI | 保持共享语义，按实际平台成本与风险组织构建、实时观测和真实运行验收 |

主控负责范围、BASE、依赖、公共契约、合入判断和证据；实施席位负责内聚任务的真实实现。需要时分离规划、实现、复核、构建/测试和修复职责，不要求为每种职责创建单独 Agent，也不把每个微任务当作独立完整验收流程。多个席位共享同一真值来源与契约，避免重复工作或临时兼容层；独立复核与正式合入仍按根指南执行。

### 0.4 复用统一工具与评价结果

优先由已有 `cavetto-dev`、Test SDK、Runtime、Evidence Store、构建/CI 工具承载必要的诊断、批量验证与证据采集。CLI 用于共享运行时控制与观测；语言原生编译器和测试工具仍直接使用，不额外建立平行运行时、测试框架或无必要的 CLI 包装。性能或调试扩展按所属契约评审，不能把研究候选当作已实现功能。

以实际功能与独立验收、架构一致性、保留的有效实现、必要的返工及总耗时/Token 评估开发效率，而非以代码行数、测试数量或小步提交数量代表进度。出现实际反证时调整批次与策略；达到本次验收即停止。

设计参考（非额外约束）：[Bun Rust 重写](https://bun.com/blog/bun-in-rust) 的批量实现与集中修复、[Spotify Honk](https://engineering.atspotify.com/2025/12/feedback-loops-background-coding-agents-part-3) 的独立验证器、[Shopify Helix](https://shopify.engineering/helix) 的低成本行为验证、[Cursor](https://cursor.com/blog/agent-swarm-model-economics) 的职责划分。本流程为经项目授权采用的默认实践，尚无 Cavetto 同任务 A/B 实测证明其最优；不以这些参考案例豁免现行验证与质量要求。

---

## 1. 最短可靠反馈回路（按问题找工具）

| 问题场景 | 最短路径 |
|---|---|
| 平台特定失败、本地无目标 OS、CI 反复试错慢 | 使用 [`.github/workflows/ssh-debug.yml`](../../.github/workflows/ssh-debug.yml)（一次性 Tailscale authkey + 公钥 `sshd`）在真实 runner 上增量诊断；**最终仍须干净 CI 独立验收** |
| UI 元素、布局、命中、事件或状态异常 | `cavetto-dev targets` → `acquire` → `observe` / `query` / `act` / `capture`；从能区分根因的最小观测开始，保留首败现场 |
| 需实时改 JS、查看/修改状态、Mock/故障注入或热更新 | 使用 [DevTools 控制面](dev-runtime-control-plane.md)：`dev eval`、`app update-validate` → `app update-reload`、Provider/Fixture/Mock（记录干预来源） |
| 长测试卡死或偶发失败 | 遵循 [Evidence、回放与测试](evidence-replay-and-testing.md)：锁定首次失败步骤、保留 Trace/Recording，缩小复现后再晋升为仓库回归测试 |
| 视觉截图、几何或动画比对 | 使用真帧采集与虚拟时钟固定采样（[`FTR-TST-009`](../product/features/FTR-TST-009-visual-regression-testing.md)），不自动覆盖基线 |

**改善工具环境**：遇到缓慢、重复或盲目流程时先查根因；若对 `cavetto-dev*` / `tools/` 改动小且边界清楚则当场改进并验证，属范围外体验摩擦或新功能需求则按 [AGENTS.md](../../AGENTS.md#完成标准) 查重后建 `[DevTools]` Issue。

---

## 2. 六端验收门禁（G1–G5）

每道门禁互相独立，前一道通过**不能推断**后一道通过：

| 门禁 | 校验内容 | 不可越过的红线 |
|---|---|---|
| **G1** 跨架构构建 | 按 [`matrix_spec.json`](../../tools/matrix_spec.json) 目标与 profile 同 SHA 构建 | 不把仅编译通过当运行成功 |
| **G2** 产物与二进制校验 | [`verify_package.py`](../../tools/verify_package.py) 校验架构、签名与 [SpiderMonkey](runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) 打包完整性 | 打包成功不代表运行/渲染成功 |
| **G3** 运行时集成 | 真实 SpiderMonkey Native/WASI-Worker 运行 `JS Bundle` → [Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene) → [Rune](rune-backend.md) | Benchmark 渲染或直接回调不代表真实 Host GUI 输入 |
| **G4** 分层性能与压测 | 记录 T0–T3 阶段统计、`outliers_gt_50ms`、timed vs immediate burst | **非真实物理显示硬件测量时，`t4_gpu_present_latency_ms` 必须严格为 `null`** |
| **G5** 同 SHA 与后端一致性 | [`collect_standard_baseline.py`](../../tools/collect_standard_baseline.py) 与 [`collect_perf_baseline.py`](../../tools/collect_perf_baseline.py) 校验 | 诚实报告缺失格与不支持目标（如 Windows ARM64 / Android armeabi-v7a） |

### Rune 独立性能包

[性能工作流](../../.github/workflows/cavetto-performance-suite.yml) 为每个平台构建一个独立 Solid Release 包。Linux 在 Xvfb 运行原生窗口，Web 在 Chrome 的原生 JS 引擎中运行同一份工作负载并通过 WASM 调用 Rune。后者只覆盖浏览器渲染。Web Preview 的 SpiderMonkey WASI Worker、调试链路和真实输入由 G3 另验。Android 使用 AVD，iOS 使用模拟器，设备安装包需另做真机验证。

在已安装 Rust、Node.js、仓库锁定的 wasm-bindgen、Chrome、Xvfb、ImageMagick 和 Pillow 的 Linux 环境中启动两项测试。每轮使用空的结果目录，运行中保持源码、版本和构建环境不变。

```sh
npm ci --no-audit --no-fund
python3 tools/bench/run-desktop-bench.py --profile bench-release --out-dir results/rune-perf
python3 tools/bench/run-web-bench.py --out-dir results/rune-perf
python3 tools/collect_perf_baseline.py results/rune-perf --expected-platforms linux,web \
  --out-json results/rune-comparison.json --out-md results/rune-comparison.md
```

- [测量校验](../../tools/bench/benchmark_evidence.py) 要求包实际执行的 JS 字节摘要匹配、同轮提交与运行编号一致、绘制与测量步骤匹配。每项预热 2 次，再测 12、15 或 20 次。另执行 120 次连续变更，等待最终修订绘制，记录总时间与丢失步数。Web 内存只记录 WASM 线性内存，不能与原生 RSS 等同。
- [汇总器](../../tools/collect_perf_baseline.py) 输出 `cavetto-perf-baseline/v2`，默认参考文件为 `benchmarks/results/rune-perf-baseline-v2.json`。没有独立参考时仍写出报告，比较状态为 `unverified` 并退出 2。已有参考时要求架构、包 ABI 和执行环境匹配。比较范围以实测平台为限。证据无效或超过硬阈值均返回失败。
- 只有六端齐全才可用 `python3 tools/collect_perf_baseline.py --from-gh-run RUN_ID --write-baseline` 建立候选参考。首次写入本身只标记未比较，须用独立运行重新验证。保留已有参考，变更基线时通过 `--baseline` 显式指定新路径。
- 历史截图、报告、提交与 PR 对照表保留原版本。旧格式工具和重放应在独立检出对应提交后运行，历史结果不计入 Rune 验收。

### 运行时会话与移动端证据

- 桌面及 Web 的 [Foundation](../../apps/foundation/app.tsx)、[UI Kit](../../apps/uikit-showcase/App.tsx) 验收用 `--ready-file` 选择会话。CLI 从当前用户的私有目录读取匹配凭据。需要直连的 Node 测试为每次启动生成独立凭据，以子进程环境变量传给对应 Host、CLI 和 Test SDK。禁止把令牌写进命令行、截图、日志或报告。CLI 与 SDK 连续控制同一测试时使用同一主体，接管后重新申请租约。
- 本地 Android 构建先用 `python3 -B tools/e2e/run-android-e2e.py --preflight-only --package-abis arm64-v8a,x86_64` 检查两个 ABI。预检只检查已配置的工具和依赖，失败时报告首个缺项，不生成报告、JS、JNI 库或 APK，也不安装 SDK 或接受许可。实际构建使用同一预检。Gradle 必须生成或更新预期 APK 才能报告 `BUILT`。已有 APK 可用 `--build-only --apk` 和适用的 `--release-apk` 验证所选 ABI，输出 `ABI_VERIFIED`，跳过本地构建工具检查。ABI 校验不覆盖生产签名或设备启动。
- [Android 标准套件](../../tools/e2e/run-android-e2e.py) 在全新 AVD 上执行 `python3 tools/e2e/run-android-e2e.py --all --abi x86_64 --profile release`。预构建时同时传 `--apk` 指向 Gradle debug 包、`--release-apk` 指向 Gradle release 包。脚本核对指定 ABI 的 Rust 动态库摘要相同。已有 Cavetto 安装时停止，测试完成后只移除本次安装。
- `os_smoke.release_smoke` 记录不可调试 APK 的启动、前台窗口、Rune 绘制、截图和拒绝 `run-as` 的结果。触摸、场景变化和 TS 套件使用 Gradle debug 包，`adb run-as` 只读取其当前进程的应用私有会话。两类结果都来自模拟器。该 release 变体仍使用调试签名，生产签名、真机交互和商店交付需单独验收。

---

### 同一 UI Kit 的原生和浏览器输入

在 Linux 安装下节的 X11 测试依赖和 Chromium，按[目标工作流](../../.github/workflows/cavetto-core-target.yml)生成桌面 Host、CLI、Web Bridge、Rune Web 和 SpiderMonkey WASI 资源。两个进程都加载同一个 `dist/uikit-showcase.debug.js`。分别写入不同目录，保留失败时的截图。

完整套件与重挂载验收都依赖 Python 断言。请关闭 `-O`、`-OO` 和 `PYTHONOPTIMIZE`。断言被禁用时，脚本会在启动宿主前退出，不生成通过报告。

```sh
python3 tools/e2e/run-uikit-cli-suite.py --native-host target/debug/cavetto-dev-host \
  --native-height 700 --expect-engine spidermonkey \
  --screenshots-dir target/reports/linux/uikit-cli-screenshots --out target/reports/linux/uikit-cli-e2e-report.json
python3 tools/e2e/run-uikit-cli-suite.py --bridge-bin target/debug/cavetto-web-bridge \
  --expect-engine spidermonkey \
  --screenshots-dir target/reports/web/uikit-cli-screenshots --out target/reports/web/uikit-cli-e2e-report.json
```

[输入套件](../../tools/e2e/run-uikit-cli-suite.py)保留 62 次 CLI 操作和按视口需要执行的滚动。在两个隔离的 X11 桌面中，[锚点复查](../../tools/e2e/uikit_anchors.py)另外发送 10 次主键点击和 2 次 Esc。先点开 Tooltip 和 Popover，分别重按触发器、点右边缘外 2 个逻辑像素、按 Esc，逐次确认新的已绘制修订和浮层移除。原生坐标相对客户区，浏览器坐标包含窗口装饰和预览栏的实际偏移。

完整套件的 `cavetto-uikit-cli-acceptance/v4` 在启动前和重载后核对应用包 SHA-256，并将同一摘要写入输入日志和最终报告。进入集合面板后分别展开 Select 和 Combobox，选择第二项并等待菜单卸载。每个控件保留初始、展开和选定三幅截图。核对辅助名称、操作命中点、菜单消失的修订，以及菜单选项和触发器范围内的像素变化。

输入保留当时的帧号与阶段回执。若布局与绘制仍为 `pending`，只查询 `render stats`，将同代次且覆盖该次修订的新帧另记为 `paint`。不重发输入，不覆盖原始帧号。日历根据界面当前日期选中当月 8 日，已选中时改选 7 日，再验证次月 9 日。

[离线校验](../../tools/verify_core_targets.py)逐项核对动作、修订、帧号和截图会话，并检查共享转场输入是否落在前后两次绘制记录之间。读取 `anchored-press.json` 后，重算开关前后四幅 PNG 的摘要与文字位置，拒绝未关闭、贴边、锚点重叠或复用旧修订的证据。含有独立物理按压记录的 Linux 和 Web 证据各有 18 幅截图。其他桌面核对 14 幅截图和相同的 CLI 序列。历史 v2、v3 记录可用 `check_uikit(..., legacy=True)` 单独复核，当前联合验收只接收 v4。

### Linux 便携包中断恢复

用两个不同版本的 Release 便携包分别演练首次安装和升级。观察到目标文件已写入部分字节后终止安装进程，重试后通过 GIO 启动，记录实际运行的 ELF 摘要。把公共入口指回旧版本后，确认 `--status` 和 `--repair` 都拒绝该错配，且入口内容保持原样。恢复托管入口后，再核对回退读回、卸载、重装和用户文件保留。

见[两轮安装记录与包摘要](../evidence/rune-linux-2026-12-28/portable-upgrade/release.json)和[第二轮操作与截图](../evidence/rune-linux-2026-12-28/portable-upgrade/summary.json)。这些记录覆盖用户目录下的进程中断，整机掉电后的文件系统持久性仍需单独验证。

### 正式安装后的文件保存与恢复

复查[便携包的保存记录](../evidence/rune-linux-2026-12-28/save/README.md)时，区分任务历史和文件当前状态。先取消等待写入的任务，释放锁后重启并核对输出目录。再用同一来源保存，在应用退出后将副本等长改写、恢复、移出，每次重启都要独立核对文件内容和 Files 状态。同名文件即使内容相同也应报告冲突，不能根据已传输的字节数推断保存成功。

窗口异常退出另看[安装包记录中的 Wayland 启动序列](../evidence/rune-linux-2026-12-28/portable-upgrade/release.json)。核对断开诊断、退出状态与再次打开后的文章摘要。[回执配色对照](../evidence/rune-web-2026-12-28/receipt-theme/README.md)来自 Chromium 的本地组合站点，桌面包须在重建后另验。

### 静态 Web 停服重启与 Preview 启动

按 [Web 构建说明](../../README.md)准备工具链和全新的站点目录。安装 Playwright 与对应浏览器后，在仓库根目录运行以下命令。输出目录必须尚未创建。

```sh
python3 tools/package_web.py --out target/web-site
for engine in chromium firefox webkit
do
  python3 tools/e2e/run-web-product.py --site target/web-site \
    --browser "$engine" --out "target/reports/web-site-$engine"
done
```

验收先验证隔离头缺失时不会启动应用，再通过真实画布从 Reader 保存文章。关闭进程和静态服务器，仅复用浏览器配置。重启后核对文件读回、同名冲突及错误记录。Chromium、Firefox 同时启用模拟断网。Linux WPE WebKit 的模拟断网会在 Service Worker 处理导航前报错，因此 WebKit 改为连接原端口确认拒绝，再要求每个 HTTP 响应来自 Service Worker，不能有失败请求。

[独立站点的五组结果](../evidence/rune-web-2026-12-28/offline/report.json)中，`actions` 按在线和停服后的操作列出预期目标，`frames` 中的每对数字依次为场景修订与帧号。打包前的 WebKit 试验中，首页已由缓存提供，Worker 导入的模块仍然失败。现在先把四个 Worker 入口及其 JavaScript 依赖打包，再计算离线资源摘要。构建时出现的 53 条重复键警告来自生成的绑定，核对过每个同名键指向同一模块。

报告的 `injectedStopOnStagedSite` 单独记录 Chromium 受控故障。测试页面在宿主首次绘制成功后、启动回调完成前派发一次 `runepanic`。[原画面](../evidence/rune-web-2026-12-28/offline/before-stop.png)隐藏了错误和重试入口。修复后[显示错误](../evidence/rune-web-2026-12-28/offline/after-stop.png)，点击重试后[恢复工作区](../evidence/rune-web-2026-12-28/offline/reloaded.png)。这是组合站点的时序对照，未计入五组停服验收。

[Web Preview 的启动与目标切换](../evidence/rune-web-2026-12-28/startup/report.json)分别记录 Chromium 的三组冷暖启动和 WPE WebKit 的两个缩放比例。启动对照从空目录传入外部 UI Kit 调试包，`cliMs` 为命令往返时间。1200 毫秒的绘制期限只检查单次输入，不用于判断整个页面启动时间。目标切换覆盖初始、切换、热重载和返回四个状态。

### Linux Desktop 与 Web Preview 联合验收

在同一轮 Core 工作流中，Linux、安装版 Linux Desktop 和 Web 三个作业均成功后，`rune-pair` 从该轮取得 Linux 和 Web 两份 Core 归档。下载原始 ZIP 并按 Actions 归档摘要核对后，可在本地复查。

```bash
sha=$(git rev-parse HEAD)
python3 tools/verify_core_targets.py --pair --revision "$sha" "core-linux-$sha.zip" "core-web-$sha.zip"
```

联合校验要求两份归档匹配同一提交，核对 Foundation 的 SpiderMonkey 版本、首次安装、故障试装与修复更新的打包输入，以及 UI Kit 重挂载的包摘要与轮次。两端的完整套件和重挂载必须使用同一份 UI Kit 调试包。每次测试独立创建发布密钥，打包输入取签名前的源码与清单摘要。单端检查只覆盖该端。安装版桌面仍须单独核对安装与使用记录，Web Preview 的结果不能计入正式 Web。

### 同一进程中的卸载、重挂与重载

用上述构建分别启动下列[重复挂载验收](../../tools/e2e/uikit_remount.py)。每次运行使用新的输出目录，保留首次失败的输入回执、已完成轮次与原图。CI 将两个平台分别放入各自归档的 `remount/`，同时保留上面的完整套件。

```sh
RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null python3 tools/e2e/run-uikit-cli-suite.py \
  --cli-bin target/debug/cavetto-dev --native-host target/debug/cavetto-dev-host --native-height 800 \
  --remount-cycles 3 --screenshots-dir target/reports/linux/remount/screens --out target/reports/linux/remount/report.json
python3 tools/e2e/run-uikit-cli-suite.py --cli-bin target/debug/cavetto-dev \
  --bridge-bin target/debug/cavetto-web-bridge --remount-cycles 3 \
  --screenshots-dir target/reports/web/remount/screens --out target/reports/web/remount/report.json
```

每轮用 CLI 切换 [Motion](../../crates/cavetto-motion/src/domain.rs::PresentationProxy) 面板与动画宽度，用 X11 点击共享元素入口。确定性时钟推进 60 ms 并确认 Rune 实际绘制了一个代理后，切换到 Overlays，要求旧组、轨道、代理和节点归属全部释放。点击打开弹窗，交替按关闭按钮或 Esc。每轮核对旧按钮的两次请求都明确返回 `NODE_NOT_FOUND`，校验六个已绘制修订、三张原图和权限状态。三轮后在同一连接中执行 `app reload`，检查 `gen-2` 无旧会话和代理。

运行脚本和[归档校验器](../../tools/verify_remount.py)要求三帧绘制计数在各轮内和相邻轮次间严格递增。切换到 Motion 和改变宽度的输入帧不得晚于过渡前的采样，切换到 Overlays 的输入帧须在代理绘制和退出采样之间。输入仍待绘制时可返回前一帧。同一代次内，动画框与弹窗每次挂载都要有新的 Scene 节点。按代理的实际边界读取过渡截图，至少 85% 的像素应匹配[示例](../../apps/uikit-showcase/App.tsx)中源元素的深色主题填充，每个 RGB 通道允许相差 3，留出圆角和文字区域。旧版 Web 代理错位的原图用作失败样本。

归档还核对所有截图属于同一运行时会话且采集操作各自独立，重算弹窗区域的改变像素。同时提交 Linux 与 Web 归档时还会比较应用包 SHA-256 和完成轮数。独立展示包可能只返回 Scene 节点 ID 和缺失组件映射的原因，SDK 项目源码定位仍需单独验收。每轮记录的进程树 RSS 包括子进程，浏览器和原生的内存读数不可直接比较，三轮采样不能证明长期使用无泄漏。

长时间重挂载测试从首次输入到最后重载只使用一次控制租约。按每轮 30 秒另加 120 秒准备和收尾，超过默认 600 秒时显式请求时长，上限为 CLI 支持的 3600 秒。如果租约过期，保留首次失败，使用新目录重新运行。权限错误不能作为旧节点已被移除的证据。

### Linux 合成效果和真实输入

准备 Node、Rust、Python 3、Pillow、Xvfb、xauth、xfwm4、xprop、xdotool、ImageMagick、D-Bus 和 gdbus。GPU 组合还需 Vulkan 驱动，可使用 Mesa Lavapipe。先构建同一份源码，再让两个独立的 X11 桌面分别运行它。保留两份结果。

```sh
npm ci
node tools/build.mjs --all --profile=debug
cargo build --locked -p cavetto-dev-host --bin cavetto-dev-host
cargo build --locked -p cavetto-dev-cli
python3 tools/e2e/run-xvfb-e2e.py --framework uikit --uikit-renderer cpu \
  --bundle dist/uikit-showcase.debug.js --steps 20 --out-dir target/reports/effects-cpu
python3 tools/e2e/run-xvfb-e2e.py --framework uikit --uikit-renderer gpu \
  --bundle dist/uikit-showcase.debug.js --steps 20 --out-dir target/reports/effects-gpu
```

CPU 组合限定 Rune 软件绘制，并隔离 Vulkan 驱动。GPU 组合要求 Vulkan，使用 Lavapipe 时仍需单独验收物理显卡。两组都检查实际绘制后端、旋转命中与原位置未命中、内容及背景模糊、分组透明度和双向滚动。[标准套件](../../tests/ts/run-runtime-suite.ts) 在重载后另行验证每次点击的事件序号、提交版本及独立画面。确认帧缺失、动作结果未知或超时都要保留原始失败记录，在新会话重测。禁止重发可能已经执行的点击。

Linux 的 `--uikit-renderer cpu` 和 Web 绘制验收的默认 CPU 路径还会在同一窗口关闭、重开内容模糊，再交换左右底色，连续做两遍。每步要求代次不变、修订和绘制帧前进，核对滤镜计数及 1 倍像素。关闭时与清晰参照比较，开启时与首次模糊比较，底色交换后镜像取样。清晰参照、背板和透明组须保持原样。`blur_cycle` 记录每步截图名、摘要、绘制统计和接缝对比度。旧报告不含这项证据。

### Linux 开发套件和 Web Preview

[开发工具打包器](../../tools/package_core.py)将已构建的三份 Linux 工具、Web Preview 和当前检出的 SDK 组成一个本地开发包。先按[浏览器开发指南](../../README.md#browser-development)准备依赖并运行一次 `npm run dev:core:web`，正常退出，保留同次构建的 `pkg`、媒体缓存和 Cargo 目标目录。再在同一检出目录执行以下命令。输出目录需为空。

```sh
cargo build --locked -p cavetto-dev-host -p cavetto-dev-cli \
  --bin cavetto-dev-host --bin cavetto-dev --bin cavetto-web-bridge
python3 tools/package_core.py linux --dev-kit --out target/linux-kit
cd target/linux-kit
sha256sum -c SHA256SUMS
tar -xzf "Cavetto-DevKit-linux-$(uname -m).tar.gz"
cd cavetto-dev
sha256sum -c SHA256SUMS
export CAVETTO_DEV_HOME="$PWD"
export SDK_TARBALL="$PWD/cavetto-sdk-0.1.0.tgz"
```

在另一目录按套件内的 [README.md](../../packages/cavetto-sdk/README.md) 初始化笔记项目。只使用可信构建，校验和用于检测文件损坏。安装依赖需要 npm 镜像或缓存。调试工具仅用于本地开发，不能随桌面 Release 部署。编译器与应用代码共用同一个 npm 包，原生宿主和浏览器桥接程序各自负责窗口和 Worker。打包检查架构、动态库、WASM 接口、JS 导出与资源闭包，运行验收另用 `tools/e2e/run-native-project.py` 和 `tools/e2e/run-web-project.py`，各指定独立的 `--out` 和相同的 `--dev-home "$CAVETTO_DEV_HOME" --sdk "$SDK_TARBALL"`。

在有调试包的源码目录下，用 [Web 绘制验收](../../tools/e2e/run-web-rendering.py) 的 `--hud-targets 1` 和 `--hud-targets 2` 分别检查两种像素密度。指定 `--web-bridge target/debug/cavetto-web-bridge --cli target/debug/cavetto-dev`，每次为 `--browser chromium`、`firefox` 或 `webkit` 指定新的 `--out` 目录。该模式依次检查 UI Kit、键盘切换到 Settings、原页热重载和返回 UI Kit。每步核对实际像素密度、Target 控件的 CSS 尺寸和原图像素，文字区域对比度至少 4.5∶1。Firefox 进入跨源隔离页面时可能切换内容进程，测试会在临时浏览器配置中同步指定像素密度。

检查嵌套滚动时，用同一绘制工具把 `--hud-targets` 换成 `--verify-nested-scroll`，保留同版 UI Kit 调试包，并为 `--out` 指定新目录。首开和两次重载各自等到新页面可交互，再点 Data 进入 Collections & Navigation。浏览器滚轮、定向返回、顶部拒绝和坐标滚动每步限 5 秒。核对报告中各页的桥接帧偏移、内层第三行位置、首末行可见性和外层位置。回执须命中内层并完成布局与绘制。拒绝上滚时允许保持原帧。该模式仅验证 Web Preview 的滚动，仍需单独运行绘制效果与原生窗口验收。

独立开发套件不附带 UI Kit 展示应用。用同版调试包做[启动对照](../../tools/e2e/run-preview-startup.py)时，在源码目录运行以下命令。保留相邻的 manifest 和其中声明的源码映射。

```sh
python3 tools/e2e/run-preview-startup.py --kit "$CAVETTO_DEV_HOME" \
  --bundle dist/uikit-showcase.debug.js --out target/preview-startup
```

脚本核对摘要后，在临时预览根目录的 `dist` 下装入示例，原套件保持不变。已有示例的套件可省略 `--bundle`。冷启动与同页重载各执行五次相同输入，确认集合面板修订和新帧。浏览器继续执行原 1,200 毫秒绘制等待上限。`cliMs` 记录命令往返，`frameConfirmMs` 包含后续回执检查与必要的轮询。两者都不等于屏幕呈现耗时。

读取状态失败时，先看 `failure` 的阶段和错误类型，再看 `cold` 或 `warm` 下的 `stateRead`。每次读取的窗口上限是 10 秒，启动轮询还受导航前设定的 120 秒总截止时间约束。`attempt` 是该阶段第几次读取，`timeoutMs` 是本次交给页面的窗口，`elapsedMs` 是验收器测得的整次调用耗时，`deadlineReached` 表示返回时是否已到截止时间。即使 `outcome` 为 `state`，迟到的响应仍会失败。

页面有计时证据时，`pagePhase` 区分等待响应头（`headers`）、读取正文（`body`）、收集输入标记（`marks`）、HTTP 错误（`http`）和完成（`complete`）。`pageMs` 覆盖页面内的读取过程，其中 `headersMs` 只计到收到响应头。缺失的计时保持空缺。页面内外耗时之差无法单独归因到桥接服务或浏览器调度。

启动脚本在验收页启用 User Timing，每页请求五次采样。页面只接受正安全整数，最多采样八次。对照第五次输入 `tab-collections-btn` 时，先核对页面、代次、修订和帧回执，再读该次输入的 `browserTiming`。

| 字段 | 同一页面时钟上的测量范围 |
|---|---|
| `dispatchAndWaitMs` | 从开始分发浏览器事件到收到应用分发回执，包含等待 Worker 的时间 |
| `commitCallMs` | 对应修订的单次 Rune 场景提交调用 |
| `commitToDrawMs` | 从该次提交返回到 Rune 首次绘出这一修订的可见内容 |
| `inputToDrawMs` | 从页面接收输入命令到同一帧的绘制回调，页面内帧号见 `firstDrawnFrame` |

页面重载后从头计帧，开发桥延续总帧号。脚本在同一页首尾两份状态中分别用桥接总帧号减去页面帧号，核对两次得到的 `pageFrameOffset` 一致。`acknowledgedPageFrame` 是页面准备命令结果时已获确认的帧号，`returnedPageFrame` 是该命令返回的页面帧号。

开发桥读取结果时可能又收到了在途的帧。可选的 `inFlightPageFrames` 最多记录八个额外确认的页面帧号，限同一次输入、同一页、同一代次和同一修订。发送必须在页面结束本次命令前开始，确认必须早于下一次输入。帧号从 `acknowledgedPageFrame` 起严格递增，不能超过 `returnedPageFrame`。CLI 回执 `web-frame-N` 必须精确满足 `N = max(pageFrameOffset + F, returnedPageFrame)`，其中 `F` 只取 `acknowledgedPageFrame` 或列表中的实际确认值。未确认的包和列表中跳过的帧都不能作证。

首绘可能早于 Worker 回执。这些区间会重叠，不能相加，也不能单独推算布局、绘制或物理呈现耗时。命令返回时动画可能已经推进，报告保留原始帧回执。待绘制的回执仍需后续确认，这类输入和未改变修订的输入将 `browserTiming` 记为 `null`。旧套件未提供计时标记时省略该字段。提供标记后，证据不全、错页、错代或帧与修订不符均使本轮测量失败。

### Linux 与 Web Preview 的拼音输入

在 Linux 上使用同一开发包。按[原生窗口验收](../../packages/cavetto-sdk/README.md#linux-外部应用验收)准备 X11、Fcitx5 拼音与 XIM。浏览器另需 Python Playwright、可用 GTK 3 的 Chromium 和 Fcitx5 的 GTK 3 输入法模块。以下命令从仓库根目录运行，输出目录需为新目录。

```sh
python3 tools/e2e/run-native-project.py --ime --dev-home "$CAVETTO_DEV_HOME" \
  --sdk "$SDK_TARBALL" --out target/reports/ime-linux
python3 tools/e2e/run-web-project.py --ime --executable "$(command -v chromium)" \
  --dev-home "$CAVETTO_DEV_HOME" --sdk "$SDK_TARBALL" --out target/reports/ime-web
```

原生脚本在笔记流程中加入拼音。Web 的 `--ime` 单独运行输入场景，常规 Web 套件仍需另跑。两端分别在私有 Xvfb 中用 XTEST 左移、右移光标，为连续编辑划分撤销边界。输入 `nihao` 后按空格提交“你好”，再输入 `zhong` 并按 Esc 取消。用一次撤销和重做核对提交值，检查保存与重载。对照 `composing.png`、`cancelling.png`、`saved.png` 和 `summary.json`。候选窗独立于主窗口，合成时按主窗口范围截取屏幕。仅验证这两条输入路径，不覆盖 Wayland 输入法、高分屏或全部键盘布局。

### Linux 调试器在断线、重载和退出时恢复

在已安装前端依赖的仓库根目录运行。需要上节的 X11 工具和一个解包后的 Linux 开发套件，`CAVETTO_DEV_HOME` 下要有 `bin/cavetto-dev-host` 和 `bin/cavetto-dev`。每次指定新的输出目录。

```sh
node tools/build.mjs --target=settings-solid --profile=debug
python3 tools/e2e/run-linux-debugger.py --dev-home "$CAVETTO_DEV_HOME" \
  --bundle dist/settings-solid.debug.js --out target/reports/debugger-recovery
```

[驱动](../../tools/e2e/run-linux-debugger.py)用独立的 Xvfb、xfwm4 和 XTEST 点击主题按钮，先检查调用栈、局部变量修改和单步，再让一次点击停在断点上。控制端停止发命令，等待五秒租约到期。窗口必须自行切换主题。只有观察到大面积重绘才重新获取控制权，核对场景版本、过期暂停编号、重连后的第二次点击以及热重载后的调用栈。最后在暂停中关闭窗口，检查进程正常退出。

`summary.json` 记录输入哈希、重绘像素、租约和观测时间、应用代次与退出码。结合 `before.png` 和 `after.png` 复查。观测时间含获取控制权、点击和取样，不能直接当成恢复延迟。临时会话凭据不写入验收目录。

### Linux 原生签名应用管理（`FTR-ECO-005`）

准备包含工作台的 Linux `cavetto` 可执行文件、带 `bin/cavetto-dev` 的开发套件和可独立安装的 SDK npm 包。把三个路径分别赋给 `CAVETTO_DESKTOP`、`CAVETTO_DEV_HOME` 和 `SDK_TARBALL`。安装开发套件要求的 Node.js、npm、Python 3、Pillow、Xvfb、xauth、xfwm4、xprop、xdotool、xclip、ImageMagick 的 `import`、D-Bus、`gdbus`、xdg-desktop-portal、xdg-desktop-portal-gtk、Tesseract 和英语识别数据。需可读取本用户的 Linux `/proc` 进程元数据。

```sh
python3 tools/e2e/run-linux-manager.py \
  --desktop "$CAVETTO_DESKTOP" --dev-home "$CAVETTO_DEV_HOME" \
  --sdk "$SDK_TARBALL" --out target/reports/linux-manager
```

输出使用新目录。缓存已齐时可加 `--offline`。独立解包的 Portal 通过 `--portal-prefix` 指定包含 `libexec` 和 `share` 的安装前缀。不要传入生产密钥或现有用户目录。

[验收脚本](../../tools/e2e/run-linux-manager.py) 使用[公开 SDK 脚手架](../../tools/e2e/project_sdk.py)创建应用，在[临时发布目录](../../tools/e2e/manager_publisher.py)构建两个版本并分别准备签名包、独立公钥和错误公钥。签名私钥随发布目录清理。[桌面驱动](../../tools/e2e/manager_x11.py) 使用[独立 X11 会话](../../tools/e2e/project_x11.py)、真实 GTK 文件选择器和 XTEST 输入。从工作台 Apps 进入管理器，检查取消、错误公钥、签名和完整指纹，在 320×568 窄窗核对换行后的全部 64 位指纹并滚动到确认按钮。随后验证首次启动、编辑、更新后恢复、回退、禁用与启用、卸载保留、重新安装、删除后空白重装和清理。此流程的 CLI 仅对用户侧安装记录做只读核对。

正式版的[应用管理与修复验收记录](../evidence/rune-linux-2026-12-28/manager/README.md)覆盖升级时的旧撤权确认、等长损坏、错误包、关闭确认窗口、文件选择门户掉线及回退后的修复。核对[目录轮询](../evidence/rune-linux-2026-12-28/manager/polling/README.md)时，分别记录稳定时段的安装记录读取和主动切换应用状态时的写租约。只有对照操作确实捕获了锁文件的打开和关闭、观察期间无事件丢失，才能判断本时段有无新申请写租约。

单独运行[受损签名包恢复](../../tools/e2e/manager_repair.py)时使用新的输出目录。

```sh
python3 tools/e2e/run-linux-manager.py --repair \
  --desktop "$CAVETTO_DESKTOP" --dev-home "$CAVETTO_DEV_HOME" \
  --sdk "$SDK_TARBALL" --out target/reports/linux-manager-repair
```

此场景通过公开 CLI 安装两家临时发布者的应用，分别启动、输入、保存并退出。确认首次运行成功后停用其中一个应用，只损坏隔离目录内与签名摘要匹配的唯一应用包。保留安装记录、权限和应用数据。用 `cavetto --apps` 窗口验证另一应用可继续打开，拒绝用新版本或同一发布者的同版本不同内容修复。选择原签名包和独立公钥，复核指纹再确认。核对恢复文件逐字节一致且仍处于停用状态，再从图形界面启用，分别读回两份笔记。`samples/` 保留测试公钥、签名样本、故障文件及恢复副本。故障文件仅用于复核，不用于安装。

复验超长包时使用 `--repair --oversized` 和另一新目录。临时目录所在的 Linux 文件系统须支持稀疏文件。此模式将测试包零扩展到 33,554,497 字节，比 32 MiB 载荷加 64 字节签名多一个字节。只记录扩展方式、长度及前后 SHA-256，不复制大文件。每次拒绝替代包后及确认原包修复前，都核对故障文件的长度和 SHA-256 保持不变。

默认安装流程还会主动选取一个损坏的签名包副本，核对拒绝提示和空安装列表，随后通过系统选择器选回原包。普通 `--repair` 场景会在复核与点击确认之间将故障文件原子替换为内容相同的另一文件。过期确认必须被拒绝，重新验证后才能修复。

单独运行[窄窗预选和保留数据清理](../../tools/e2e/manager_compact.py)时，使用新目录并传入 `--compact`。这个场景使用 `cavetto --install` 和 `--publisher-key` 预选独立文件。它仍要求在 320×568 的管理窗口核对应用身份和完整指纹、滚动并点击确认。应用窗口保持默认大小。保存笔记并保留数据卸载后，先取消删除，再重新确认删除。退出管理器，重启并重装同一版本，核对应用打开时没有已保存的笔记。此模式不调用文件选择器，系统选择器仍需通过默认流程单独验证。

```sh
python3 tools/e2e/run-linux-manager.py --compact \
  --desktop "$CAVETTO_DESKTOP" --dev-home "$CAVETTO_DEV_HOME" \
  --sdk "$SDK_TARBALL" --out target/reports/linux-manager-compact
```

保留 `summary.json` 和客户区截图，核对各阶段、构建摘要和最终退出。文字识别不确定时应查看失败阶段的原图，不能把无法确认的指纹计为通过。此流程使用虚拟显示器和临时签名，在报告中分别标明宿主实际构建配置、套件来源以及是否从正式安装环境运行。远端分发、物理屏幕和发行签名仍需各自的验收记录。

同一项目的双端开发、受控发布、下载后另一个用户通过图形界面安装和两次宿主重启，见[独立应用完整验收](../product/features/FTR-ECO-005-independent-apps.md#acceptance)。

该项目沿用 SDK 名称“Cavetto 笔记”时，[标题检查](../../tools/e2e/manager_title.py)在点击验证前连接专用 X11 客户区。在 1 倍缩放的 820×680 窗口，以绿色签名确认标题首次可见为起点，固定采样四秒。保留首张、末张和首次缺字的局部图，记录采样次数、间隔和重绘时间。任一采样中两字缺失、出现窄的十六进制占位框，或字形中央缺少笔画或留白，都会在信任安装前中断。回执保留实际测量的字宽。[回归用例](../../tools/tests/test_manager_title.py)覆盖仅一个字短暂显示全宽空框后恢复的情况。该检查只针对这个固定名称和版式，无法识别等宽错字。采样间隔内的瞬时画面、其他字号和真实显卡仍需单独验收。

### Windows 与 macOS 正式桌面入口

在目标系统执行 `npm ci`、`python tools/verify_rune_dependencies.py` 和 `python tools/build_media.py fetch`。准备 Python 3.12、Rust、POSIX shell 和 GNU make。Windows 使用 x64 MSVC 开发环境，确认 `cl`、`lib`、微软的 `link` 和 MSYS2 的 `sh`、`make` 可用。macOS 使用 Xcode 命令行工具。

```sh
# Windows x64
python tools/package_core.py windows --release --out target/windows-desktop
# macOS，默认只构建当前架构
python3 tools/package_core.py macos --release --out target/macos-desktop
```

[打包入口](../../tools/package_core.py)复用 `bundled-desktop`。在 Apple Silicon 上加 `--universal` 需要 x86_64 Rust 目标、SpiderMonkey 源码构建环境和 Rosetta，两个架构都必须通过资源检查。Windows ZIP 解包后运行 `Cavetto/Cavetto.exe`，macOS 解开 tar.gz 后打开 `Cavetto.app`。独立检查分别运行 `python tools/verify_package.py --kind windows --desktop --path Cavetto` 或 `python3 tools/verify_package.py --kind macos --desktop --path Cavetto.app --arches arm64,x86_64`，单架构时只传对应架构。结构检查的签名状态为 `unchecked`。

初次产物标为 `unsigned`，仅供本地验证和外部签名。由授权发布环境完成 Windows Authenticode 及时间戳，或完成 macOS Developer ID 签名、公证与票据装订。保留原目录与说明文件。在同一源码和依赖下复用上面的命令，更换为空输出目录，并追加 `--signed-from` 指向已签名的 Cavetto 目录或 Cavetto.app，`--signer` 传入独立核对的发布证书 SHA-256（Windows，64 位十六进制）或团队 ID（macOS）。[桌面打包器](../../tools/desktop_release.py)在解包后核对签名再运行检查，不接收私钥。签名覆盖 Windows 主程序或 macOS 应用包，归档校验和须另经可信渠道交付。

资源检查通过后还要从用户入口独立验证真实窗口、输入、渲染、导入、保存文章、重启和已签名应用管理。保留实际系统、架构与截图，记录失败的首次操作，不能以构建、签名或 `--check` 代替实窗证据。

### Linux 安装包和第三方应用联验

Linux 正式桌面使用 `${CARGO_TARGET_DIR:-target}/desktop-v1` 隔离旧编译缓存。打包器通过 Cargo 的 `RUSTC_WRAPPER` 追加源码路径映射，已有的环境变量包装器会继续执行。若仅在 Cargo 配置文件设置了 `build.rustc-wrapper`，请用同名环境变量 `CARGO_BUILD_RUSTC_WRAPPER` 指定它。封装前检查去符号后的 ELF，拒绝本次源码、目标、Cargo、Rustup 与媒体缓存目录下的路径。检查范围不含上游预编译库的全部路径。遇到 `build path` 错误时，用空的目标目录复查，再定位对应依赖的编译输入。音频验收使用同一桌面目标目录下的 `release/build` 静态归档。

在固定的源码检出目录内完成 `npm ci`，再运行 `python3 tools/package_core.py linux --release --deb --out target/linux-desktop`。九个内置角色的[构建清单](../../tools/app-build.mjs)记录每个输入模块编译前的 SHA-256。[桌面打包器](../../tools/linux_desktop.py)在编译前和封装时复查入口、共享模块和嵌套 npm 依赖。请保留同一份源码和依赖直至打包完成。遇到 `Stale release module` 时先核对报错的角色和相对路径，再从同一版本恢复依赖并重新构建。绝对路径、越界路径和经过符号链接的输入会中止桌面打包。此检查只用于仓库内的 Linux 桌面构建。

打包器从本轮 Cargo 的 JSON 输出识别唯一的 `cavetto` 可执行文件，核对工作区、包版本、桌面源码入口和产物路径。默认发布配置使用优化等级 3，关闭调试断言和测试模式，只启用 `bundled-desktop` 和 `spidermonkey`。Cargo 可以复用匹配的缓存。收到成功的 `build-finished` 后，打包器核对暂存副本的摘要再移除符号。单独执行 `cavetto --check` 只校验程序内嵌资源，无法确认构建配置或窗口是否可操作。

开发套件默认开启 `control-server` 和引擎调试能力。本地无监听调试可以用 `--no-default-features --features devtools` 单独构建宿主。正式桌面用 `--no-default-features --features bundled-desktop`。打包器还在同一次 Cargo 构建中核对 SpiderMonkey 适配器的来源和特性，拒绝意外带入调试脚本、MCP 或其他可选依赖。暂存后的二进制还要检查引擎调试脚本标记。

在未安装 Cavetto 的 Linux 机器上以普通用户运行。除上述窗口和开发依赖外，还要准备 `dpkg`、`desktop-file-validate`、`gio` 和 `xprop`。将同一构建的 portable 压缩包、Debian 包与 `SHA256SUMS` 放入单独目录。[Linux 安装工作流](../../.github/workflows/cavetto-linux-desktop.yml)从仓库构建发布版 CLI 和 SDK。已有产物时，可直接指定路径。

```sh
python3 tools/e2e/run-linux-desktop.py --packages target/linux-desktop \
  --out target/reports/installed --wayland --dev-home "$CAVETTO_DEV_HOME" --sdk "$SDK_TARBALL"
```

[验收脚本](../../tools/e2e/run-linux-desktop.py)先从桌面入口启动、保存文章、重启，再用独立的 dpkg 根目录安装并复核保留内容。只传入 `--packages` 与 `--out` 时执行这三次启动。额外传入 `--dev-home` 和 `--sdk` 后，脚本重新安装同一个 portable 构建，分别以独立的用户目录跑 GTK 选择器全流程和窄窗预选流程，最后再卸载并核对最初保存的文章。两个管理器窗口都使用隔离的 X11 登录环境，保留默认渲染选项，不继承构建环境的开发令牌、动态库路径或调试参数。管理器参数支持 `--offline` 和 `--portal-prefix`。

加入 `--wayland` 需要 `sway`、`swaymsg` 和 `grim`。在私有 dpkg 根中先让无效的 `WAYLAND_DISPLAY` 与可用的 X11 共存，确认同一个程序能启动并读回文件。随后运行五次[原生 Wayland 会话](../../tools/e2e/run-linux-wayland.py)。Xvfb 只承载私有合成器，Sway 禁用 Xwayland。前三次客户端只获得 Wayland 显示名，分别核对保存并关闭、重启读回后显示服务中断，以及重新连接后的文件完整性。第四次额外设置失效的 `DISPLAY`。最后一次由[启动器](../../tools/e2e/wayland_socket.py)先连接合成器，只向应用传入 `WAYLAND_SOCKET`，两个显示名均未设置。验收检查进程、应用 ID、`xdg_shell`、焦点和可见按钮。`wayland/summary.json` 收录五次退出状态及截图摘要。单独复测用 `python3 tools/e2e/run-linux-wayland.py --desktop "$DESKTOP" --out "$NEW_DIR"`。

在输出目录中查看 `report.json`、`linux-manager/summary.json` 和 `linux-manager-compact/summary.json`。所有已启用的报告应指向同一桌面可执行文件摘要。报告还核对 CLI、SDK、签名版本与打开版本的摘要，保留独立窗口截图。该工作流使用虚拟显示器、临时发布者和私有 dpkg 根目录，不涵盖系统全局安装和物理机显示设备。

#### 无源码、无登录会话的独立安装复验

在未安装 Cavetto 的 Debian 主机上，以普通用户安装好上述测试依赖后，再准备系统 Python 3.11 以上、`python3-pil`、`util-linux` 提供的 `unshare` 和支持 `--disable-userns`、`--info-fd` 的 `bubblewrap`。需要能创建非特权用户命名空间。用同一对发布包和新的报告目录执行[隔离入口](../../tools/e2e/run-linux-isolated.py)。

```sh
python3 tools/e2e/run-linux-isolated.py --packages target/linux-desktop \
  --out target/reports/isolated --wayland
```

脚本在独立挂载、PID、网络、IPC 和 UTS 命名空间中调用上面的安装验收脚本。系统程序、库和字体只读。测试冻结两个包和校验清单的副本并复核摘要，使用临时用户目录、独立显示器与会话总线。子进程看不到仓库、构建目录和用户的登录会话。临时系统配置只为 XFWM 设置 Alt+F4 关闭窗口。dpkg 私有根复制实际安装清单、架构信息和数据库格式，安装前用 `dpkg-query` 核实本机 C 库的文件归属。未提供格式标记的旧系统也必须通过同一查询。

桌面进程始终使用普通用户身份，对私有安装根只有读权限。为让 dpkg 正常写入属主为 root 的文件，外层脚本在[单独的用户命名空间](../../tools/e2e/linux_dpkg.py)中把调用者映射为 UID 0。该进程唯一可写的外部挂载是临时安装根。匿名管道只允许按顺序请求安装同一份已检查的 Debian 包和移除 `cavetto`。两个环境均清空有效能力、禁止提权和嵌套用户命名空间。测试中断时脚本清理临时安装根。

省略 `--wayland` 可只跑 X11。显示工具装在额外受信任的 Debian 解包目录时，可重复指定 `--tools-prefix /path/to/unpacked/usr`。入口只复制列明的 Xvfb、xdotool、可选 Sway 和 grim 及其测试库。被测桌面使用系统路径和库。独立安装不接入 SDK、GTK 发布者套件或个人密钥环。它和宿主仍共用内核及系统软件包，真机和全局安装另验。

检查 `isolation.json` 的隔离项、`dpkg.I`、`dpkg.R` 和安装报告摘要，再看 `installed/report.json` 的 `isolation` 与窗口截图。失败时检查 `driver.log`。系统不支持所需命名空间时保留失败结果，不会转到真实用户桌面。

## 3. SSH 交互式 Runner 调试要点（`FTR-IFC-005`）

- 在 GitHub Actions 手动触发 `ssh-debug.yml`，选最小目标准备模式（支持复用工作区与缓存），通过 `TS_API_KEY` + 临时 SSH 公钥接入；禁止在工作流里放宽任何 G1–G5 门禁或把临时实验文件留进交付制品。
- 诊断完后必须退回干净无交互 CI 验证才算验收。
