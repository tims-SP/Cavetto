from agents import *
u='tools/e2e/uikit_remount.py'
p='shared/scene.js'
m='crates/cavetto-motion/src/inspector.rs'
events=[json.loads(s) for s in (I.parent/'p0/logs/observed.jsonl').read_text().splitlines()][:2]
session_events=str([s for e in events for s in e['events'] if 'session' in s['kind']])
fmt='返回 {"finding":"结论","test":"可具体实施的单个用例"}，不超过300字。'
wave('trace-read',[p,u,m],[
('trace-memory-retry','read','真实 Linux 同一窗口 512 轮 RSS 96->178MiB，是否足以归因，建议最小定位对照。'+fmt, source(p,76,139)),
('trace-proof','read','增量分段在 active/evicted/settled/closed 采集，应如何检查事件与方向跨阶段一致？'+fmt, session_events+source(u,61,85)),
('trace-retention','read','已归档的事件与被覆盖事件如何分清？buffer.clear 后 seq 和 dropped 如何校验？'+fmt,source(m,155,208)),
('trace-compat','read','保持短测严格，新增显式选项启用 v2 长测。如何防止原测试错误接受？'+fmt,source(u,51,84)+source('tools/verify_remount.py',70,106)),
('trace-vm','read','从抽样逻辑找出 RSS 可能包含的其它进程或无效指标。列出可用Linux实证方法。'+fmt,source('tools/e2e/browser_metrics.py',1,94))
])
