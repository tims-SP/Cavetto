"""Generate a local read-only report. Model responses are escaped as plain text."""
import sys, json, html
from pathlib import Path
from collections import Counter
from urllib.parse import quote

root=Path(__file__).resolve().parent
run=Path(sys.argv[1]) if len(sys.argv)>1 else root/'runs'/'c7f03c57ee-8002ed3f9fe2'
read=lambda p:json.loads(p.read_text())
esc=lambda v:html.escape(str(v),quote=True)
tasks=[read(f) for f in sorted(run.glob('[0-9][0-9][0-9].json'))]
batches=[read(f) for f in sorted(run.glob('batch*.json'))]
if not tasks: sys.exit('No completed tasks')
base=tasks[0]['base']
assert all(j['base']==base for j in tasks)
pilot=run.name=='c7f03c57ee-8002ed3f9fe2'
notes={
1:'已有候选 baa9e49a。与已验证的一行修复一致，避免重复开发。',
2:'已有候选 c70d0cd9 和 7225362f。按目标三元组区分设备与模拟器，保留原调用方式。',
3:'已复现并在隔离目录修复。2 个新增用例先失败，修复后 22 个相关用例通过。本机 arm64-v8a 和 x86_64 预检通过。尚未合入或构建 APK。',
5:'限制范围。Xlib 的行为无法证明 macOS 退出路径。检查 f11e2566 的候选修复。',
6:'和第 17 项一起核对 29fe07d9，需分别核验首帧后及恢复后的进程状态。',
10:'已核实 cfg 条件。Linux 测试不能代替 iOS 设备验收。',
17:'与第 6 项有关，已有 29fe07d9，避免另外开一条修复。',
18:'仅给出了 plist 检查函数。不能据此判断整个发布包的资源验收情况。',
19:'纠正。只有清单包含 modules 时才要求列出对应入口，此处不能将该字段列为必填。',
31:'已核实 USB 和非模拟器要求。此脚本不验证模拟器。',
33:'仅凭图标文件名和存在性不足以判断图标尺寸。与 dcb4cbea 对照。',
43:'路径归一化影响测试。此前在本机用物理路径作为 TMPDIR 后相关断言通过。'
} if pilot else {}
out=['''<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Cavetto · 并发试验</title><style>
body{max-width:980px;margin:auto;padding:28px 5%;background:#f5f6fa;color:#1c2c40;font:16px/1.6 system-ui}h1{font-size:30px}h2{font-size:21px;margin-top:30px}
table{width:100%;text-align:right;border-collapse:collapse;font-variant-numeric:tabular-nums}td,th{padding:8px;border-bottom:1px solid #dce1e8}th:first-child,td:first-child{text-align:left}
details,section{background:white;border:1px solid #e0e5ee;border-radius:10px;padding:14px 18px;margin:9px 0}
summary{cursor:pointer;font-weight:550}code,small{overflow-wrap:anywhere;color:#526278}strong,a{color:#00685f}p{margin:9px 0}input,select{font-size:16px;padding:8px;max-width:90%;border:1px solid #bdc7d8;border-radius:6px}details p{overflow-wrap:anywhere}mark{background:#d5f2e8;color:#006456;padding:2px 6px}header{border-bottom:3px solid #047366;padding-bottom:20px}header b{letter-spacing:.12em;color:#00685f}
</style><header><b>CAVETTO　 /　 DSH</b><h1>并发试验与源码核对</h1>''']
out.append(f'<code>{esc(base)}</code><p>{len(tasks)} 份回执，{sum(t["state"]=="cited" for t in tasks)} 份引用已匹配。自动检查只确认格式与引文。展开可查看代理建议和测试设想，实际验证另列。</p></header>')
if pilot:
    out.append('''<section><strong>试点成果 · Android 构建预检</strong><p>第 3 份建议指向了 NDK 宿主目录。Mac 实测从找不到 Clang 变为两个 ABI 均通过预检。补丁仍在本地，尚未合入。</p>
    <a href="android-macos.patch">候选补丁</a>　<a href="red.log">修复前</a>　<a href="green.log">修复后</a>　<a href="after-both.log">双 ABI 预检</a>　<a href="review.txt">独立意见</a></section>''')
out.append('<h2>各批次实测</h2><section style="overflow:auto"><table><tr><th>并发上限</th><th>调用</th><th>引用匹配</th><th>耗时 / 秒</th><th>每分钟返回</th><th>RSS / MiB</th></tr>')
seen=set()
for b in batches:
    retry=bool(seen.intersection(b['ids']))
    seen.update(b['ids'])
    out.append(f'<tr><td>{b["jobs"]}{" · 含重试" if retry else ""}</td><td>{len(b["ids"])}</td><td>{b["states"].get("cited",0)}</td><td>{b["seconds"]:.2f}</td><td>{60*len(b["ids"])/max(.01,b["seconds"]):.1f}</td><td>{b["rss_sample_mib"]}</td></tr>')
out.append('</table><p><small>耗时取各批调度器内部计时。各批任务不同，非同题对照。RSS 是本机 DSH Node 进程常驻内存合计的采样峰值，含可能的共享页，未计编译、模拟器及其他进程。吞吐表示回执数量。</small></p></section>')
out.append('<h2>核对每份回执</h2><input id="q" placeholder="查问题、文件名或关键词"> <select id="g"><option value="">所有平台</option>')
for group,count in Counter(t['group'] for t in tasks).items():
    out.append(f'<option value="{esc(group)}">{esc(group)} · {count}</option>')
out.append('</select> <label><input type="checkbox" id="reviewed"> 只看有复核备注的项目</label>')
for t in tasks:
    i=t['id']
    loc=t['matches'][0] if t.get('matches') else t['first']
    url='https://github.com/tims-SP/Cavetto/blob/'+quote(base)+'/'+quote(t['file'])+'#L'+str(loc)
    out.append(f'<details data-platform="{esc(t["group"])}" data-note="{int(i in notes)}"><summary>{i:02d} · {esc(t["group"])}　{esc(t["question"])} {"<mark>有备注</mark>" if i in notes else ""}</summary>')
    if i in notes: out.append('<p><strong>主代理复核　'+esc(notes[i])+'</strong></p>')
    out.append(f'<p><a href="{esc(url)}">{esc(t["file"])} · L{loc}</a>　{esc(t["state"])} · {t["elapsed"]} 秒</p><code>{esc(t.get("quote",""))}</code><p>代理意见　{esc(t.get("answer","无有效回答"))}</p><p>建议用例　{esc(t.get("test",""))}</p></details>')
out.append('''<script>
const q=document.querySelector('#q'), g=document.querySelector('#g'), toggle=document.querySelector('#reviewed');
function filter(){ for(const row of document.querySelectorAll('details')) row.hidden=(g.value&&row.dataset.platform!==g.value)||(toggle.checked&&row.dataset.note!=='1')||!row.textContent.toLowerCase().includes(q.value.toLowerCase()); }
for(const e of [q,g,toggle])e.addEventListener('input',filter)
</script></html>''')
target=root/'report.html' if pilot else run/'report.html'
target.write_text(''.join(out))
print(target)
