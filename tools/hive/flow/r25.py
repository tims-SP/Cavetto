"""Scoped follow-ups to desktop pressure, Reader gesture and parser evidence at 96bc."""
D='crates/cavetto-dev-host/src/desktop/managed'
M=D+'/mounted.rs'
G=D+'.rs'
B='crates/cavetto-foundation-host/src/'
F=B+'feed.rs'
O=B+'feed/opml.rs'
U=B+'feed/upgrade.rs'
R=B+'feed/resources.rs'
T=B+'feed/tests.rs'
A='apps/foundation/feed-reader.tsx'
C='crates/cavetto-host-feeds/src/lib.rs'
Y='crates/cavetto-dev-host/src/sm_host/desktop/resource_dialog'
X=Y+'/tests.rs'
P=Y+'.rs'
POL='docs/architecture-policy.json'
TASKS={}
def add(key,goal,*parts):
    TASKS[key]=(5 if key.startswith(('reg-','read-')) else 4,
                'M1-SAVE' if key.startswith('reg-') else 'M4-SOURCE',goal,*parts)
reg=(M,88,101)
observer=(M,137,164)
receive=(M,193,238)
sender=(G,444,457)
test=(M,241,276)
add('reg-stop','针对最后一个注册回调后管理器短暂停读再恢复的复现实验，精确定义可观测失败和允许的降级，避免把消息重发理解为写入重试。',reg,observer,(B+'lib.rs',2628,2651),sender)
add('reg-coalesce','管理器只使用哪一个身份对？当 A1B1 已送达，A2B1 与 A2B2 均待处理，评估合并未发状态的可行性及独立验收断言。',reg,receive,test)
add('reg-return','验证在最后一次成功登记为 A、队列堵塞后观察到 B 再切回 A 时，不应被迟到的 B 覆盖。设计最小顺序对照和禁止的不变量。',reg,receive,(M,279,336))
add('reg-clock','提出用真实本地 UnixDatagram 确认非阻塞回调在接收方未读时就返回的测试，避免依赖极小的墙钟阈值或长时间挂起。',sender,(M,99,117),test,(M,316,340))
add('reg-restart','队列短暂拥塞与永久错误分别发生后，再次观察同一对身份是否应该尝试？设计既覆盖永久错误又不丢下次更新的测试。',reg,test,(G,243,280))
add('reg-drain','管理器得到子进程退出后清理的顺序是否足以接收最后一帧？单独界定正常退出前的收尾与意外崩溃无法保证的部分。',observer,receive,(M,343,380))
add('reg-active','在普通保存观察回调中增加一个后台发送者时，socket 克隆、共享非阻塞选项、终止时机应该由谁拥有？给出最小的资源释放验证。',(M,99,116),observer,(B+'save/admission.rs',50,71),(G,413,456))
add('reg-group','若将注册发送逻辑拆到同级模块，依赖和测试如何沿用 bundled-desktop 条件？指出能检查非捆绑构建与辅助子进程不变的最小范围。',(G,18,44),(G,443,460),(M,1,22),(M,278,306))
add('read-session','选择器和 OPML 预览是一次安装还是全局状态？结合替换路径说明取消、已确认列表、未完成标题各自需保留或重载哪一项。',(F,91,163),(U,121,209),(R,14,41))
add('read-dialog','终次允许答复能否说明撤销站点访问？设计对同一按钮两次用途及取消撤销的独立断言。',(X,146,160),(X,195,221),(P,118,149),(P,240,263),(A,250,274))
add('read-catalog','按已有接口区分预览、请求生成、消费、落盘。怎样用单次真实预览证实 token 与 catalog 同时进入同一确认操作？',(O,50,139),(F,384,496),(A,37,59))
add('read-naming','沿真实文件名从应用到导出的状态流，识别过期确认或目录不可用时应该断言的行为；禁止把导出当作新的用户选择。',(O,134,162),(A,48,66),(F,408,498))
add('read-deny','按执行先后检查 stale request、当前主体替换和忙碌状态分别发生在什么阶段。提出一项负例避免副作用先于检查。',(F,364,417),(F,451,499),(U,134,190))
add('read-format','将文件名与订阅清单放入有类型的意图后，怎样保留诊断可识别性且不输出导入内容？核对既有 Debug 和调用方的依赖。',(F,38,79),(F,398,450),(R,73,100))
add('read-consumer','若保持 FeedRequest 对外路径并移动内部定义，独立消费方需要验证哪些公开签名与 trait？列出移动对后代模块成员可见性的具体限制。',(B+'lib.rs',15,62),(F,38,67),(R,74,105),(F,445,470))
add('read-revisit','比较 OPML 取消后再次打开、导入冲突、更新后重载的控制流，识别需要保留的用户可见状态。',(O,49,153),(O,194,280))
add('read-identity','把 Feed 的构造和状态移动到独立会话模块后，如何捕获安装更新仍复用上次的传输或弹窗？区分宿主能力与会话状态。',(F,90,161),(R,13,59),(U,139,205))
add('read-links','检查订阅列表变化与分享选择的验证顺序。依据真实来源给出撤销后的 UI 以及重新打开时应看到的结果。',(R,87,149),(O,93,139),(A,444,482))
add('parse-identity','同一文章从框架已有列表和新订阅进入，哪些字段允许标准化，哪些身份不可因富文本投影改变？补充一条非重复回归。',(C,563,651),(C,714,730),(C,878,905))
add('parse-block','基于两种富文本投影入口，找出一个有实际用户影响且未在提供测试中覆盖的语义块边界，给出可运行夹具意图。',(C,342,438),(C,655,713),(C,745,787))
add('parse-title','同时覆盖 Atom 文本、HTML、XHTML 三种 title 的字面与内联表现。当前映射是否一致？给出最小反例或确认依据。',(C,388,438),(C,485,562),(C,731,787))
add('parse-plan','旧边界标记涵盖整个 crate。先列出业务状态与无状态文本投影的调用面，判断能否复用已有能力，禁止为消除标记简单搬代码或改规则。',(POL,178,199),(C,1,67),(C,355,438),(C,563,607))
add('parse-feed','依据 read_data 中的来源类型分支，对比 JSON Feed 与 XML 的纯文本和富文本选择，明确应披露的未覆盖行为。',(C,438,562),(C,760,798))
add('parse-trim','依据投影与标题长度控制的相对顺序，设计同时包含 Unicode、多段换行和内联标记的可观察测试并给出预期。',(C,354,464),(C,714,747))
add('parse-repeat','同来源重复刷新时用户已读状态是否可能随显示文本变化？定位身份字段与实际刷新条件，设计跨版本对照。',(C,64,146),(C,563,649),(C,843,905))
def witness(key):
    if key.startswith('reg-'):
        return '96bc2c4b 的原始实现。隔离 Linux 测试先填满自己的私有 UnixDatagram，调用两次发布后再恢复接收，旧记录完整，最终登记超时。只研究正常产品可靠性和验收，不推断用户写入丢失。'
    return '96bc2c4b 的原始实现。架构检查仍提示 feed.rs 三条新增声明和 host-feeds 七条。聚焦用户行为、现有约束和可独立验收的下一项。不要为消除提示简单移动代码、修改策略或代替人工审批。'
