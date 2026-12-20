# 2026-12-20 GitHub 增量复核

2026-12-20 00:34:50 UTC，`tims-SP/Cavetto` 默认分支仍在 `d3570cc095b9d5b8c6c1c8ae689e320605c059a9`。结合[前次完整报告](github-audit-2026-12-19.json)与[本轮增量](github-audit-2026-12-20-delta.json)可还原 159 个 PR 和 14 个 Issue。本轮唯一新增项是 [PR #173](https://github.com/tims-SP/Cavetto/pull/173)。前次 172 项逐项复核后内容未变。两份报告记录远端基线，当前本地 Rune 分支另行验收。

## 来源与结论

- 全状态分页清单与服务端更新时间逐项对比。读取新增正文、关联、讨论、评审、线程、提交和时间线，刷新开放 PR 与未结束检查。REST 与 GraphQL 的 54 条评论相符。四处时间线总数存在历史差异，按实际取回的事件统计。历史 940 个失败检查未新增，默认分支仍有 7 个失败作业。
- 通过完整远端头引用和独立 Git 对象库复核 90 个分支、159 份 PR 差异和 143 个合并点。#173 的两次提交只增加 [RFC](https://github.com/tims-SP/Cavetto/blob/2c7503fcadf90f054544c8c0dd845310e3f11b84/docs/rfcs/RUNE_MOTION_FOUNDATION.zh-CN.md) 与索引，共 111 行。没有可见评论、评审或线程。首次提交无检查汇总，末次仅 `validate-catalog-and-python-tests` 成功。
- 该草案独立待评审，依赖 [#172](https://github.com/tims-SP/Cavetto/pull/172) 的可运行 Rune Host 基线。按两份固定提交运行 `git merge-tree` 检测到 `docs/README.md` 冲突。RFC 第 108、109 行双空格换行触发 `git diff --check`。若接入，先解决索引冲突并核对现行动画契约。
- #173 的 M0–M4 是候选方案的内部阶段。H01–H20、六端真实输入和呈现、独立预期、资源消耗和尾延迟均待验证。H13 要求透视、深度与命中，完整 3D 场景另案。现阶段保留 Cavetto Motion。替换须经固定版本公开接口实验，不得使用 Rune 私有补丁、永久双执行路径或逐帧 JS 回传。
- 核对 [Rune 固定版本](https://github.com/anomalyco/rune/tree/dbc123fea7ed079d32b496bfdcfea5623bf8735a/crates/rune-motion) 可见公开 `AnimationStore`、`ManualClock`、`Scene` 和 16 个标量的值上限，包标记 `publish = false`。这些符号不足以证明任意路径、3D 绘制和输入命中可用。

## 实验边界

[历史 Lab 运行](https://github.com/tims-SP/github-actions-lab/tree/85350f584a44b271ce32e4fe093ded04edb87e44/runs/50553547013-1/motion-pair-linux)使用旧 Rune `295c17c77be13f6477935de0b390af7b1debc760`。对照 `pairs.json` 和 `samples.json` 的 Git 对象可复核 36 对样本、72 条记录和 13,032 帧。覆盖 32、128、256 条轨道，60、120 Hz，单次目标与改目标各三轮。该实验按自身标准通过，限于虚拟时钟驱动的 CPU 弹簧轨迹与绘制列表。改目标事件帧调用两次 `frame`，其耗时在活跃中位数中剔除。[原驱动与队列](https://github.com/tims-SP/github-actions-lab/tree/6dd9f928bce56890b27bcbf9851b8228504b7634/experiments/rune-gpui)仍将 Q05 标为 `pending_driver`。可复用轨迹与独立数学预期，Hero、Presence、新固定版本、真实呈现和硬件性能均须另测。

## 离线复核

在仓库根目录执行。先固化两份文件，再检查编号无缺漏、增量仅追加一项，且没有把草案的验收条件记成通过。

```sh
python3 - <<'PY'
from pathlib import Path
from hashlib import sha256
import json
root = Path("docs/evidence")
delta_path = root / "github-audit-2026-12-20-delta.json"
assert sha256(delta_path.read_bytes()).hexdigest() == "078ba209945ae09ba22406d645dbc7687f952f163b16d0483c1f52e6a6af9932"
delta = json.loads(delta_path.read_text())
base = root / delta["baseSnapshot"]["filename"]
assert sha256(base.read_bytes()).hexdigest() == delta["baseSnapshot"]["sha256"]
previous = json.loads(base.read_text())
assert previous["revision"] == delta["revision"]
assert len(previous["items"]) == delta["baseSnapshot"]["unchangedItems"] == 172
rows = previous["items"] + delta["items"]
assert [r["number"] for r in rows] == list(range(1, 174))
for kind, section in [("PR", "pullRequests"), ("Issue", "issues")]:
    assert sum(r["kind"] == kind for r in rows) == delta["coverage"][section]["total"]
assert rows[-1]["draft"] and not delta["newPullRequest"]["verifiedScenarios"]
print("Verified", len(rows), "rows")
PY
```

## 只读上游校验

需要能读取项目的 GitHub CLI 和 `jq`。以下命令取固定修订的源文件与作业，后续重跑产生的新检查须另行标时。

```sh
set -eu
repo=repos/tims-SP/Cavetto
sha=2c7503fcadf90f054544c8c0dd845310e3f11b84
rfc=docs/rfcs/RUNE_MOTION_FOUNDATION.zh-CN.md
expected=$(jq -r .newPullRequest.sourceSha256 docs/evidence/github-audit-2026-12-20-delta.json)
actual=$(gh api "$repo/contents/$rfc?ref=$sha" -H 'Accept: application/vnd.github.raw+json' | sha256sum)
test "${actual%% *}" = "$expected"
gh api --paginate "$repo/commits/$sha/check-runs?per_page=100" --jq '.check_runs[] | [.name, .conclusion]'
```
