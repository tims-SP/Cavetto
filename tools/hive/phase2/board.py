"""Offline overview. Escape all model, repository and GitHub text."""

import html
import sqlite3
from contextlib import closing


from control import BASE, ROOT, RUNS, SEATS, audit_rows, plan, read, snapshot
from engine import atomic


def e(s):
    return html.escape(str(s), quote=True)


def table(headers, rows):
    return (
        '<div class="table"><table><thead><tr>'
        + "".join("<th>" + e(h) + "</th>" for h in headers)
        + "</tr></thead><tbody>"
        + "".join("<tr>" + "".join("<td>" + str(c) + "</td>" for c in row) + "</tr>" for row in rows)
        + "</tbody></table></div>"
    )


def generate():
    v = snapshot()
    reads, folder = plan()
    audit_rows(folder, reads)
    batch = read(sorted(folder.glob("batch-*.json"))[0])
    active = ROOT / "phase1" / "runs" / BASE[:12] / "trials" / "phase2-live"
    with closing(sqlite3.connect((active / "queue.sqlite").as_uri() + "?mode=ro", uri=True)) as c:
        work = [
            (key, state, n, sha[:10])
            for key, state, n, sha in c.execute("select id,state,attempt,head from jobs")
        ]
        events = list(c.execute("select at,id,state from events order by seq"))
    final = read(active / "combined-web/latest.json")
    prefix = str(active.relative_to(ROOT))
    units = []
    for name, desc in [
        ("parse", "引文长度与换行"),
        ("valid_review", "复核字段与待审项"),
        ("pick", "空闲席位调度"),
    ]:
        path = RUNS / "gen1" / name
        start = read(path / "baseline.json")
        end = read(path / "review.json")
        units.append(
            (
                desc,
                start["cases"],
                start["failed"],
                end["tests"]["failed"],
                f'<a href="phase2/runs/gen1/{name}/change.patch">差异</a> · <a href="phase2/runs/gen1/{name}/review.json">复核</a>',
            )
        )
    total = sum(i[1] for i in units)
    hits = sum(i[2] for i in units)
    missed = sum(i[3] for i in units)
    parts = [
        """<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Cavetto · 蜂群运行记录</title>
<style>*{box-sizing:border-box}body{margin:auto;max-width:1160px;padding:32px 5%;font:15px/1.65 system-ui;color:#152838;background:#f4f6f8}header{border-top:5px solid #177764;padding:22px 0}b,a{color:#126655}h1,h2,p{margin:8px 0}h1{font-size:clamp(24px,4vw,38px)}h2{font-size:21px}small,code{color:#48667c;overflow-wrap:anywhere}section,details,.stats div{background:white;border:1px solid #d6e0e6;border-radius:12px;padding:18px;margin-bottom:16px}.stats{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:12px}.stats strong{font-size:28px;display:block}.table{overflow:auto}table{border-collapse:collapse;width:100%;font-size:14px;text-align:left}th,td{padding:10px 10px 10px 0;border-bottom:1px solid #e6ebef;vertical-align:top}th{color:#526577;white-space:nowrap}td:first-child{min-width:98px}tr:hover{background:#eff9f7}summary{font-weight:650;cursor:pointer}.bar{display:flex;height:13px;overflow:hidden;border-radius:5px;margin:16px 0}input,select{font:inherit;max-width:100%;padding:7px;margin:10px 6px 10px 0;border-radius:6px;border:1px solid #cbd5e1}details{overflow-wrap:anywhere}details p{font-size:14px}.muted{color:#526577}</style>
<header><b>CAVETTO　 /　MINIMAX · DEEPSEEK</b><h1>蜂群运行记录</h1>""",
        f"<code>2026-12-24　·　macOS　·　基线 {e(BASE[:12])}　·　试验提交 {e(final['sha'][:12])}</code></header>",
    ]
    parts.append(
        '<div class="stats">'
        + "".join(
            f"<div>{e(k)}<strong>{e(n)}</strong><small>{e(s)}</small></div>"
            for k, n, s in [
                ("逻辑席位", sum(SEATS.values()), "6 路读 · 2 路写 · 1 路复核"),
                ("源码引用", f"{len(reads)} / 48", str(batch["seconds"]) + " 秒 · 仅核引文"),
                ("单项复核", f"{sum(w[1] == 'reviewed' for w in work)} / {len(work)}", "四项独立工程修复"),
                ("规则失败", f"{hits} → {missed}", str(total) + " 个相同样本"),
            ]
        )
        + "</div>"
    )
    parts.append(
        "<section><h2>第一代自迭代</h2><p>主控编写验收条件。子代理生成受限函数，独立会话复核。通过回归后在本机切换版本，第二代重跑无需改动。</p>"
        + table(["策略", "样本", "旧版失败", "新版失败", "证据"], units)
        + "</section>"
    )
    parts.append(
        "<section><h2>真实任务复跑</h2><p>组装状态 <b>"
        + e(final["status"])
        + '</b>　<a href="'
        + prefix
        + '/combined-web/latest.json">审计与裁决</a>　<a href="'
        + prefix
        + '/combined-web/cavetto-phase1.patch">试验补丁</a>　<a href="'
        + str(folder.relative_to(ROOT))
        + '/report.html">48 条引文</a></p>'
        + table(["任务", "状态", "尝试次数", "候选提交"], work)
        + '<p class="muted">仅本机验证。两项 flock 测试跳过。未合入，未关闭远端工单。</p></section>'
    )
    parts.append(
        "<details><summary>查看真实事件时间线</summary>"
        + table(["时间", "任务", "事件"], [(e(ts[11:19]), e(k), e(s)) for ts, k, s in events])
        + "</details>"
    )
    parts.append(
        "<section><h2>交付队列</h2><p>"
        + e(" · ".join(f"{k} {n}" for k, n in v["task_counts"].items()))
        + '</p><p class="muted">未完成依赖会推迟派工。前置项继承下游优先级。同级优先验收失败和影响范围大的项目。</p><input id="q" placeholder="查任务、功能或阻塞项"><select id="state"><option value="">全部待办</option>'
        + "".join(f"<option>{e(x)}</option>" for x in v["task_counts"] if x != "已验证")
        + '</select><div id="queue">'
        + table(
            ["任务", "有效优先级", "内容与下一步", "状态", "前置未完成"],
            [
                (
                    e(t["id"]),
                    "P" + str(t["effective"]),
                    e(t["title"]) + "<br><small>" + e(t["feature"]) + " · " + e(t["next"]) + "</small>",
                    e(t["status"]),
                    e("、".join(t["blocked_by"]) or "—"),
                )
                for t in v["pending"]
            ],
        )
        + "</div></section>"
    )
    parts.append(
        "<details><summary>开放 Issue 与 PR · "
        + e(v["github_asof"])
        + "</summary><p>仅按原交付条目的 source 字段匹配编号。无明确引用时保留待核。</p>"
        + table(
            ["编号", "标题", "显式关联"],
            [
                (
                    f'<a href="{e(x["url"])}">{e(x["kind"])} #{x["number"]}</a>',
                    e(x["title"]),
                    e("、".join(x["references"]) or "待核"),
                )
                for x in v["github"]
            ],
        )
        + "</details>"
    )
    parts.append(
        "<details><summary>功能清单 · 含退役项</summary>"
        + table(
            ["功能", "名称", "决策", "开发", "验证"],
            [
                (
                    e(x["id"]),
                    e(x["title"]),
                    *[e(x["status"][k]) for k in ["decision", "development", "verification"]],
                )
                for x in v["features"]
            ],
        )
        + "</details>"
    )
    parts.append(
        """<script>const q=document.querySelector('#q'),filter=document.querySelector('#state');function update(){for(const row of document.querySelectorAll('#queue tbody tr'))row.hidden=(!row.textContent.toLowerCase().includes(q.value.toLowerCase())||(filter.value&&row.cells[3].textContent!==filter.value))}q.oninput=filter.onchange=update;</script></html>"""
    )
    atomic(ROOT / "board.html", "".join(parts))
    print(ROOT / "board.html")


if __name__ == "__main__":
    generate()
