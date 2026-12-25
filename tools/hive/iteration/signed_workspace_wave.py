from agents import *
f='crates/cavetto-foundation-host/src/'
d='crates/cavetto-dev-host/src/desktop/'
c='crates/cavetto-core/src/'
s='crates/cavetto-spidermonkey/src/'
paths=[f+'lib.rs', f+'workspace.rs', f+'provider_access.rs', f+'save.rs', f+'save_mounts.rs',d+'managed.rs',d+'managed/continuation.rs', c+'tasks.rs', c+'tasks/admission.rs', c+'lib.rs',s+'native/admission.rs', 'packages/cavetto-sdk/src/admission-result.ts',f+'provider_storage.rs']
jobs=[]
def add(key,kind,request,*ranges):
 data='\n'.join(source(paths[i],a,b) for i,a,b in ranges)
 jobs.append((key,kind,request+' 仅限已有明确批准及登记的签名双应用；普通保存的历史与校验不可弱化。不要新增通用 RPC，不授权任何行为。只返回 {"finding":"事实","anchor":"精确单行原文","change":"可落地最小补丁关键片段","limits":"限制"}，合计500字以内。',data))
add('offer','develop','在现有注册接口补充保留同一待保存 offer 及生成原始两个游标的方法，验证失效后不再可用。',(1,300,382),(0,1824,1848),(7,672,708))
add('consume','develop','怎样在已批准正牌 launch 核对的同一 turn 中只消费一遍，避免关闭重开 picker 或更换接收者时串单？',(0,2491,2598),(1,322,378),(2,468,511))
add('writer','develop','同一个文件写入器和 journal 如何复用到仅显式选择的可恢复 ID 上？针对 accepted 后 worker busy 的收尾写片段。',(3,249,322),(7,1076,1118),(7,801,837))
add('poll','develop','给出仅在启用原 ID 的新任务上复用现有 Workspace poll_save 的进度/终态分流，不改普通历史。',(0,3012,3062),(7,744,810),(7,896,931))
add('watch','test','选择最小可复现场景证明断连后的独立参与者只读取自己的结果，且老结果不走普通快照。',(7,1166,1246),(7,746,802),(6,96,188))
add('cancel','develop','权限撤销前后的 cancel 路径应如何调用，失败时如何不虚报且保留手工核对入口。',(0,2524,2546),(2,915,969),(7,807,842),(3,193,223))
add('approval','review','只读审查持久审批来源与当前有效审批、实际 live_save_approval 的区别，需验证的断点。',(2,463,523),(2,703,778),(1,310,381))
add('registration','review','同一进程双目标绑定与现有管理器单一子进程登记能否直接互换？仅给可由现有 API 现实实现的精确接口。',(5,237,309),(6,12,134),(4,56,85),(1,312,361))
add('receipt','review','现有启动回执需要普通 snapshot，避免放开 admitted 记录到 history。如何保持核实且不误报已恢复？',(3,115,163),(3,425,483),(7,848,889))
add('consumer','develop','针对签名 App 收取初次检查点和后续 result 的有界流程，SDK 如何在业务层保证失败留原游标，给代码。',(11,1,130),(10,20,105))
add('mount','test','结合真实已签名 Board Files 打包的用户原有测试补充新登记测试，不改任何原有等级。',(4,695,799),(1,1094,1148))
add('recover','review','恢复时强制核对两个重启实例及各自角色，检查是否能核实真实退出和同份持久批准。',(6,135,188),(7,848,892),(8,54,91),(2,472,515))
add('cursor','test','最小红绿检查点场景：申请时失败、关闭再开后旧游标、撤销又重授，要求新审批无法读旧记录。',(7,663,750),(2,479,511),(1,1069,1149))
add('storage','review','谁有权写检查点？授权停用要同步，复用现有权限来源。',(0,2537,2600),(3,66,111),(12,15,84),(10,23,92))
add('admit','develop','受理入口如何防止先 accept 之后 preflight 失败导致永远无终态。针对现存接口建议最小 Rust 修复。',(7,701,748),(7,1069,1149),(3,250,319))
claim_wave('signedws1',paths,jobs)
