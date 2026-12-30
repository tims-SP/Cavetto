from agents import *
G=I/'gov'
u='tools/verify_remount.py'
t='tools/tests/test_verify_remount_trace.py'
head=git(G,'rev-parse','HEAD')
if head==B:raise SystemExit(2)
subprocess.run([I/'prep','gate-worker',u,t],check=True,cwd=G,env=dict(os.environ,N=str(G)))
record=source('tools/e2e/uikit_remount_trace.py',26)
ctx=source(u,70,113)
fmt='返回 {"finding":"结论","test":"最小测试"}，至多180字。'
group=[
('gate-logic','develop','单独实现 verify_long_segment(segment,previous,capacity) 校验字段类型、逐事件无缺口和一致覆盖，previous 为已存的上次总量，返回新总量，允许空增量。只用 require(cond, message) 不用assert。返回 {"code":"Python函数","summary":"一句话"}。',record),
('gate-test','test','为 verify_long_segment(segment,previous,capacity) 写最小抗伪造 Python 用例，基准 total=4100, capacity=4096, previous=4098，重点缺段、不合法数字，预计 require 失败抛 AssertionError。返回 {"code":"Python unittest","summary":"一句话"}。',record),
('gate-bound','read','审查 v2 归档及 v1 严格规则，考虑防降级和重放，选出实际可落地的单点反例。'+fmt,record+ctx),
('gate-host','read','检查两端同源和输入动作同一性可否强化，明确现有契约。'+fmt,ctx+source(u,114,145)),
('gate-phase','read','根据驱逐不分源和目标，设计验真 active/evicted/settled/closed 记录的约束。'+fmt,record),
('gate-check','read','如何在不破坏旧版断言与测试的情况下对一个新格式 v2 添加验收？'+fmt,ctx)]
with concurrent.futures.ThreadPoolExecutor(max_workers=CONCURRENCY) as pool:
 list(pool.map(lambda a:task(*a, repo=G, sha=head),group))
