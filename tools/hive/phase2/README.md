> 历史记录 · 路径和提交对应当时的独立工作区。当前入口见[使用说明](../README.md)。

# Cavetto 蜂群 · 三阶段运行手册

交互看板（`../board.html`） · 自迭代记录（`RESULTS.md`） · 主队列回执（`runs/wave-main-e3a2f15b3d/result.json`） · 复跑回执（`runs/wave-phase2-live-e3a2f15b3d/result.json`）

本机入口是 `Cavetto-pool/hive`。代码与临时回执保存在产品仓库外。每批执行至队列收束后退出。GitHub 使用 2026-12-24 04:18 的只读快照（`github.json`）。没有后台常驻服务，未启用自动推送、合并、发布或关闭工单。

## 日常操作

在共享工作区根目录执行。依赖本机已有的激活脚本、Git、Python 虚拟环境和工具链。任务基线由 tasks.py（`../phase1/tasks.py`） 固定。

```sh
cd Cavetto-pool
./hive plan
./hive status
./hive test
./hive evidence
./hive board
open board.html
```

- `plan` 读取干净交付分支中的产品目录，按显式 source 引用关联快照，计算传递依赖及继承优先级。待办中先排无需等待前置的任务，再按有效优先级、验收失败和下游影响排序。产品队列仍是唯一交付依据。更新 GitHub 快照时仅保留当前仓库公开任务编号、类型、标题、更新时间与链接，更新 asof 后再 plan。
- `test` 离线运行三组控制器单测、策略验收和 48 份源码回执重放。首次没有回执时需要先 run。`evidence` 只审验本地提交、补丁及证据链。`board` 重建本次实验的离线看板。看板绑定 gen1 和 phase2-live。后续批次看 status 和对应 SQLite。
- `run` 依次运行取证、任务分工、代码生成、测试与复核、交接。已有结果会复用。涉及新派工时会调用本机 MiniMax 上的 DeepSeek，发送必要代码摘录与失败摘要并消耗额度。请勿把敏感信息放入派工内容。

```sh
./hive run
CAVETTO_TRIAL=phase2-live ./hive evidence
CAVETTO_TRIAL=phase2-live ./hive status
```

对本次四项真实任务做一次新的隔离开发可使用未用过的批次名。新批次复用同一 SHA 的合格取证，独立生成开发候选。整个开发阶段由控制器管理工作树与写入，模型会话只读。

```sh
CAVETTO_TRIAL=next-dev ./hive run
CAVETTO_TRIAL=next-dev ./hive status
```

如需恢复被阻塞的批次，核对失败记录和环境后执行 `CAVETTO_TRIAL=next-dev ./hive run --retry`。进程意外退出后，同一命令恢复未完成节点。任务有依赖或共用资源时等待。审查至多一项，开发至多两项，Rust 构建串行。文件改动不在保存的检查点时保留现场。限流或供应商失败会暂停外层新派工，已开始的任务会收尾。没有跨批次无限重试。

新候选组装后先看完整差异，再用 `CAVETTO_TRIAL=next-dev ./hive verify 完整提交号`。这一步会在本机执行受信任候选里的脚本，并重新调用模型复核。一次通过只说明该 SHA 对应的本地证据成立。检查完可运行 `CAVETTO_TRIAL=next-dev ./hive cleanup` 移除已交付的干净单项工作树。组合工作树、日志和分支单独保留。

## 自迭代

```sh
./hive improve next-policy
./hive release next-policy
```

第一条命令建立新一代，隔离回放验收样本，无失败的函数不发起模型调用。第二条只核对候选、打印预期版本摘要。稳定版本无需切换。若出现回归，核对该代的 original.py、change.patch、checks 和 review 回执，确认变更范围后用 `./hive release next-policy --digest 完整目标摘要` 切换。正常使用不要重复使用已切换过的代名。

- 只允许修改 引用解析（`../pool.py`） 的 parse、复核校验（`../phase1/swarm.py`） 的 valid_review 和 席位选择（`policy.py`） 的 pick 三个函数。开发代理不能修改验收、执行权限、测试命令、模型配置或版本切换代码。新需求由主控维护验收和允许范围。
- 开发控制器（`evolve.py`） 检查函数语法树、签名和纯函数约束，隔离执行 验收样本（`contracts.py`）。真实测试错误反馈给后续开发调用，每次开发至多三轮提案。复核使用单独模型调用，要求返修时可追加一次修复及再审。只有结果和完整文件摘要一致才进入版本切换检查。
- 外层切换器（`release.py`） 复核完整前后版本，排他锁保护下逐文件原子替换，保留事务记录。切换后单测或交接证据检查失败会恢复原文件。意外退出时用原批次和原摘要继续。手动回退可先用 `--rollback` 读取反向摘要，再加 `--digest` 发起受检回退。不符合当前回归门槛的旧版会被拒绝。
- macOS sandbox-exec 限制模型生成的函数测试进程。语法树和沙箱不能替代可信代码审查，版本启用始终需要外层明确选择准确摘要。

## 能力边界

48 个逻辑席位按 8 个工单整理、12 个源码调查、12 个开发、8 个测试、6 个复核、2 个集成分配。调度器（`scheduler.py`） 根据依赖、冲突和空闲容量逐项发放，单个批次使用最多 6 个活动工作线程。只读查询池最多并发 6 个外层模型进程。本机没有测试 48 个模型同时运行。工单映射、验证和证据重放等确定性任务不消耗模型调用。

当前授权可写任务为 M1-CFG 的四个已核对模板。其他功能和工单在看板中用于排序，新增写入任务需核实适用 AGENTS、真实基线失败、文件范围、允许编辑及验收。改基线需更新任务定义、取证区间、已有补丁来源和验收条件，不能迁移旧审核结论。工作流不会把任意远端文本直接执行为命令。
