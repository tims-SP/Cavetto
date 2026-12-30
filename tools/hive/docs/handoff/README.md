# Cavetto 永久交接入口

[最近一次交接 · 第 196 轮](2026-12-30/README.md#第-196-轮-linux-与-web-交接) · [第 195 轮](2026-12-30/README.md#第-195-轮-linux-与-web-交接) · [第 194 轮](2026-12-30/README.md#第-194-轮-linux-与-web-交接) · [第 193 轮](2026-12-30/README.md#第-193-轮-linux-与-web-交接) · [第 192 轮](2026-12-30/README.md#第-192-轮-linux-与-web-交接) · [第 191 轮](2026-12-30/README.md#第-187-至-191-轮-linux-与-web-接续) · [2026-12-30 第 186 轮](2026-12-30/README.md) · [2026-12-29 第 185 轮](2026-12-29/README.md) · [2026-12-28 第 49 轮及后续](2026-12-28/round49/README.md) · [第 47 轮](2026-12-28/round47/README.md) · [第 46 轮](2026-12-28/round46/README.md) · [第 34 轮](2026-12-28/README.md) · [上一轮 · 2026-12-25](2026-12-25/README.md) · [产品任务源](../../../../docs/product/catalog.json) · [蜂群操作](../../README.md) · [历史实验](../../flow/README.md) · [派工与复核清单](../checklist/README.md)

## 从全新环境接手

1. 先遵守根目录 [AGENTS.md](../../../../AGENTS.md)。查看工作区变更、远端分支、开放 PR 及其最新检查。上次接续分支为 [iterate/20261224-resume](https://github.com/tims-SP/Cavetto/tree/iterate/20261224-resume)。只看到默认分支时，先对照 [GitHub 开放 PR](https://github.com/tims-SP/Cavetto/pulls) 的源分支。若已合入或有明确后继，以最新目标为准。保护未提交内容，不自动切换有改动的工作区。
2. 缺少仓库时完整克隆。已有仓库用 `git fetch origin` 核对远端，浅克隆先补全历史。任务计划读取当前 **HEAD**，工作树中尚未提交的目录变化要另查。下列命令从空目录开始，已有检出可跳到仓库内的步骤。
3. 先做只读盘点。macOS 或 Linux 推荐 Python 3.12。无需旧电脑、原会话、数据库、模型授权或设备连接。

```sh
git clone --branch iterate/20261224-resume https://github.com/tims-SP/Cavetto.git
cd Cavetto
git status --short --branch
git rev-parse HEAD
cd tools/hive
./hive doctor
./hive flow plan --json
./hive flow plan --batches --ready
```

**读出结果**。以 `docs/product/catalog.json` 的 `/delivery/tasks` 为准。无法运行蜂群时，可以直接解析该数组，按 ID、状态、优先级、依赖、验收条件、限制和下一步逐项接续。对照最新 PR、实际实现和测试证据。任务有通过记录但未关闭时，先核对剩余验收条件。

- `ready` 是目录中可启动的项目，仍要检查设备、工具链和权限。`requires` 是直接前置，`blocked_by` 含传递依赖。`unlocks` 是该项完成后可解除最后一项依赖的后续任务。
- 报告当前分支、提交、产品待办数量、P0 失败、关键前置、需决策事项、测试覆盖和未决审查。打开最近交接的决策表，逐项检查是否已经解决。新队列中的 `decisions` 看不到旧机器的意见。
- 历史页的数字只描述当时的版本。若与当前计划不同，先查任务目录和提交差异。禁止根据旧快照回写最新状态。

## 接续执行

确认用户当前要求继续开发后，在 `tools/hive` 初始化或检查本机队列。先核对 Git 历史和 doctor 的基线。工具内置基线供蜂群使用，架构检查的 BASE 另取目标分支最新完整提交号。

```sh
./hive init
./hive flow status
./hive flow decisions
./hive flow frontier --groups 1 --width 25
./hive flow board
```

以上步骤只初始化、读取、预览和生成本地看板。已有队列先查有效租约、暂停原因、任务归属和版本，运行 `./hive flow verify` 校验已有回执。新机器没有旧回执时，零回执会使 verify 返回失败。按当前提交重新建组、补测，保留首次失败。不要导入历史索引当作通过凭证。

接续时先用[研发清单](../checklist/README.md)确认要交付的用户能力。可并行的业务域分别连续实现。先处理会推翻设计的风险，集中构建、调试、清理和独立验收。待审和缺少平台证据的候选保持未验状态。主控处理跨模块方向、不可逆变更和争议。

`25` 是共享起始预算。自动模式按可用 CPU、内存、进程余量和就绪需求双向调整，设备独占、外部配额和依赖会降低实际并发。启动前阅读[调度说明](../../flow/README.md)，核对本次授权、资源和停止条件。仅已授权的环境参与，不沿用历史临时授权。

## 如何维持交接

- 产品状态只改任务源并遵循[产品目录规则](../../../../docs/product/README.md)。每次交接增加日期目录，更新本页最上方入口。保留当时的候选、基线、分支关系、首败、复测范围、待审项和未决决策。已有项目规范、操作步骤和实验仅链接。
- 归档仅保留公开项目标识、测试名称、相对路径、分类、计数与摘要。逐项检查变更和 PR 正文。不要提交凭据、远端连接参数、私人标识、绝对路径、原始会话、模型输入输出、运行数据库、原始日志、环境文件或整机备份。
- 用无旧数据库的干净检出重跑以上盘点，对照目录的任务 ID 和依赖。再按 [AGENTS.md](../../../../AGENTS.md) 复核文档、架构与受影响功能。交接成功不表示达到合入或发布条件。
