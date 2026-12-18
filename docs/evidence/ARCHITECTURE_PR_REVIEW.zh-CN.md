# Cavetto 架构核查与 PR 评审记录

> **Status:** 历史评审记录快照；仅保留提交时结论，不代表当前实现状态。

> 以下为 [#49](https://github.com/tims-SP/Cavetto/pull/49) 对应的历史评审。以 #48 为主线实现的代码、运行方式和逐项验收进度见[本体运行与验收](CORE_VERIFICATION.zh-CN.md)。

## 后续 PR 与主干集成

2026-12-12 UTC 复核 #1–50。42 个已合并，5 个关闭未合并，#44、#45、#48 仍开放。以下原始审查保留提交时状态。

- [#49](https://github.com/tims-SP/Cavetto/pull/49) 合入本索引和架构流程图。随后主干合入 [#46](https://github.com/tims-SP/Cavetto/pull/46) 的 SpiderMonkey 迁移计划与独立探针。
- [#50](https://github.com/tims-SP/Cavetto/pull/50) 合入 `d7c7994`，包括 Dev CLI 引擎身份、文件求值、源代码更新前检查、Web 桥轮询和 Linux 无窗口探针。本体继续沿用 #48 的代次与应用边界。
- [`662f363`](https://github.com/tims-SP/Cavetto/commit/662f363f8fb4d523d141d201b8008d5411a5272b) 另行合入 Rust Core、六个桌面应用和 Host 响应性改动。它没有独立的 PR 编号。新旧提交的[验证范围和下载入口](CORE_ACTIONS.zh-CN.md)按执行版本区分。

**核查快照**　2026-12-12 UTC · [main 09101cb](https://github.com/tims-SP/Cavetto/commit/09101cb373805296a5c1703001e9eceed81394f0) · PR #1–48。主干有 620 条可达提交、394 个跟踪文件。[与上一提交 caa65ac 对比](https://github.com/tims-SP/Cavetto/compare/caa65ac486a665d41239f23844fe1918a46da97d...09101cb373805296a5c1703001e9eceed81394f0) 仅新增架构可演进原则，未修改业务代码。本文的验证范围是仓库结构、变更、文档和协议，未重跑六平台运行或硬件性能测试。

[返回架构流程与迭代指南](../ARCHITECTURE_MAP.zh-CN.md) · [完整 PR 索引](#完整-pr-索引)

## 先看结论

1. **当前实现**延续 Solid 2、Hermes、事务型 Rust Scene、GPUI 和共享 Dev Runtime。原生开发宿主是单应用路径，Web Worker 把批次交给浏览器侧 Rust Host 提交。工程演进从当前可运行路径出发。
2. **开放 PR #44–48 仅改文档和目录**。按当前版本合并涉及 44 个不同文件。即使全部通过评审，也不会自动切换引擎、产生第二个 UI 后端或提供生产级多应用隔离。
3. **建议先消除三处歧义**。把 Host 契约的状态与产品目录对齐，修复 #46 的失效链接，明确首批协作应用与后续场景。验证引擎可行性可与独立的 Rust 授权、身份和多根实验并行。跨域承诺要等相应证据。

## 需要评审的边界

| 议题 | 核对结果 | 建议写进评审的判据 |
|---|---|---|
| Host 契约 | [目录](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/docs/product/catalog.json) 中 `CTR-HOST-CONTRACT-0.1` 为 accepted，[正文首部](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/docs/FRAMEWORK_HOST_CONTRACT.md#L1-L6) 仍为 proposed。#44 消除差异，#46 同一段保留旧字样。 | 以目录记录的决策状态为准，保留具体能力各自的验收范围。引擎替换不能改变已承诺的界面行为。 |
| Hermes 来源 | [README](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/README.md) 仍有 Ibex 与旧实现说明。[构建脚本](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/crates/cavetto-hermes-sys/build.rs#L101-L143) 默认使用[矩阵](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/tools/matrix_spec.json#L17-L24)中的项目自托管地址。旧 `release_tag` 用于缓存路径。 | 判断实际下载源时查 URL、校验值与显式覆盖项。#46 的目标引擎不能代替现行打包依据。 |
| 应用授权 | [#22 讨论](https://github.com/tims-SP/Cavetto/pull/22) 提出的主体问题在 [授权表](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/crates/cavetto-capability-gateway/src/permission.rs#L65-L113) 与 [执行上下文](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/crates/cavetto-evidence-store/src/envelope.rs#L185-L196) 仍可见。 | 两应用同时申请同一能力，分别授权、拒绝、重载和撤销。核对真实资源及旧句柄，禁止仅用 [active 标记](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/crates/cavetto-capability-gateway/src/permission.rs#L492-L534) 推断系统资源已释放。 |
| Provider 边界 | [当前后端](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/crates/cavetto-capability-gateway/src/providers.rs#L96-L175) 报告技术支持、可用性与部署条件，另有 OS 授权与应用授权。 | 分别记录平台提供方、Host 能力、应用 Feature 和调试/测试入口。环境字段按敏感度控制，提供方失效时验证订阅和资源清理。 |
| 多根与帧 | [Host 状态表](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/crates/cavetto-gpui-host-renderer/src/host_state.rs#L49-L74) 按本地节点号记录状态。[原生观察](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/crates/cavetto-dev-host/src/lib.rs#L638-L677) 分开逻辑版本和已绘制版本。 | 两根复用同一节点号、旧代事件延迟、移动中点击及卸载恢复焦点分别验证。优先测复制和锁持有，再判断是否改存储。 |
| 动画连续性 | [Scene](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/crates/cavetto-scene-mutation/src/lib.rs#L356-L365) 的 Motion 日志超过 4096 项后只保留最近 2048 项。[消费端](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/crates/cavetto-gpui-host-renderer/src/host_state.rs#L323-L340) 从上次序号继续读。 | 让消费端故意落后，检查缺口能否被识别并恢复。源码审查未证明一定出现用户可见故障。 |
| 首批产品场景 | [生态架构 §16](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md#L913) 与 [基础应用 Phase E](https://github.com/tims-SP/Cavetto/blob/09101cb373805296a5c1703001e9eceed81394f0/docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md#L328) 的应用集合不同。 | 建议采用 #48 的 Feed Reader → 暂存板 → 文件管理器。真实保存后独立核验目标，冲突、取消和结果未知均有明确出口。 |

## 响应性研究进展

[#47 在 4aae03d 新增 R6-C5](https://github.com/tims-SP/Cavetto/commit/4aae03d7d57f59b435943643e4dfb9b841c11838)。相较于 c454305，该提交新增了多应用执行、调度与故障恢复比较。分支正文已写到 C5，PR 描述里的进度复选框一度仍停在 C4。这里采用 head 对应文件。新版本的目录检查已通过，性能场景尚未实际执行。

优先验证一项可区分原因的场景。A 滚动、B 在断点暂停、C 为 A 解码图片。分别观察已提交内容能否交互、C 能否及时得到服务、B 能否恢复，以及过时代次的请求会不会写入新视图。独立的 JS 执行上下文不能保证共享 Rust 服务或 GPUI 不发生争用。

## 开放 PR 的合并预演

用 `git merge-tree --write-tree` 在隔离仓库逐个对照主干，再比较全部 10 个 PR 组合。单独合入主干均无文本冲突，其中 3 个组合共有 4 个冲突文件。文本可合并仅代表 Git 可以拼接补丁。

| 组合 | 冲突文件 | 本地预演采用的处理方式 |
|---|---|---|
| #44 × #45 | `docs/product/domains/application-ecosystem.md` | 保留应用与 UI 后端解耦的定义，另列 Shell 的选择、恢复和挂载边界。 |
| #44 × #46 | `docs/FRAMEWORK_HOST_CONTRACT.md`、`docs/product/feature-catalog.md` | 采用已接受的 Host 状态，保留独立引擎迁移说明。合并 catalog.json 后按工具重新生成目录。 |
| #46 × #48 | `docs/README.md` | 并列两个入口，分别说明引擎目标与 Core 提案的不同状态。 |

**#46 的独立阻塞项**　[CI 48997857937](https://github.com/tims-SP/Cavetto/actions/runs/48997857937) 在校验目录和 Markdown 链接时失败。在原始 head 重跑 `python3 tools/docs_catalog.py --check` 可复现。以下两份文件第 3 行各有两个链接多退了一层目录。

- [FTR-FRM-001](https://github.com/tims-SP/Cavetto/blob/3333c3bbc31914132084741f6d06325eed3a1728/docs/product/features/FTR-FRM-001-lean-hermes-vm-lifecycle.md#L3)
- [FTR-FRM-009](https://github.com/tims-SP/Cavetto/blob/3333c3bbc31914132084741f6d06325eed3a1728/docs/product/features/FTR-FRM-009-hermes-six-platform-conformance.md#L3)

| 原路径 | 在隔离副本验证过的路径 |
|---|---|
| `../../../SPIDERMONKEY_RUNTIME_DESIGN.md` | `../../SPIDERMONKEY_RUNTIME_DESIGN.md` |
| `../../../SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md` | `../../SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md` |

**复验结果**　原始 [#44](https://github.com/tims-SP/Cavetto/actions/runs/48993762683)、[#45](https://github.com/tims-SP/Cavetto/actions/runs/48995690570)、[#47](https://github.com/tims-SP/Cavetto/actions/runs/49003872929)、[#48](https://github.com/tims-SP/Cavetto/actions/runs/49000928116) 的目录检查均通过。#46 单独修正后为 42 个契约、71 个功能。按 #44 → #45 → #46 → #47 → #48 在隔离工作树模拟应用、处理上述冲突并修正链接后，目录校验通过，得到 43 个契约、71 个功能。主干仍为 41 个契约、70 个功能。没有修改远端 PR、主干或正式产品目录。

## 完整 PR 索引

核对了 48 个 PR 的元数据、全部 head 引用、差异文件与统计。38 个已合并 PR 的落地提交均可从主干到达，5 个关闭未合并，5 个开放。GitHub 接口返回 9 条会话评论、0 份正式 Review 和 0 条行级评审讨论串。#15 未见关闭原因，按 #16 的实际合并情况判断 UI Kit 来源。

每项按 PR 基线与 head 的共同祖先计算完整 Git 差异，文件数与增删行数均与 GitHub 一致。合计 1,131 次文件变更、93,777 行新增、33,713 行删除，含 8 次二进制文件变更。跨 PR 会重复计数。采用全量差异扫描与关键实现、契约和讨论复查，未逐行人工审计每一行或验证每个二进制制品。


### 早期运行验证与契约来源

| PR | 状态与主干提交 | PR head | 文件数 | 新增 / 删除 | 架构影响或证据范围 |
|---|---|---|---:|---:|---|
| [#1](https://github.com/tims-SP/Cavetto/pull/1) | 合并 [6257d86](https://github.com/tims-SP/Cavetto/commit/6257d8691e00311162fadd5cd724db4c9d73f731) | [166ba97](https://github.com/tims-SP/Cavetto/compare/6fab36be36897258a5f91ab4f81fc22227364418...166ba97db54d6541150473f584a343cf62b5eb95) | 8 | +1401 / −14 | 事件往返和千行重排，保留为早期协议证据。 |
| [#2](https://github.com/tims-SP/Cavetto/pull/2) | 合并 [46c8024](https://github.com/tims-SP/Cavetto/commit/46c80243a13af40d9d871dfb6a34fc023cbc7e20) | [31f5993](https://github.com/tims-SP/Cavetto/compare/4bda7093b754cc0b5e14b853e3d4a01998f85a83...31f59936dd9e1de9b49db52d343a98c23a59187e) | 5 | +105 / −25 | 浏览器事件进入持久 Hermes，区分早期实验与现行 Worker。 |
| [#3](https://github.com/tims-SP/Cavetto/pull/3) | 合并 [a85a672](https://github.com/tims-SP/Cavetto/commit/a85a672a90c14587cf74277be49f730e86901465) | [e07db62](https://github.com/tims-SP/Cavetto/compare/fe39c9fe0c0f8edcd676e2724d8dc905c0698f79...e07db626351302507113cfb2644348ca50623581) | 1 | +43 / −8 | Web Canvas 截图判据修正，截图只能证明实际采集的内容。 |
| [#4](https://github.com/tims-SP/Cavetto/pull/4) | 合并 [b04e7ea](https://github.com/tims-SP/Cavetto/commit/b04e7ea0082eccc9a23e5e8c67bde824239e440d) | [946211f](https://github.com/tims-SP/Cavetto/compare/a85a672a90c14587cf74277be49f730e86901465...946211f4977c1059a2e4a298eafa04a5153a2541) | 1 | +56 / −0 | Android 从编译检查延伸至 APK 打包。 |
| [#5](https://github.com/tims-SP/Cavetto/pull/5) | 关闭未合并 | [e40eebf](https://github.com/tims-SP/Cavetto/compare/b04e7ea0082eccc9a23e5e8c67bde824239e440d...e40eebf70abd9f14e4a22a83c14f6c43de44c503) | 30 | +8706 / −0 | 旧移动兼容视图，关闭评论指向统一 Android 后端。 |
| [#6](https://github.com/tims-SP/Cavetto/pull/6) | 合并 [b6122ea](https://github.com/tims-SP/Cavetto/commit/b6122ea79063f79f4bd55bb1e5b6a99b83b570fc) | [118a346](https://github.com/tims-SP/Cavetto/compare/b04e7ea0082eccc9a23e5e8c67bde824239e440d...118a346660f643e31e3f7f287f770997a97292b1) | 2 | +112 / −0 | macOS 真窗口与截图验证，限定在当时的运行路径。 |
| [#7](https://github.com/tims-SP/Cavetto/pull/7) | 合并 [e0afb03](https://github.com/tims-SP/Cavetto/commit/e0afb0335af0a544de9a83644d872525a14623f3) | [de73a9a](https://github.com/tims-SP/Cavetto/compare/90993f4786f298bee63e35cbc4e718cb4d8c6654...de73a9abb4cb70a28959676236a253c4d69e72f7) | 6 | +266 / −0 | Rust 事务型批次重放，验证 Scene 一致性。 |
| [#8](https://github.com/tims-SP/Cavetto/pull/8) | 合并 [65e46e2](https://github.com/tims-SP/Cavetto/commit/65e46e2c9a7062510e939f70e2d7d4b6153bf704) | [738d07f](https://github.com/tims-SP/Cavetto/compare/e0afb0335af0a544de9a83644d872525a14623f3...738d07f3ba97eed46dde343b32c8a9c1fd51bdec) | 3 | +75 / −0 | 真实 HBC 发出批次后交给 Rust 校验。 |
| [#9](https://github.com/tims-SP/Cavetto/pull/9) | 合并 [4b5d5a4](https://github.com/tims-SP/Cavetto/commit/4b5d5a43d5b9557fe047af10d0458a02bc5df437) | [731fb5a](https://github.com/tims-SP/Cavetto/compare/65e46e2c9a7062510e939f70e2d7d4b6153bf704...731fb5a7022997711de415a88ba83d361e4c9235) | 54 | +13919 / −211 | 六端计时与基准矩阵，区分 Render 回调和物理显示。 |
| [#10](https://github.com/tims-SP/Cavetto/pull/10) | 合并 [8d9cff5](https://github.com/tims-SP/Cavetto/commit/8d9cff54e073a26bae349b84f31cfc52b7b36e00) | [3047447](https://github.com/tims-SP/Cavetto/compare/4b5d5a43d5b9557fe047af10d0458a02bc5df437...3047447abe37d0f6d139821fa6bc3602ab15a2df) | 13 | +958 / −308 | 统一 Zed 版本、iOS 后端与类型化 Mutation，旧 Lean VM 只适用于历史基线。 |
| [#11](https://github.com/tims-SP/Cavetto/pull/11) | 合并 [34cc29a](https://github.com/tims-SP/Cavetto/commit/34cc29a70d96aea5bfe0f5fcc9b24e2fc1485735) | [58ae2e3](https://github.com/tims-SP/Cavetto/compare/38f4a44d17a573bfc9f5110894a4e3999e96e6a8...58ae2e393ba4ec870fb455981b52ff4b688e05c1) | 33 | +9045 / −10 | 开发运行时、Host 契约与证据 Schema 的早期来源。 |
| [#12](https://github.com/tims-SP/Cavetto/pull/12) | 合并 [4b812c3](https://github.com/tims-SP/Cavetto/commit/4b812c3435072d9e1eb9b4b3543df2434c956587) | [f3948bd](https://github.com/tims-SP/Cavetto/compare/34cc29a70d96aea5bfe0f5fcc9b24e2fc1485735...f3948bda60e9416034bbc3ecbcc2c6209024e60c) | 29 | +3421 / −6 | 功能目录与漂移检查，决策、实现、验证分列。 |
| [#13](https://github.com/tims-SP/Cavetto/pull/13) | 合并 [6bf7425](https://github.com/tims-SP/Cavetto/commit/6bf7425aa58b29c78507fc6ac120a9d7c5de3640) | [10959cb](https://github.com/tims-SP/Cavetto/compare/4b812c3435072d9e1eb9b4b3543df2434c956587...10959cbad49ed984b817b3781bb582e0ff4c0107) | 3 | +6 / −3 | 补充交互式 CI 诊断入口。 |
| [#14](https://github.com/tims-SP/Cavetto/pull/14) | 合并 [3f47e77](https://github.com/tims-SP/Cavetto/commit/3f47e771a5c1567074272ae7e8b3f010864ad63f) | [2739044](https://github.com/tims-SP/Cavetto/compare/f3585522a2b3a2f2658cbf37cc32e0517f63878c...273904431ad9194f728e93599d7440453dd384f4) | 19 | +400 / −0 | 品牌与图标资源，独立于运行时行为。 |
| [#15](https://github.com/tims-SP/Cavetto/pull/15) | 关闭未合并 | [445f73d](https://github.com/tims-SP/Cavetto/compare/f3585522a2b3a2f2658cbf37cc32e0517f63878c...445f73db4f1b0304a7d1674f4c1b1ea560146a4c) | 15 | +2296 / −218 | UI Kit 早期方案，采用已合并的 #16 追踪正式来源。 |
| [#16](https://github.com/tims-SP/Cavetto/pull/16) | 合并 [db684cb](https://github.com/tims-SP/Cavetto/commit/db684cb1a266988ce6eb7dedde086c1678a62d0a) | [f4ed873](https://github.com/tims-SP/Cavetto/compare/3f47e771a5c1567074272ae7e8b3f010864ad63f...f4ed873fa8398489ac378245fcac8c617bf9fde7) | 15 | +2282 / −216 | UI Kit 原语与适配策略，组件清单后续已扩展。 |

### 框架、平台与开发工具收敛

| PR | 状态与主干提交 | PR head | 文件数 | 新增 / 删除 | 架构影响或证据范围 |
|---|---|---|---:|---:|---|
| [#17](https://github.com/tims-SP/Cavetto/pull/17) | 合并 [3e74619](https://github.com/tims-SP/Cavetto/commit/3e74619c627c64bee947a2eb0325f4991cd5f850) | [0b92bb1](https://github.com/tims-SP/Cavetto/compare/1d6747d1ec92fdc26e398e433678d2e120e14125...0b92bb1e9289dd41b2c78af65ff0be7e49306b60) | 266 | +2264 / −7458 | Cavetto 更名，旧路径用 Git 历史回查。 |
| [#18](https://github.com/tims-SP/Cavetto/pull/18) | 合并 [ea85e7c](https://github.com/tims-SP/Cavetto/commit/ea85e7c3f47802d30c63cc5d5b25b27e67961769) | [56e3684](https://github.com/tims-SP/Cavetto/compare/2c5a4066680e9f5c5798c7ba75b016e045cfb5f1...56e3684321100ed0c81f705b4f5a40ead1dcd656) | 20 | +4969 / −8 | 浏览器引擎对照与压力测试，不承担产品交互证明。 |
| [#19](https://github.com/tims-SP/Cavetto/pull/19) | 合并 [d222172](https://github.com/tims-SP/Cavetto/commit/d2221728b5cb5c5545f148d4a2db3a4fec9ee88f) | [64c7101](https://github.com/tims-SP/Cavetto/compare/2c5a4066680e9f5c5798c7ba75b016e045cfb5f1...64c7101566d68f4a94c5e4e3e46473e8b837b672) | 5 | +754 / −0 | 开发工具共享控制入口。 |
| [#20](https://github.com/tims-SP/Cavetto/pull/20) | 合并 [97bdb7b](https://github.com/tims-SP/Cavetto/commit/97bdb7b501ef3d4ea5c1802522ae27ff5538718b) | [97bdb7b](https://github.com/tims-SP/Cavetto/compare/1d2f0e92d23e5dfaf5a8464e19ff175a91ed7ead...97bdb7b501ef3d4ea5c1802522ae27ff5538718b) | 19 | +1385 / −604 | 录制、时间旅行、Redux 与覆盖设计。 |
| [#21](https://github.com/tims-SP/Cavetto/pull/21) | 关闭未合并 | [c6f4b5d](https://github.com/tims-SP/Cavetto/compare/97bdb7b501ef3d4ea5c1802522ae27ff5538718b...c6f4b5db631c3e1b824769c3d634ef710c449753) | 16 | +958 / −38 | 关闭后沿主干 f4fff7e 和 458246f 追踪已整合的文档与实现。 |
| [#22](https://github.com/tims-SP/Cavetto/pull/22) | 合并 [fa8af11](https://github.com/tims-SP/Cavetto/commit/fa8af115c9f09ce2433a1e6d1886f4c873b8fe5d) | [2f5b751](https://github.com/tims-SP/Cavetto/compare/e3dcd367254542cde202a095ab8952a8e4724318...2f5b751df8f49d077135813194e7b72099726761) | 4 | +586 / −1 | 平台领域 Provider 架构，复核授权主体与注册表边界。 |
| [#23](https://github.com/tims-SP/Cavetto/pull/23) | 合并 [e3dcd36](https://github.com/tims-SP/Cavetto/commit/e3dcd367254542cde202a095ab8952a8e4724318) | [58e1b43](https://github.com/tims-SP/Cavetto/compare/9e906d979a73b213879d4b0d2372ae1aaad76dc8...58e1b435045cf74e22e5038f2a901bfe1cd1803f) | 5 | +333 / −25 | GPUI 上游固定和扩展策略。 |
| [#24](https://github.com/tims-SP/Cavetto/pull/24) | 合并 [9e906d9](https://github.com/tims-SP/Cavetto/commit/9e906d979a73b213879d4b0d2372ae1aaad76dc8) | [ca0778b](https://github.com/tims-SP/Cavetto/compare/9d78a51c889037767e517977a684de4cd1896a2b...ca0778b2792ab239ef484155d5243ec659e805f2) | 4 | +533 / −1 | Hermes 自维护计划与引擎来源调查。 |
| [#25](https://github.com/tims-SP/Cavetto/pull/25) | 合并 [d961e4c](https://github.com/tims-SP/Cavetto/commit/d961e4c593b145fd39d18048667e29ac8a145e58) | [dbc8c43](https://github.com/tims-SP/Cavetto/compare/fa8af115c9f09ce2433a1e6d1886f4c873b8fe5d...dbc8c43b20b2224e641938fcf0528c75f63a7770) | 2 | +176 / −0 | Solid 单框架迁移计划，落地见 #27。 |
| [#26](https://github.com/tims-SP/Cavetto/pull/26) | 合并 [67356dd](https://github.com/tims-SP/Cavetto/commit/67356ddba999b5c50a22ecec7f47c046f6823776) | [f381e6e](https://github.com/tims-SP/Cavetto/compare/fa8af115c9f09ce2433a1e6d1886f4c873b8fe5d...f381e6e06d5ce89d582a4e18b894df193f01b58a) | 43 | +5741 / −2840 | 引擎 sys、GPUI 源码治理与 Platform Core 初始实现。 |
| [#27](https://github.com/tims-SP/Cavetto/pull/27) | 合并 [b687ac2](https://github.com/tims-SP/Cavetto/commit/b687ac2d0bf951915e1f06f1df681990283460a2) | [8bc2be3](https://github.com/tims-SP/Cavetto/compare/67356ddba999b5c50a22ecec7f47c046f6823776...8bc2be3a690e03f8afc21e4e7f57e10e0a78e109) | 167 | +2817 / −16944 | 切换 Solid 2 并清除其他现行框架路径。 |
| [#28](https://github.com/tims-SP/Cavetto/pull/28) | 合并 [2d49e91](https://github.com/tims-SP/Cavetto/commit/2d49e91c45df74b13780b011317aa03bb70d0f9e) | [c292462](https://github.com/tims-SP/Cavetto/compare/b687ac2d0bf951915e1f06f1df681990283460a2...c292462c030b4cef999c10b1ddade941ae326e13) | 24 | +2279 / −818 | 平台后端组合与 Hermes 一致性、制品流程。 |
| [#29](https://github.com/tims-SP/Cavetto/pull/29) | 合并 [dc6689d](https://github.com/tims-SP/Cavetto/commit/dc6689d303782e9122405e47982775dd88298f63) | [6714617](https://github.com/tims-SP/Cavetto/compare/2d49e91c45df74b13780b011317aa03bb70d0f9e...671461783528550b15ce3f9c482ba2173fe984f8) | 16 | +4680 / −61 | 子树变换与模糊合成，命中需要同步验证。 |
| [#30](https://github.com/tims-SP/Cavetto/pull/30) | 合并 [4269c45](https://github.com/tims-SP/Cavetto/commit/4269c45303715b329a4509a5a38b1af1f2e712d5) | [708057d](https://github.com/tims-SP/Cavetto/compare/30795ff6958be094f7ca312bc992a08e200bf8ac...708057d9ab0ba5481e2ecba470950a591a4ce0fe) | 45 | +5884 / −476 | 六平台合成与 Host 能力整合。 |
| [#31](https://github.com/tims-SP/Cavetto/pull/31) | 关闭未合并 | [d8d091f](https://github.com/tims-SP/Cavetto/compare/5e723adf35c14ed2cd5164643b94ea461f05d326...d8d091f816c02250e15a61e44bb421a6999200d2) | 20 | +462 / −90 | 原生输入、观察、检查器与 Golden 设计，关闭评论指向 #33。 |
| [#32](https://github.com/tims-SP/Cavetto/pull/32) | 关闭未合并 | [4f0019a](https://github.com/tims-SP/Cavetto/compare/5e723adf35c14ed2cd5164643b94ea461f05d326...4f0019ad4e8803f6ce0ee21c8fc56a07207b123e) | 10 | +170 / −158 | 开发工具统一路线图，关闭评论指向 #33。 |

### 集成、发布和标准基线

| PR | 状态与主干提交 | PR head | 文件数 | 新增 / 删除 | 架构影响或证据范围 |
|---|---|---|---:|---:|---|
| [#33](https://github.com/tims-SP/Cavetto/pull/33) | 合并 [c87e8fc](https://github.com/tims-SP/Cavetto/commit/c87e8fcc3f725263c667875711cb46a89c9597fc) | [8e6fff0](https://github.com/tims-SP/Cavetto/compare/5e723adf35c14ed2cd5164643b94ea461f05d326...8e6fff0b2bb0759a75b9a607dd2896f656733129) | 89 | +13620 / −1991 | 开发工具、运行时、操作与六端验证工作流整合。 |
| [#34](https://github.com/tims-SP/Cavetto/pull/34) | 合并 [c6fa4b0](https://github.com/tims-SP/Cavetto/commit/c6fa4b08d473c582d23cba0c299dbfee2e8c0619) | [be38ad0](https://github.com/tims-SP/Cavetto/compare/c87e8fcc3f725263c667875711cb46a89c9597fc...be38ad040fef81ab8d622737a504282c14cebf38) | 57 | +651 / −429 | 明确域归属、按直接消费者追踪影响和开发入口。 |
| [#35](https://github.com/tims-SP/Cavetto/pull/35) | 合并 [67c5848](https://github.com/tims-SP/Cavetto/commit/67c584880d1548d73df866903d0c68cb1c255670) | [4057c68](https://github.com/tims-SP/Cavetto/compare/f97f9afc7405f6b07edf02579bc78d6ec0fa1649...4057c687a52fcc110a06a3326420cce9f5a46836) | 2 | +644 / −528 | 刷新 c87e8fc 对应的标准基线。 |
| [#36](https://github.com/tims-SP/Cavetto/pull/36) | 合并 [3661157](https://github.com/tims-SP/Cavetto/commit/3661157a6345272640796ae0e0a3969f0cf8b13d) | [ebbb873](https://github.com/tims-SP/Cavetto/compare/c6fa4b08d473c582d23cba0c299dbfee2e8c0619...ebbb873afd8ca8e321efdeb94fde4eec53bf1701) | 1 | +230 / −2 | 扩展原生与交叉编译 Hermes 发布矩阵。 |
| [#37](https://github.com/tims-SP/Cavetto/pull/37) | 合并 [698ecba](https://github.com/tims-SP/Cavetto/commit/698ecbad8fc2d426a965116b62ee622eea580326) | [5ae0e5f](https://github.com/tims-SP/Cavetto/compare/3661157a6345272640796ae0e0a3969f0cf8b13d...5ae0e5fdfc8674c6d654482eeaade56c2489b8da) | 1 | +1 / −0 | 调整 Hermes 构建前的上游源码准备。 |
| [#38](https://github.com/tims-SP/Cavetto/pull/38) | 合并 [c1f5e26](https://github.com/tims-SP/Cavetto/commit/c1f5e266847a956ea42611848df448da426cf35d) | [82ded47](https://github.com/tims-SP/Cavetto/compare/698ecbad8fc2d426a965116b62ee622eea580326...82ded47036dc22c3a7ca17f97503ab5cfde8ff2b) | 1 | +2 / −1 | 静态 Android Hermes 构建与 fbjni 处理。 |
| [#39](https://github.com/tims-SP/Cavetto/pull/39) | 合并 [299edb1](https://github.com/tims-SP/Cavetto/commit/299edb1a0981df43e7c8960f89ee2ecd0f61b219) | [9401a01](https://github.com/tims-SP/Cavetto/compare/c1f5e266847a956ea42611848df448da426cf35d...9401a014a08a2bd7951602a5580d8127aeed63d9) | 1 | +7 / −0 | 调整 Windows MSVC 环境及 Android 静态构建。 |
| [#40](https://github.com/tims-SP/Cavetto/pull/40) | 合并 [f97f9af](https://github.com/tims-SP/Cavetto/commit/f97f9afc7405f6b07edf02579bc78d6ec0fa1649) | [f219903](https://github.com/tims-SP/Cavetto/compare/299edb1a0981df43e7c8960f89ee2ecd0f61b219...f2199036e6e837837a21c64cb69c57b482c3e952) | 2 | +12 / −12 | 切换自托管预构建源与校验摘要。 |
| [#41](https://github.com/tims-SP/Cavetto/pull/41) | 合并 [322b583](https://github.com/tims-SP/Cavetto/commit/322b58350a461376fd202af6e715f61fdc4abcd7) | [247b576](https://github.com/tims-SP/Cavetto/compare/f97f9afc7405f6b07edf02579bc78d6ec0fa1649...247b576d65d74d14a2afb7d69c54b351320cd7d4) | 1 | +15 / −13 | B4 弹簧改走 emitMotion，避免把手写 JS 循环当作 Host 动画。 |
| [#42](https://github.com/tims-SP/Cavetto/pull/42) | 合并 [50857b7](https://github.com/tims-SP/Cavetto/commit/50857b799175fd81dd3aa5cfd6652dc53e4e92fa) | [820db74](https://github.com/tims-SP/Cavetto/compare/67c584880d1548d73df866903d0c68cb1c255670...820db74d8b5cd5dd8ae70137efc14c9bcd3abdaf) | 2 | +85 / −84 | 更新 26 项功能记录，记录变化不能替代实际验收。 |
| [#43](https://github.com/tims-SP/Cavetto/pull/43) | 合并 [caa65ac](https://github.com/tims-SP/Cavetto/commit/caa65ac486a665d41239f23844fe1918a46da97d) | [b35e731](https://github.com/tims-SP/Cavetto/compare/50857b799175fd81dd3aa5cfd6652dc53e4e92fa...b35e7314a38e0e022aaace8c63de2aec30902f05) | 8 | +110 / −15 | 统一 Android NDK 30 与链接检查，当前最后一次主干构建相关变更。 |

### 仍在评审的方案

| PR | 状态与主干提交 | PR head | 文件数 | 新增 / 删除 | 架构影响或证据范围 |
|---|---|---|---:|---:|---|
| [#44](https://github.com/tims-SP/Cavetto/pull/44) | 开放 | [32e2000](https://github.com/tims-SP/Cavetto/compare/caa65ac486a665d41239f23844fe1918a46da97d...32e200041edf912835c539bd8b65fa98a4ae784e) | 25 | +259 / −84 | 预留 UI 后端边界，未引入现行第二后端。 |
| [#45](https://github.com/tims-SP/Cavetto/pull/45) | 开放 | [124e7b6](https://github.com/tims-SP/Cavetto/compare/caa65ac486a665d41239f23844fe1918a46da97d...124e7b6d45a19d7d981995d1d871382887eeebf7) | 11 | +111 / −1 | 可替换首页与提供方挂载，用户选择、授权和恢复仍由可信 Host 管理。 |
| [#46](https://github.com/tims-SP/Cavetto/pull/46) | 开放 | [3333c3b](https://github.com/tims-SP/Cavetto/compare/caa65ac486a665d41239f23844fe1918a46da97d...3333c3bbc31914132084741f6d06325eed3a1728) | 20 | +234 / −11 | 分支选择 SpiderMonkey，SM0–SM7 需新证据，原始文档检查失败。 |
| [#47](https://github.com/tims-SP/Cavetto/pull/47) | 草案 | [4aae03d](https://github.com/tims-SP/Cavetto/compare/caa65ac486a665d41239f23844fe1918a46da97d...4aae03d7d57f59b435943643e4dfb9b841c11838) | 3 | +481 / −0 | 响应性研究推进至 R6-C5，新增多应用调度与恢复，性能收益尚待实测。 |
| [#48](https://github.com/tims-SP/Cavetto/pull/48) | 草案 | [c45495a](https://github.com/tims-SP/Cavetto/compare/09101cb373805296a5c1703001e9eceed81394f0...c45495a8eadcdec6802cbca46698fbe60d84f5d4) | 4 | +233 / −1 | R9 Core 六职责、C0–C6 与 K01–K14，属于候选产品路径。 |

## 下次复查

1. 重新解析 main 与各 PR head，按提交号检查差异。PR 标题、进度清单和合并状态要与实际落地提交相互核对。
2. 核对主干直接提交。除 PR 外，[Motion 实现](https://github.com/tims-SP/Cavetto/commit/b24a8baad97b25230aec86f3c5fcf765cb74bf79)、[Solid 优化](https://github.com/tims-SP/Cavetto/commit/83291b1b18a8f25faaa3d37bbc45bc91612826c0)、[调试与回放实现](https://github.com/tims-SP/Cavetto/commit/458246f02c300c06de0f7ef220243bf5b5fab0bd) 也影响今天的架构。
3. 当契约、入口或实现变化时，同步修改对应 Mermaid 文本。场景设计、软件实现、平台实测分别记录，缺失证据保留为空。
