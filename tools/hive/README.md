# Cavetto 蜂群

**换机或新会话先读[永久交接入口](docs/handoff/README.md)**。无需旧队列或模型凭据即可读取产品待办、分支关系和历史验收范围。

在当前 Cavetto 工作区内按业务域批量实现，按风险安排验证，集中调试并独立验收。队列使用 SQLite 持久化。下面的离线演示不需要 API 密钥、模型服务、Docker 或已有数据库。

[一页清单](docs/checklist/README.md) · [经验与派工模板](docs/README.md) · [调度操作与历史记录](flow/README.md) · [产品工程约定](../../AGENTS.md)

## 第一次运行

在 macOS 或 Linux 上用 Git 完整克隆此分支。使用 Python 3.12，确保命令 `python3` 指向该版本。在仓库根目录执行以下命令。

```sh
cd tools/hive
./hive demo
./hive doctor
./hive init
./hive flow status
./hive flow plan --batches --ready
./hive flow board
```

- `demo` 在临时队列内拆分任务，依次完成模拟构建、验证和独立复核。重新打开数据库后应显示 `0 replayed`。这一步只测试调度。
- `doctor` 列出当前提交、基线、工具和队列状态。它不登录供应商，也不探测容器。
- `init` 创建本机工作目录和数据库。重复运行保留已登记的工作。上述命令只预览计划，不调用模型，不启动后台进程。用浏览器打开当前目录生成的 `flow-board.html`。
- 新队列没有回执时，`./hive flow verify` 会以失败状态报告零份证据。完成真实任务后再用它校验。完整性检查不代表产品已验收。

## 离线回归

```sh
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
./hive test
```

启动器会优先使用该虚拟环境。安装依赖需要可用的软件包来源，回归测试本身不调用模型。浏览器专项还需要 Playwright 和 Chromium。产品验收沿用仓库的 Node、npm、Rust 和系统依赖，见[项目说明](../../README.md)。

## 从完整用户流程派工

先读[研发清单](docs/checklist/README.md)。从同一提交的产品目录按功能、依赖和风险组织实施。明确验收条件后连续实现，集中构建、调试和清理，最终由独立复核者检查实际版本及其证据。已知问题先复现，重大不确定性先验证关键路径。用户目标或公共契约发生冲突时再交主控。

```sh
./hive flow plan --batches
./hive flow plan --batches --ready --json
```

计划只读。分组提供交接范围，实施者仍要对照共享写入位置和实际可用环境。已有回归入口用于安排组装后的验证。缺入口的范围保留原验收条件。测试组宽度、租约数、提案数都不决定实施批次的大小。

[连续实施同一批生产功能](flow/README.md#连续实施同一批生产功能)可用 `flow queue 批次名 --develop` 登记就绪主题。用 `flow live` 按当前余量调度，用 `flow proposals` 核对待组装的改动。批次名使用小写字母、数字、点、横线或下划线，以字母或数字开头。实施不触发逐项验收。

## 按风险接续本地检查

以下命令会登记新的测试和复核配对，并只执行本地测试。它需要准备好产品依赖和所选平台。需要 Linux 补验的主题使用下文所述容器。

```sh
./hive flow frontier --run-local --workers 25 --groups 1 --width 25 --seconds 900 --board
```

- 重跑同一命令会先找同一版本、范围和并发设置相容的未完成批次。暂停的批次保持暂停。输出中的 `fields` 记录选中的本地批次，`reviews` 给出配对的复核名。经授权可用 `./hive flow live --pending-reviews 1 --board` 接续一组同版复核。没有执行本地批次时 `local` 为 `null`，退出码为 2。检查 `reserved`、`held`、`unregistered` 和 `capacity` 判断原因。
- `--workers` 限制每组本地并发，默认最多 5。全局租约和独占资源仍然生效。状态页的历史租约峰值包含本地任务，模型调用峰值按已记录的实际调用区间单独计算。
- `./hive doctor` 显示私有工作树根目录。调度器在仓库外准备副本，避免影响产品架构与文档检查。旧版若在 `iteration/verified/` 存有独立工作树，停机后核对 `git worktree list` 和当前提交，再逐个使用 `git worktree move` 迁移到新目录并保留原名。不要直接删除带改动的目录。

## 在当前会话里继续工作

可以将下面的任务直接交给主控。

> 先读 tools/hive/README.md 和经验手册。检查产品版本、当前改动、队列、已有回执和未解决的裁决。按风险、关键路径和能解除的实际阻塞排序。每个任务写明交付结果、允许改动的范围、公共契约、前置条件和可运行验收。保留首次失败，争议用反例裁决。只在目标、公共契约、资源预算或重大冲突需要判断时升级。汇报已验收的用户能力、版本和仍缺的证据。

1. 在产品工作树中核对 `git status --short --branch`、`./hive flow decisions` 和预览结果。先看能解除阻塞的任务。共享起始预算见 `capacity.json`，默认 25，包含本地验收。获准使用模型通道后，[`live --auto N`](flow/README.md#自主接续当前候选) 默认按 CPU、内存和进程余量调节并发，可低于起始值。指定 `--no-auto-capacity` 可选择固定预算。手动改预算前先让在途工作结束。
2. 仅在授权所选模型处理本批源码片段和测试材料后执行。模型调用可能消耗额度。默认使用 OpenCode Go 的 DeepSeek 模型，在交互式终端提示时输入临时凭据。
3. 默认通道依赖本机的 `~/.local/bin/dsh-agent`、`~/.local/bin/dsh` 和 `~/.local/share/dsh-runtime`。Linux 专项要求名为 `cavetto-p0` 的预备容器，内有 `/next`、与当前锁文件匹配的依赖、Rust 离线工具链和桌面测试环境。容器与供应商授权均需另备。前台退出后不会自动重启。

```sh
./hive flow live --frontier 1 --width 25 --workers 25 --seconds 900 --board
```

`--seconds` 限制领取新工作的时长，在途工作仍会等待返回。`--width` 是用例分组目标。历史方案绑定原始本地提交，不能将远端等内容版本的旧回执直接用于新版本。新提交请从 `frontier` 建立新批次，并按项目要求复核基线。

### 按目标分支接续回归

跨环境接续时，按[交接说明](docs/handoff/README.md)核对并更新远端跟踪分支。在启动回归和配对复核的终端中固定目标分支的完整提交号，例如下列命令适用于已核实的接续分支。

```sh
export CAVETTO_HIVE_ARCH_BASE="$(git rev-parse --verify refs/remotes/origin/iterate/20261224-resume)"
```

该设置只改变回归和复核的架构差异范围。提交必须是本地已获取的 origin 分支顶端，且严格早于候选并属于其历史。队列仍按 `iteration/current-sha` 绑定历史。未设置时沿用原基线。恢复时需核对回执中的 `architecture_base`，目标推进后应重新组装候选并重新检查。

### 使用 Codex CLI 子代理

在运行 Hive 的同一 Linux 或 macOS 用户环境完成登录。Windows 主机需在 WSL 内安装并登录 Linux 版 Codex CLI，Hive 依赖 POSIX 文件锁和进程组。请在交互终端打开 CLI 返回的官方链接，验证码和凭据不写入仓库。

```sh
export CAVETTO_HIVE_PROVIDER=codex
codex login --device-auth
./hive doctor
./hive flow probe
./hive flow status
```

默认使用 CLI 选定的模型，回执标记为 `codex-cli-default`。要固定模型，在运行前设置 `CAVETTO_CODEX_MODEL`。用同一环境运行上面的 `flow live`。连接检查只发送固定的 JSON 请求，实际派工前会再检查一次。失败时保留待办并遵守共享退避，不自动改用其他通道。

恢复多组工作时，可先运行 `./hive flow frontier --auto --groups 4 --workers 25` 预览，再用 `./hive flow live --auto 4 --workers 25 --board` [接续当前候选](flow/README.md#自主接续当前候选)。已就绪的配对复核、未完成回归和新增批次共用本轮组数和全局并发额度。

需要本轮汇总时，在 `live --auto` 命令加上 `--throughput`。退出前的 `throughput` 行按[执行效率](flow/README.md#查同一提交的执行效率)的 JSON 格式统计正式接入的所有批次，包含回补和配对复核。续跑时统计这些批次在队列中已有的全部记录。若实际接入与正式选择不符或无法读取指定范围，命令输出 `throughput unavailable` 并返回非零状态，不会扩大到同一提交的其他批次。汇总不会重跑任务或改产品状态。

用 `./hive flow throughput --revision "$SHA" --json` 查看一个完整提交的 `codex_tokens`。可重复指定 `--run 组名`。仅统计本地 `iteration/usage.jsonl` 可读的调用记录。按提交与组名的摘要归属调用，重试逐次计量。旧记录缺少归属时不按路径或时间猜测。全局观察窗口的 `flow status --json` 在 `timing.codex_tokens` 中包含未分组的 Codex 调用。

`measured` 是取得完整计数的次数，`missing` 是有调用记录但缺少可靠计数的次数。`totals` 只合计实测值，无可用计数时为 `null`。`input_tokens` 已含 `cached_input_tokens`，`total_tokens` 仅加总输入与 `output_tokens`。短于 0.2 秒的调用也可计量，连接探针和未发出请求的等待不计。仅从 `codex exec --json` 的单一 `turn.completed.usage` 提取计数，不把事件流、提示或答复写入用量记录。用量不代表账单或产品验收结果。

子代理在临时空目录通过 `codex exec` 读取标准输入，使用只读沙箱和临时会话，关闭命令执行、插件和在线搜索。仅最终答复进入原有 JSON 校验。子代理不运行验收或写入产品工作树。结束后用 `unset CAVETTO_HIVE_PROVIDER CAVETTO_CODEX_MODEL` 恢复默认通道。

## 暂停、存档与恢复

- 用 `./hive flow pause 批次名` 暂停新领取，核对 `./hive flow status` 后等待在途任务交还。重开终端后先看 `status` 和 `decisions`。用 `./hive flow live --resume 批次名 --board` 继续需要模型的工作。本地已登记任务可用 `./hive flow drain`。
- 在包含当前基线、工作区干净的具名分支运行 `./hive checkpoint`。它在 `iteration/checkpoints/` 创建本地增量 Git 包、源文件、队列快照、已登记的证据和校验清单。请单独保管这些私有数据。运行中的快照可能还带有过期租约。
- 在检查点目录执行 `shasum -a 256 -c SHA256SUMS`。在有完整基线的 Git 仓库内执行 `git bundle verify /完整路径/cavetto.bundle`。跨机器恢复时先在空白副本核对清单中的分支与版本，按仓库相对路径恢复证据，停机后把数据库放在 `tools/hive/iteration/dispatch.db`。旧版仓库外的队列请在原工作区继续使用。避免覆盖运行中的数据库。
- 产品分支只保存源码、测试、文档与固定夹具。实时队列、模型回执、生成看板、实验工作树和检查点都留在本机。提交前用 `git status --short` 复查。

## 维护入口

| 想改变的行为 | 首先阅读 |
|---|---|
| 并发、资源、退避和租约 | `capacity.py`、`iteration/ready.py`、`flow/graph.py` |
| 批次选择、自动补位与独立复核 | `flow/frontier.py`、`flow/refill.py`、`flow/station.py` |
| 增加可运行验收或交付方案 | `flow/field_suite.py`、`flow/recipes.py`、`flow/delivery.py` |
| 证据核对、看板与恢复 | `flow/ledger.py`、`flow/dashboard.py`、`flow/checkpoint.py` |

`phase1`、`phase2`、`p0` 和部分 `iteration` 脚本保留早期实验、测试夹具和历史交付逻辑。其中一些依赖旧工作区及容器。日常工作从本页的 `./hive` 入口开始。
