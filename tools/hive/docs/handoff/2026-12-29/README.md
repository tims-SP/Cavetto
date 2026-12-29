# 12 月 29 日 Linux、Web 与 Hive 交接

[接手步骤](../README.md) · [研发清单](../../checklist/README.md) · [交付队列](../../../../../docs/product/catalog.json#/delivery) · [上次交接](../2026-12-28/round49/README.md)

2026-12-29 13:48 UTC 核对 [PR #192](https://github.com/tims-SP/Cavetto/pull/192) 时，草稿分支 `iterate/20261224-resume` 与 PR 同指下表第二批。目标为 `main`，尚未合入。第三批为后续本地代码快照，结论分开记录。

| 范围 | 基线 | 候选 |
| --- | --- | --- |
| 输入、阅读与媒体 | `02856e86deb2b331b8eade93468dcfd99f03c0b9` | `23bc942643186b4d5b1665cf8df4d25e207855f5` |
| 图库、Worker 与派工 | `23bc942643186b4d5b1665cf8df4d25e207855f5` | `b4e3123dd8549169c5d946426974d6c132c1ff6d` |
| 引擎取消、Node 兼容与派工覆盖 | `b4e3123dd8549169c5d946426974d6c132c1ff6d` | `bb171b7a9260743ed6cbdf91cb62c90b6fcf138d` |

## 已复核的范围

- 第一批修正标签页及选项命名、日历的跨网格焦点和范围选择、图库收藏与标签、同名书和孤立草稿、Reader 导入超时重试、无声视频重播。在 `cddcdb34` 上，图片导入用例因辅助函数作用域错误中断，在 `23bc9426` 修正。Chromium 运行正式 Web 站点，图库复制在 OPFS 和 IndexedDB 各通过 39 项，阅读进度 45 项，OPML 各 10 项。Books 在 OPFS 通过旧画面编辑 11 项，在 IndexedDB 通过快速编辑、共享与故障 47 项。另覆盖章节搜索和单帧无声重播。站点复用核过输入和摘要的 `2af9364a` 引擎，未本地重编 WASM。
- 第一批 17 项待审均已逐项独立复核。该提交的 [目录](https://github.com/tims-SP/Cavetto/actions/runs/52527676436)、[Core](https://github.com/tims-SP/Cavetto/actions/runs/52527676447)、[性能](https://github.com/tims-SP/Cavetto/actions/runs/52527676413)和[运行时](https://github.com/tims-SP/Cavetto/actions/runs/52527676412)检查通过。性能作业实际覆盖 Linux 和 Web。Windows、macOS、Android、iOS 仍缺对应实机证据。
- 第二批将清空操作绑定到展示时的筛选，集合变化或重新选择时撤销旧删除确认。Worker 保留空字符串异常的失败语义，WASI 输出按片段单次扫描。Hive 缩小历史比对范围，补齐列表来源和 Books 调用关系。干净构建、Web 测试和本地静态站 WASI 存储冒烟通过。独立复核比对 589 组 Worker 输入与 36 组历史筛选，组装检查和审计均通过。该批远端检查当时仍在运行。
- **保留首败**。第二批图库在两种存储各通过 39 项，Books 在 OPFS 的旧画面编辑通过。在 IndexedDB 两次组合运行 `--rapid --sharing --faults` 均遇编辑后的旧场景点击拒绝。去掉快速输入条件后通过 47 项。在相同站点上用 `4018c731` 的 `--trace-input --stale-edit` 复核，搜索和保存分别拒绝第 6、13 版的旧点击，新画面上重新点击第 7、14 版成功。旧点击没有重放。组合快速路径仍待解决。

## 证据边界和下一步

- 独立 Linux 快照 `4928fbdeb425204fff88b81f552f648cd5ada3bc` 不在上述候选的祖先链。首次解包因空间不足失败，保留可执行文件后恢复打包，核对归档与 deb 内程序一致。Xvfb 与嵌套 Wayland 各有 11、13 帧输入及绘制，视频各 9 帧，覆盖从第 10 秒恢复至结束。音频使用空输出。远程保存只核对了 15 帧拒绝路径，未连接外部提供方。需在拟交付版本补真实设备、权限及授权保存验证。
- 第三批修正 Command 选项重名、最后一个等待者离开时的引擎下载取消、已转移缓冲区的解码与二进制输入。Node 24.24.0 参考对照已过。尚需同版 SpiderMonkey、集中构建、独立复核及干净 CI。初审列出 5 项 Node 契约变更及 1 项 Books 断言变更，需在最终组装提交上重新裁决。
- 交付队列 74 项中 21 项已验证。其余 53 项有 29 项无前置阻塞、24 项等依赖。第三批的 Hive 计划覆盖 23 项、87 个实施组。另有 `M1-CI` 验收失败，`M1-CFG` 和 `M5-OWNERSHIP` 待验证，`M5-SERVER` 和 `M1-RUNE-MOTION-RFC` 待分析，`M1-SECRETS` 尚未登记实施范围。一次 CI 通过不能关闭整项目标。
- 第 130、131 轮分别基于 `b4e3123d`、`8fbfe24a`。每轮复用 80 个未变化的组，实际各取回 5 份提案，均有 1 份受阻。两轮预检分别耗时约 57 和 27 秒，负载和调度时机均有差异。按[调度说明](../../../flow/README.md)重建当前差量，区分提案、落地与产品验收。
