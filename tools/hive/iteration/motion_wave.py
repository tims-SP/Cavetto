from agents import *
u='tools/e2e/uikit_remount.py'
t='tools/tests/test_uikit_remount.py'
v='tools/verify_remount.py'
samples=(I.parent/'p0/logs/observed.log').read_text().split('Traceback')[0][-440:]
context=source(u,52,91)+source(u,219,253)+samples
api='写一个独立的小 Python 函数 checked_delta(response, previous, dropped)，response 是 motion trace 的 data 对象，events 数组每条 seq 是整数，stats 含 capacity、total_emitted、dropped_events。只接纳从 1 起整个会话无缺口、有序且无重复的分段收集，previous 是上次 total，dropped 是当前 snapshot trace_dropped_events。超限、截断、伪造、错类型拒绝；总量允许不变，返回新增的 events 列表，失败抛 AssertionError。'
wave('trace',[u,t,v],[
('trace-dev','develop',api+' 只返回 {"code":"完整函数","summary":"摘要"}，不超过 30 行。',source('crates/cavetto-motion/src/inspector.rs',155,208)+samples),
('trace-test','test',api+' 只写独立 unittest 测试（含导入，from tools.e2e.uikit_remount import checked_delta），覆盖自然滚动、丢包和类型混淆，返回 {"code":"测试源码","summary":"摘要"}。',samples),
('trace-audit','read','第47轮触发断言。评估保留原v1严格零覆盖验收，给长测使用独立增量记录的实现风险。返回 {"finding":"结论","must_test":["最多4项"]}。',context+source(v,78,105)),
('trace-memory','read','区分内存上升与所有权泄漏，建议短的、确实可测的下一个验证点，找出共享 Scene 的实际缺陷或明确证据不足，返回 {"finding":"结论","code":"最小回归思路"}',source('shared/scene.js',1,178)+source('shared/scene.js',315,448))])
