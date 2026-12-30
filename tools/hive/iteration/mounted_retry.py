from agents import *
d='crates/cavetto-dev-host/src/'
s='crates/cavetto-spidermonkey/src/'
f='crates/cavetto-foundation-host/src/'
paths=[d+x+'.rs' for x in ['desktop/managed','desktop/managed/continuation','desktop/save_mounts','bin/cavetto','lib','sm_host','sm_host/desktop','launch_limits','sm_host/lifecycle','js_queue']]
paths.extend([f+x+'.rs' for x in ['provider_access','save_mounts','save/admission/reconnect','save/admission','lib']])
paths.extend(['crates/cavetto-core/src/lib.rs','crates/cavetto-core/src/package.rs',s+'lifecycle.rs',s+'native.rs','crates/cavetto-scene-mutation/src/ui_backend.rs'])
jobs=[]
def add(key,role,goal,*ranges):
 data='\n'.join(source(paths[i],a,b) for i,a,b in ranges)
 jobs.append((key,role,goal+' 当前开发树节选，保留现有权限、来源校验和精确代次，不修改协议，不增通用 RPC，禁止从磁盘标志推断退出，禁止放宽原测试。限现有公开接口。只返回 {"finding":"事实","anchor":"锚点原文一行","change":"可行最小代码补丁关键片段或具体测试片段","limits":"不足"}，合计500字以内。',data))
add('read','review','独立复核用户显式选择的桌面策略，核查读取上界、签名、路径和启动前拒绝时机。',(2,62,139),(11,92,121))
add('owner','develop','已签名双挂载真实实例由宿主持有。如何基于已有释放凭据向受管父进程发送精确的发布者和摘要，不复制授权？',(0,30,157),(1,19,75),(15,69,145))
add('switch','review','用户改选多个接收者，父进程只能持有一个组合回执，怎样拒绝过时恢复，保证原始凭据对齐。',(10,457,520),(10,728,763),(0,77,155),(12,1,95))
add('verify','test','提出以下真实签名政策的验证和拒绝用例，尤其是读取后包文件变化及只读检查。',(2,1,139),(3,148,198))
add('custody','develop','使用真实受管子进程和已核验的双成员确认，仅为此类启动保留替换时回执，可如何接线？',(0,156,251),(6,389,447),(12,1,81))
add('reconnect','test','根据实际恢复函数提出避免伪造重试和重复写入的最小跨进程 e2e 测试。',(12,1,121),(13,22,90),(0,124,154))
add('restore','review','工作区启动后获得新实例和已审批组合的检查点，是否需再次物理确认？请核对恢复和首次登记的差异。',(10,457,520),(12,1,130),(13,47,112))
add('profile','test','使用 Core::import_from 与 Manifest::pack 建立签名测试资料夹，怎么同时覆盖缺失安装、未确认目标和误选替代目标。',(16,104,169),(16,267,310),(11,396,455),(14,602,643))
add('apps','develop','如何使用户仅点击自选提供方、二次确认后登记该精确组合，交给只可信 Host 在同一 turn 记录？',(10,713,759),(6,363,438),(11,340,375))
add('check','test','结合 packaged --check 入口给出最小真实 CLI Linux 审查步骤以排除假成功和启动默认用户 profile。',(3,10,77),(3,144,192),(2,102,139))
add('scopes','review','检查打包版真实选择时扫描、Apps页面、授权撤销与实际绑定的隔离，找可复核的实际失败。',(6,293,318),(6,515,535),(10,728,756))
add('proof','review','判定 SDK 受管 VM 路径与 Foundation 受管 VM 路径是否已具备等效的恢复凭证，新增代码只允许沿现有 Host 责任。',(1,20,110),(12,1,97),(10,475,515))
add('policy','develop','新增可选后台 turn 配额，现有 JSON 完全向后兼容，未指定不改变额度，建议最小补丁。',(7,1,114),(17,1,130))
add('bridge','develop','桌面前后台切换的可信回调如何经已有队列发布生命周期，不把能力开放给脚本或控制端，给托管线程最小接线。',(8,1,42),(4,43,99),(19,530,578),(5,590,642))
add('pressure','test','验证动态降低预算只应用于后续轮次、唤醒恢复与压力下保持 worker 和堆资源限制，给可落地测试。',(7,20,87),(17,72,150),(8,64,137))
add('queue','develop','窗口高频前后台切换与普通输入并发，现有队列如何保证状态最终一致和及时唤醒且不会越代？',(9,24,74),(9,132,212),(9,257,300),(8,1,48))
add('stale','test','覆盖 app 替换、同 target 代次变化、重复时间戳、事件乱序，不复用脚本场景冒充真实切换。',(8,1,152),(18,450,494))
add('optin','review','判定前后台策略由哪个层级采用，避免真实用户无输入就隐式节流或扩大后台资源。',(7,1,93),(8,1,56),(17,1,110))
add('channel','test','验证原有队列有界满载下不会导致后台配额滞留或陈旧 VM 复活，补一个高质量反例。',(9,141,240),(9,260,300),(8,1,42))
add('metrics','develop','如何从已有 LifecycleSnapshot 向可信诊断调用者取得首次真实完成耗时和预算，保持统计只读，避免重复通道。',(17,1,145),(8,1,72),(18,448,485))
claim_wave('mounteddesktop2',paths,[j for j in jobs if j[0] in {'read','scopes'}])
