# 12 月 29 日 Linux、Web 与 Hive 交接

[接手步骤](../README.md) · [研发清单](../../checklist/README.md) · [交付队列](../../../../../docs/product/catalog.json#/delivery) · [上次交接](../2026-12-28/round49/README.md)

2026-12-29 18:09 UTC 核对 [PR #192](https://github.com/tims-SP/Cavetto/pull/192) 时，草稿分支 `iterate/20261224-resume` 指向 `3b5457f7`，目标为 `main`，尚未合入。接手时以远端最新提交为准。

## 本批统一验收

- `c33eed3606e4456c9e3775a98ce6bb341e677f4f` 至 `d7c3cf6fb3eaa2ed36acb445fff6ba8122ac9875` 已推送。11 项架构待审均有独立结论，暂存板旧点击的回归断言保留并通过。该版 [Core](https://github.com/tims-SP/Cavetto/actions/runs/52573495212)、[基线](https://github.com/tims-SP/Cavetto/actions/runs/52573495163)、[性能](https://github.com/tims-SP/Cavetto/actions/runs/52573495246)和[目录](https://github.com/tims-SP/Cavetto/actions/runs/52573495189)通过。运行平台限 Linux 和 Web。另在本机核对了 Linux 两种发行包内的可执行文件和九个内置应用的构建输入。
- 后续推送至 `3b5457f7026a1b9325819b0696ac28f1ece5a7e4`。操作表不再调用已撤回的关闭回调，暂存板取消另存为时保留原按钮焦点。固定宿主和 Files 仅替换暂存板后，X11 的 Esc 与取消按钮两条路径均恢复焦点。该对照仅隔离应用变化。集中架构检查与审计均退出 0，独立复核未发现新增阻断。该版 CI 请按提交另查。
- 从 `57c9eb59` 的三批收件记录复算，88 组中 62 组沿用前次回执，26 组因输入变化重新复核，无缺失或首次入选的组。23 组在代码里找到现有保护，Apps、工作区列表和 Settings 用编译产物补查。Reader 正常更新会递增修订号，私自替换同一修订号下的文章顺序不在该结论内。新环境没有旧收件记录时，按当前提交重建清单。
- `3b5457f7` 的 Chromium 静态站复用已核对输入的 WASM。18 组中 16 组通过，含 OPFS 和 IndexedDB 的重复保存、旧画面编辑后手动重试、图片副本恢复、撤权再授权和导出，另有阅读进度和 7 组本机回环 WebDAV。外部提供方另验。
- **保留两次快速操作失败。** 在 [Books 浏览器驱动](../../../../../tools/e2e/run-web-books.py)使用 `--rapid --sharing --faults --trace-input`。IndexedDB 输入笔记后点击保存，OPFS 输入查询后点击查找，两次都使用过期的画面修订号，均未执行。按[场景与宿主契约](../../../../../docs/specs/scene-and-host.md)，普通点击不能沿用连续编辑的例外。不要自动重放旧点击。
- `367a2b23e609caebfb1f58f6ae9c680c948d1fc9` 修正上一条高亮成功提示和当前未保存笔记并存的问题。[编译包测试](../../../../../tests/ts/run-books-export.ts)的新增断言在原版失败，修改后通过。静态站只改变 Books 的应用脚本，构建清单另有差异。`--stale-edit --sharing --faults --trace-input` 在两种存储各通过 47 步，验证草稿、警告、明确重试及重开。该结果不代表快速操作首试通过。下一步对最终组装版本复核 Linux 安装、Web Preview、静态站和相关回归。

## 当日早期批次

| 范围 | 基线 | 候选 |
| --- | --- | --- |
| 输入、阅读与媒体 | `02856e86deb2b331b8eade93468dcfd99f03c0b9` | `23bc942643186b4d5b1665cf8df4d25e207855f5` |
| 图库、Worker 与派工 | `23bc942643186b4d5b1665cf8df4d25e207855f5` | `b4e3123dd8549169c5d946426974d6c132c1ff6d` |
| 引擎取消、Node 兼容与派工覆盖 | `b4e3123dd8549169c5d946426974d6c132c1ff6d` | `bb171b7a9260743ed6cbdf91cb62c90b6fcf138d` |

第三批连同交接记录推送至 `d698aedeff30e6777d26fb0d980de810ef1e0a22`。此后依次推送了以下改动。

| 变更 | 推送版本 |
| --- | --- |
| Books 重复保存、Web 试用清理与 Node 解码 | `cfb7c64e9de65030051eb96d713ae8b2fef7e3f9` |
| Node 视图和 Blob、图库与 Hive | `28df18d1d27c93bc67361064d7ddcae17142e7b9` |
| 性能基线校验、应用存储和 Blob | `be7e648859f00d2f0e91dad05ad7b7464ab96ad7` |
| Reader 选区、Books 保存、Node 对照、Hive 与 Linux 调度测试 | `c33eed3606e4456c9e3775a98ce6bb341e677f4f` |

## 已复核的范围

- 第一批修正标签页及选项命名、日历的跨网格焦点和范围选择、图库收藏与标签、同名书和孤立草稿、Reader 导入超时重试、无声视频重播。在 `cddcdb34` 上，图片导入用例因辅助函数作用域错误中断，在 `23bc9426` 修正。Chromium 运行正式 Web 站点，图库复制在 OPFS 和 IndexedDB 各通过 39 项，阅读进度 45 项，OPML 各 10 项。Books 在 OPFS 通过旧画面编辑 11 项，在 IndexedDB 通过快速编辑、共享与故障 47 项。另覆盖章节搜索和单帧无声重播。站点复用核过输入和摘要的 `2af9364a` 引擎，未本地重编 WASM。
- 第一批 17 项待审均已逐项独立复核。该提交的 [目录](https://github.com/tims-SP/Cavetto/actions/runs/52527676436)、[Core](https://github.com/tims-SP/Cavetto/actions/runs/52527676447)、[性能](https://github.com/tims-SP/Cavetto/actions/runs/52527676413)和[运行时](https://github.com/tims-SP/Cavetto/actions/runs/52527676412)检查通过。性能作业实际覆盖 Linux 和 Web。Windows、macOS、Android、iOS 仍缺对应实机证据。
- 第二批将清空操作绑定到展示时的筛选，集合变化或重新选择时撤销旧删除确认。Worker 保留空字符串异常的失败语义，WASI 输出按片段单次扫描。Hive 缩小历史比对范围，补齐列表来源和 Books 调用关系。干净构建、Web 测试和本地静态站 WASI 存储冒烟通过。独立复核比对 589 组 Worker 输入与 36 组历史筛选，组装检查和审计均通过。该批远端检查当时仍在运行。
- **保留首败**。第二批图库在两种存储各通过 39 项，Books 在 OPFS 的旧画面编辑通过。在 IndexedDB 两次组合运行 `--rapid --sharing --faults` 均遇编辑后的旧场景点击拒绝。去掉快速输入条件后通过 47 项。在相同站点上用 `4018c731` 的 `--trace-input --stale-edit` 复核，搜索和保存分别拒绝第 6、13 版的旧点击，新画面上重新点击第 7、14 版成功。旧点击没有重放。后续需要单独验证组合快速路径。

## 证据边界和下一步

- 独立 Linux 快照 `4928fbdeb425204fff88b81f552f648cd5ada3bc` 不在上述候选的祖先链。首次解包因空间不足失败，保留可执行文件后恢复打包，核对归档与 deb 内程序一致。Xvfb 与嵌套 Wayland 各有 11、13 帧输入及绘制，视频各 9 帧，覆盖从第 10 秒恢复至结束。音频使用空输出。远程保存只核对了 15 帧拒绝路径，未连接外部提供方。需在拟交付版本补真实设备、权限及授权保存验证。
- 第三批修正 Command 选项重名、最后一个等待者离开时的引擎下载取消、已转移缓冲区的解码与二进制输入。Node 24.24.0 参考对照已过。原快照的审查与对照不能代替后续版本的验收。
- `be7e6488` 上 Linux 的 `sibling_budget` 曾耗时 1,235 毫秒。模拟磁盘同步延迟出现相似结果，尚未证实唯一成因。后续为该测试隔离了临时存储。`c33eed36` 的 [Core](https://github.com/tims-SP/Cavetto/actions/runs/52559467124)、[运行时](https://github.com/tims-SP/Cavetto/actions/runs/52559467154)、[目录](https://github.com/tims-SP/Cavetto/actions/runs/52559467177)和[性能](https://github.com/tims-SP/Cavetto/actions/runs/52559467138)作业通过。
- `c33eed36` 本地静态站复用核过输入的 `2af9364a` 引擎。Chromium 阅读进度通过 45 项，Books 重复保存分别在 OPFS、IndexedDB 通过 12 项。重复保存与上面的快速组合场景分别计证。

## 本轮批量实现

- 以 `c33eed36` 为基线，交接前代码快照为 `409604c978443ca368b3e52de386c5435abbd23d`。覆盖书摘和笔记容量、WebDAV 与文件选择取消、媒体切换与末帧、焦点与旧操作、滑块精度、图像恢复、场景增量更新、分享反馈、Linux 打包和 Hive 调度。初审在 `ff87bddc` 发现批注超出容量时拒绝保存却仍显示旧成功提示，后续在 `57c9eb59` 修正。
- `1b4861ce521161f55516a01bd84f71ccaa3d395d` 首次集中运行 `npm run ci` 时，暂存板的旧点击跳过书摘中间一段。共享按钮在读取原段落前就刷新了状态，独立复核阻断该版本。`7443b49127366826cc1971a1406f95f5043e01c6` 将提前刷新限定在工作区。暂存板、Shell、视频选择和类型检查已通过定向复测。后续组装结果见[本批统一验收](#本批统一验收)。
- 按[调度说明](../../../flow/README.md)重建目录。交付队列 74 项中 21 项已验证。剩余 53 项全部派发并收到回执，其中 29 项没有前置阻塞、24 项有依赖。按 `57c9eb59` 核对，23 项拆为 88 个实施组，另 29 项开展前置核查，1 项单独复核。实施建议、已落地代码和产品验收分别计数。
- `M1-CI` 保留先前验收失败，`M1-CFG` 和 `M5-OWNERSHIP` 待验证，`M5-SERVER` 和 `M1-RUNE-MOTION-RFC` 待决策，`M1-SECRETS` 尚缺实施范围。一次 CI 通过不能关闭整个目标。
- 对最终组装提交统一执行架构检查、独立复核、集中构建和回归。以同版 Linux、Web 真实输入和绘制证据核对结果，记录首败、修复及复测版本。其他平台与用户验收按实际证据分别登记。
- 第 130、131 轮分别基于 `b4e3123d`、`8fbfe24a`。每轮复用 80 个未变化的组，实际各取回 5 份提案，均有 1 份受阻。两轮预检分别耗时约 57 和 27 秒，负载和调度时机均有差异。按[调度说明](../../../flow/README.md)重建当前差量，区分提案、落地与产品验收。

## 第 185 轮 Linux 与 Web 接续开发

- [PR #192](https://github.com/tims-SP/Cavetto/pull/192) 与 `main` 的共同祖先为 `06c683d5b2e7e628d6582427ea515df46adc8e38`。核对时 `main` 为 `a8dfab2793767ddba0f73456993a6bc7d97e17c5`，另有一笔修改三份文档的批量开发流程说明。
- 积压的 61 笔已从 `2cf04379` 推送至 `89380ae1`，又推送 59 笔至 `848339e47ca1b0f489e29806b7a099b75c83e1f5`。用户授权本轮主控小步提交，核对远端后小步普通推送，仅限 `tims-SP/Cavetto` 的 `iterate/20261224-resume` 和 Linux、Web 工作，只做源码和构建检查。未授权其他仓库或分支推送、自动推送、实测或合入。接手时重新核对授权。
- Rune 从 `a0fe85fd` 经 `e8fb89df` 固定到 `5db734e2`。改动覆盖输入与渲染、文件定位、图片筛选、阅读与书摘、视频、暂存板、应用升级及 Web 离线与重试提示。此前 53 项未关闭任务中有 48 项关联 Linux 或 Web，目录未销项。
- `4b648237` 的治理与产品混合检查触发 `GOV`。保留分支原序，另拆治理候选 `dea8ac07`、`fb259cda`，各 7 个文件、5 条提示均完成独立静态复核。产品候选 `a1187c45` 和 `5fcb0c93` 的复核先后发现 Reader 退役回调和代理对象格式化问题，均已修复。
- 与 `848339e4` 同树的产品候选 `a8f237f6` 以 `fb259cda` 为基准，涉及 39 个文件。集中检查扫描 1,668 个文件，无硬错误，28 条提示均有独立结论。末次核对 13 组原补丁、上下文与回执，重审 Web 站点组。Linux 桌面入口在 `92414a12` 通过编译检查。Web Preview 和 static-web 的 WASM 目标在 `c2727591` 通过 `cargo check`，此后仅改站点提示和工具层 TypeScript。`848339e4` 的类型检查、九个应用包和 Web 脚本检查通过。
- 保留 Books 快速操作首败。首次点击仍可能被拒绝，本轮末笔只改重试提示。以上结论仅限源码和构建，未做运行或渲染实测，`M1-CI` 未关闭，未正式验收。
