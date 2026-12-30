from agents import *
core='crates/cavetto-core/'
host='crates/cavetto-dev-host/src/'
fh='crates/cavetto-foundation-host/src/'
sdk='packages/cavetto-sdk/src/'
web='platforms/web/'
p=(core+'src/tasks.rs',core+'src/tasks/admission.rs',core+'src/app.rs',core+'src/install/launch.rs',core+'src/lib.rs',core+'tests/task_admission_process.rs',core+'tests/task_reconnect.rs',host+'desktop/managed.rs',host+'lib.rs',fh+'src',fh+'workspace.rs',fh+'provider_access.rs',sdk+'admission-result.ts',sdk+'picker.ts','tests/ts/run-app-sdk.ts',fh+'provider_storage.rs',web+'cavetto-builtin-access.js',web+'cavetto-foundation.js','tools/e2e/run-web-books.py',core+'src/exchange.rs','crates/cavetto-runtime/src/session.rs',core+'src/execution.rs')
uses=set()
def material(rows):
 snippets=[]
 for index,a,b in rows:
  path=p[index]
  uses.add(path)
  snippets.append(source(path,a,b))
 return '\n'.join(snippets)
items=[
('admit','D02 核查 Core 只读结果恢复的前置条件。有原有签名持有者时怎样闭合服务调用，同时拒绝未确认和失败任务。',[(0,688,758),(0,840,902),(1,28,85)]),
('consume','D02 逐步审查原任务、消费者游标绑定、读一次与提交后的幂等。找真实会缺失的条件。',[(0,418,474),(0,840,904),(0,1214,1247)]),
('physical','以现有 app 运行独占锁和经过验证的启动主体设计可验证的进程退出与后继关系。不得仅凭 ID 认定后继，找必须复用的依据与缺口。',[(3,1,78),(3,110,156),(2,349,380),(7,40,99)]),
('process','如何将负例扩展为独立进程正例，必须使用真实进程和现有可信关系，不能伪造授权或在测试中恒真。',[(5,382,471),(5,502,548),(0,840,894)]),
('native','核对原生桥真实接线。注册启动、读取批准、确认任务如何接到同一所有者，找具体调用缺口。',[(7,177,247),(10,308,379),(11,466,526)]),
('identity','现有受管应用 Require_live_subject 是否可以验证另一进程内已经同名的 Subject，如何只做可验证同一代次的桥。',[(7,39,101),(7,178,257),(4,68,137)]),
('sdk','设计 SDK 只读调用的一次性专用宿主桥，严格拒绝权限转移、形状不符、返回跨任务或不确定的结果。给最小 TS 接口建议。',[(12,1,None),(13,31,95),(14,254,315)]),
('sdk-negative','第三方 SDK 读终态采用何种实际消息契约；提出最小正反测试和风险。保证无适配器环境仍报告不支持，不能用任何普通能力绕过授权。',[(12,1,None),(14,258,351),(0,868,903)]),
('lease','M1-SHELL 核查 storage.app 重新允许后置空投影是否重新发布，是否有实际丢更新路径。',[(15,38,175),(15,187,240)]),
('revoke','请定位 Web 已授权后撤销第二次持久化失败在重启后应显示什么、能否重新共享。检查没有误允许与如何恢复。',[(16,138,196),(16,222,244),(18,207,227)]),
('transaction','审查 IndexedDB 中拒绝意图和授权事务在两个同时打开的工作台间如何一致。注意原始写失败，无自动授予。找最小可复现的状态不一致。',[(16,92,141),(16,208,243),(17,1909,1922)]),
('caps','粗查跨主体交互、版本约定、有效期，比较 SDK 真调用缺口，给出最先应做的底层集成。',[(19,1,98),(19,144,189),(4,442,494)]),
('suspend','Core worker 在原进程崩溃、接受前和接受后退出的任务状态，强调已接受操作绝不可重做，找实际缺口。',[(0,181,247),(0,298,325),(0,629,682)]),
('gateway','审查权限判定和执行桥下沉位置，侧重新增通用专用接口与现有业务不能混杂。',[(21,1,110),(4,426,490),(12,1,None)]),
('review','审查 D02 过往单进程正例覆盖的可信边界和需要补齐的生产调用。找可以独立提交并用进程测试验证的最小增量。',[(6,69,151),(6,240,291),(7,74,97)])]
requests=[]
for k,purpose,rows in items:
 data=material(rows)
 goal='当前按底层阻塞与优先级处理，不做 UI。'+purpose+' 基于摘录，不运行或声称运行命令，不能增加权限或用假回执。仅输出 {"finding":"已知与缺口","anchor":"材料中一行关键源码的连续子串","change":"具体实现位置和步骤","negative":"不能破坏的负例","limits":"缺少哪些依据"}。最多250字。'
 requests.append((k,'review' if k in ['review','identity','suspend'] else 'develop',goal,data))
paths=sorted(uses)
subprocess.run([I/'prep','backplane',*paths],cwd=N,check=True)
claim_wave('backplane',paths,requests)
