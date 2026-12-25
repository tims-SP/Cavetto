"""Test a failure and retry at the boundary between the directory projection, Core and the mounted host."""
B='crates/cavetto-foundation-host/src/'
R=B+'feed/resources.rs'
T=B+'feed/tests.rs'
W=B+'workspace.rs'
D=B+'feed/resources/delivery.rs'
G='crates/cavetto-core/src/execution/resource_registration.rs'
O=B+'feed/opml.rs'
S=B+'feed/session.rs'
TASKS={}
sync=(R,209,259)
current=(R,260,295)
mount=(W,438,472)
directory=(O,23,66)
replace=(G,69,117)
clear=(T,776,820)
transfer=(D,105,169)
show=(R,279,325)
control=(R,187,210)
state=(R,12,44)
def case(key,question,*parts):TASKS[key]=(5,'M4-SOURCE',question,sync,*parts)
case('active','什么情况下目标仍然存活但换用另一份 Runtime 会被拒绝？如何证明旧登记在原 Runtime 内还可以查到？',mount,clear)
case('retry-invalid','目录暂时损坏后清空第一次失败，原 Runtime 上再刷新为什么可能留下旧标识？给出应失败的一个断言。',directory,clear)
case('unchanged','相同来源恢复而重试尚未完成，非空替换是否足以隔离此前的标识？给出一个稳定区分的对照。',replace,clear)
case('new-directory','同名键、部分相同地址以及不同地址共存时，成功刷新和失效再进入各应保留哪些 ID？',replace,directory)
case('empty','合法空目录与不再提供来源，在展示、是否要求清理和自动复原上有何差别？',current,show)
case('private','旧地址在源失效后至重试前是否仍可能出现在可见状态？直接推迟清空 Option 是否足够？',current,show,directory)
case('external','外部自管登记与该目录共享 mounted API。旧目录已经清空后再次同步是否应碰外部标识？如何保留现有边界？',current,mount,(T,1170,1210))
case('double','连续两次清空错误应保留什么最小状态？要求不持有旧地址且能限制自有登记范围。',state,current,replace)
case('inactive','同步失败后同一布尔值重复设定是否会触发重试？应用层可观察到什么，验证哪一个入口最有意义？',control,(W,819,839))
case('desktop','桌面配置更新失败需要恢复旧配置。判断恢复之后下一次发布应该保留还是销毁旧标识，并说明依据。',(W,588,635),replace)
case('renew','provider_storage 的可见投影更新是否会为清理重试提供时机？说明 feed_has_registrations 应如何处理正在清除。',(B+'provider_storage.rs',144,181),current)
case('in-flight','清理失败前已发起的读取应在何时停止可见？给出不依赖外网的检查和必须排除的陈旧通知。',transfer,(D,34,67))
case('delayed','清除后相同目录重建，旧响应晚到，resource_pending 与 resource_event 分别检查什么？能否误写？',transfer,(D,172,215))
case('replace-owner','替换应用代次如何丢弃尚未成功的旧清理状态？若将它带给下一代有什么影响？',state,(S,54,103),mount)
case('opml-preview','操作预览或取消不应淘汰已确认地址。分别验证正常与清理待重试的状态。',directory,(O,71,109),clear)
case('stale-action','切换为非目录来源后旧点击与当前来源如何区分？检查 is_none 的意义，列出失效期间最小反例。',(R,107,156),current)
case('limits','Core 拒绝候选集与清空操作失败是不同路径。指出哪些场景不应由这次修复重写。',replace,(G,120,161))
case('second-toggle','第一次关闭 native review 失败，直接重新开启的下一次同步如何同时保证来源正确和不续用旧标识？',control,replace,current)
case('ordinary','同一份正常有效的来源在无错误的重复发布中为何不能每次清空？选择原用例中应当保留的断言。',replace,clear)
case('storage','目录无法读取时和用户主动撤销 UI 入口时是否都要隐藏 projection？对照已生成的快照与本地记录。',directory,show,(D,78,106))
def witness(key):
    return '固定候选的临时 Linux 副本已复现清理失败后换回原 Runtime，旧 ID 仍能由 mounted_http_resource 解析。它不是网络读权限。仅讨论登记状态、投影与恢复，不引入新授权或后台轮询。'
