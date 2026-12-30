> 历史记录 · 路径和提交对应当时的独立工作区。当前入口见[使用说明](../README.md)。

# Cavetto 本机开发蜂群 · 第一阶段

本轮结果（`RESULTS.md`） · 主候选补丁（`cavetto-phase1.patch`） · 任务定义（`tasks.py`） · 主候选验收回执（`runs/5cf8753a9fd7/combined-web/latest.json`）

这个目录独立于 Cavetto 源码，供本机复现、测试和复核 M1-CFG 修复。产品交付队列、Issue 和 PR 仍在原位置。主候选和重复实验使用不同的分支和证据目录。调度器按批运行，队列结束后退出。

## 从工作区根开始

```sh
cd Cavetto-pool/phase1
./init.sh status
./init.sh evidence
CAVETTO_TRIAL=autonomous ./init.sh status
./init.sh run --jobs 2
./init.sh assemble
```

- `status` 展示任务、状态、尝试次数、当前提交和分支或问题。SQLite 位于 `runs/<前12位基线>/queue.sqlite`。事件按 seq 排序。尝试次数包括编辑被驳回、复用和回放，不能当作模型计费次数。
- `run` 先检查交付检出和基线。只对新任务、可恢复任务或未满足验收的任务派工。已完成任务会校验分支和必要断言。可加 `--only android paths` 或 `--jobs 1`。两个开发席位之间没有共享工作树，审查与 Rust 构建各自串行。全批互斥。
- `assemble` 检查每个任务的基线、提交、文件范围、补丁摘要、专项测试及逐项复核意见，再按相同基线组装到本地分支。输出完整提交号，生成补丁并验证可应用性。组合变化需要新批次，旧分支不被强制重置。
- 已经核对过源码的主候选可用 `./init.sh verify 2d1cecda2e2a7f4501b6c27b09005942b6182b6f` 复验。该命令会执行候选中的构建脚本和测试，并再次调用模型，须先确认 SHA 和代码可信。它使用本机已有的 Chromium 测试版，入口在 `runs/5cf8753a9fd7/tools-bin/chromium`，只对本次验证设置 PATH。检查结果在 `combined-web/check-*/`，最近一轮在 `combined-web/latest.json`。退出码 2 只在确有待审行时进入逐项复核。失败和未完成都阻止交付。
- `./init.sh cleanup` 只移除本批已复核、检出干净、分支相符的单项工作树。证据、队列、本地分支保留。若出现未保存改动，调度器会停止并保留现场。
- 控制器回归测试可从当前目录执行 `(source ../../activate-cavetto.sh && python3 -B -m unittest -v test_phase1)`，不调用模型。

## 复跑和故障恢复

```sh
CAVETTO_TRIAL=next-check ./init.sh run --jobs 2
CAVETTO_TRIAL=next-check ./init.sh status
CAVETTO_TRIAL=next-check ./init.sh assemble
```

换一个未使用过的批次名会建立新的空队列，向本机配置的 MiniMax 服务发送必要代码片段、失败摘要或差异，产生新的调用费用。主队列优先复用原 Android 补丁，重复实验只提供已核对的回归测试，开发子代理依据失败日志生成生产代码编辑。Rust 均只允许复用已核对的原提交片段。不要把密钥和无关私有材料放进任务。

中断后用同一批次名执行 run。遇到 blocked，先查看对应任务的日志，原因消除后以 `--only 任务名 --retry-blocked` 显式再试，至多再尝试五轮。初次调试为复用被错误驳回的原始 JSON，还提供只对未产生候选的 blocked 路径任务有效的 `--only paths --retry-blocked --replay-round 1`。回放仍需通过当前校验、测试及独立复核。遇到模型服务失败、超时或无法裁决时停止该任务，不会自动改用其他服务。

## 如何增加真实任务

1. 核对目标分支、现有 PR、实际消费者及 AGENTS.md。新基线要重新采集影响、失败证据、候选来源和审查，已完成的回执不能迁移。先对照 `tasks.py` 明确目标、独占路径、最小上下文、必须复现的错误和固定测试命令。
2. 在 `engine.py` 为允许的修改定义可检查的约束。在 `swarm.py` 补充复用或编辑策略与验收条件。在 `test_phase1.py` 加正反例。最后将组装后的真实入口纳入 `verify.py`。本版只开放四个已核对的任务，不从任意 Issue 文本执行命令。
3. 先以一个任务验证，再并发独立文件。主控运行仓库 plan、audit 并保留失败记录。每轮使用新的只读 dsh-agent 会话，模型提交结构化编辑或复用决定。主控校验路径、原文和代码结构，代为写入，使用固定的测试入口。模型无法从输出指定任意命令。Python 专项测试在 macOS sandbox-exec 下运行，禁止网络和临时目录外的常规文件写入。这不构成完整虚拟机隔离。依赖安装、Rust、仓库审计和最终可信组装验证使用本机环境。
4. 失败日志、规则驳回和复核意见会进入后续开发请求。独立复核看实际差异及测试摘要，回执绑定 SHA 和补丁摘要。发现仍缺验收项时，下一次 run 重新打开相关任务，旧提交保留。整个过程不会推送、合入、发布、更新远端工单或自动批准合入。

<details>
<summary>展开历史试点和实验记录</summary>

# 历史试点记录

以下为早期独立工作区的运行方式，仅供研究。当前入口见使用说明（`../README.md`）。

基线 `c7f03c57ee2544b4e30fd52e4127451779ddf304`，对应交付队列 M1-CFG。这个目录在仓库外。回执是一次性分析记录。产品状态仍以原交付队列和原 Issue / PR 为准。

## 如何复用

从工作区根执行。只查看本轮结果可用前两条命令。调度依赖本机的 Python 3.12、Git 和已配置的 `~/.local/bin/dsh-agent`。每次新调用都会把问题、所选代码段和可能由 Harness 加载的项目指令发送给已配置的 MiniMax 服务，可能消耗额度。不要在任务中放入敏感内容。未启用后台任务。

```sh
cd Cavetto-pool
open report.html
python3 pool.py status
python3 -B -m unittest test_pool -v
```

换任务时，以 `cfg.tsv` 为例另建一次性清单。每行用空白隔开平台、仓库相对路径、起行、末行和问题。每个问题只取一个可独立判断的事实，最多 100 行和 6200 字符。改基线时先复查行号。使用已知的完整提交号锁定版本。以下命令针对本轮。已经引用匹配的项目会跳过。

```sh
BASE=c7f03c57ee2544b4e30fd52e4127451779ddf304
python3 pool.py plan --base "$BASE" --topic M1-CFG --file cfg.tsv
python3 pool.py run --base "$BASE" --topic M1-CFG --file cfg.tsv --jobs 6 --limit 48
python3 pool.py status --base "$BASE" --topic M1-CFG --file cfg.tsv
```

要重试已检查过的失败项，在 run 后追加 `--retry --jobs 2 --limit 2` 并去掉原有同名参数。重试和未执行的项目按原顺序共同占用本批名额。先确认限流已解除。认证或额度阻断会记为 blocked，解决后需先把对应的编号 JSON 移到备份位置。生成新一轮离线报告可执行 `python3 report.py runs/对应的目录名`。目录名由 plan 或 status 打印。

## 开发流程

1. 主代理从现有交付队列挑一条主线，固定 SHA，核对问题和已有候选。在开发和正式复核前按仓库 AGENTS.md 做 plan、audit 和影响分析。这个小工具只分派只读摘录分析，不能取代仓库检查。
2. 第一批只做相互独立的任务。带上明确问题和最小上下文。等待上游接口确定的任务留到下一批。同一问题不派多份相同调查。优先用构建命令或确定性脚本回答可以直接测的问题。
3. 调度器用标准输入调用本地只读代理。按基线和任务内容隔离结果、持久化回执、全局互斥。模型输出绝不直接执行。发现超时、可识别的限流、进程失败或配额阻断，会暂停新派发，收集已启动的任务。只统计外层进程，无法精确观测代理内部的请求或重试。
4. cited 只表示 JSON 合规且源码中存在返回的引文。check 表示引文未匹配，format 表示格式未通过。主代理按根因、路径、候选提交去重，再核对上下文。比如 06 和 17 可一起复核，19 的条件推断有误。
5. 同一文件同时只有一个写入方。主代理在独立工作树复现问题，补失败用例，再实现最小改动，运行专项测试和真实入口。优先复用已有补丁。耗资源的 Rust、Gradle 或 Xcode 构建在这台机器上先串行。
6. 独立复核绑定准确的基线与候选。重新组装后复跑仓库规定的完整检查。通过后再更新原 PR、Issue 和交付队列。工具不会写入仓库、合并或关闭任何任务。

## 试点结果的用法

从 4 至 6 并发起步。没有重型构建、未触发限流且审查能跟上时，短任务可试 8 并发。出现限流先停，恢复后减半。不要把每分钟任务回执数当成 API 的 RPM。每轮记录复现成功的独立问题数、已验收补丁数、重复建议、返工与总耗时。优先比较相同难度任务的有效产出。

48 项首轮调度批次合计 210.64 秒，46 项引文匹配，2 项重试耗时 16.03 秒。不同档位的任务不同。时间不含批次间人工检查、调度前准备与本地验证。另做了单次预探测和一次独立补丁复核。本次没有测 48 个进程同时驻留，也没有为账户限额作保证。

## 补丁验收边界

第 03 项复现见 before.log，红灯测试见 red.log。补丁修正 macOS 上 NDK 的工具链目录。22 个相关测试见 green.log。after.log 记录修正路径后仍缺 Rust x86_64 目标，安装该标准库后双 ABI 预检通过，见 after-both.log。before-audit.log 和 after-audit.log 只覆盖本轮架构检查。尚无实际 APK 构建、设备运行或合入验收。可在干净的交付分支执行以下只读检查。

```sh
git -C ../Cavetto-delivery apply --check "$PWD/android-macos.patch"
```

</details>
