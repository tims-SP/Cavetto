"""Resolve three specific audit questions and challenge executable contract coverage."""
A='apps/foundation/'
T='tests/ts/run-'
U='packages/ui-kit/solid/'
F=A+'feed-reader.tsx'
O=A+'reader-online-subscriptions.ts'
R=A+'reader-registered-resources.ts'
K=A+'reader-subscription-cache.ts'
J=T+'reader-online-subscriptions.ts'
L=T+'reader-subscription-cache.ts'
B=A+'source-excerpt.ts'
D=A+'board-document-transport.ts'
Q=T+'board-document.ts'
X=T+'books-export.ts'
M='crates/cavetto-dev-host/src/desktop/managed/mounted.rs'
E=T+'contract-and-parity.ts'
TASKS={}
def add(key,topic,q,*p):TASKS[key]=(5 if topic in ('M1-SAVE','M1-CI','M1-REMOUNT') else 4,topic,q,*p)
def read(key,q,*p):add(key,'M4-SOURCE',q,*p)
read('same-post','两个订阅都有 post-2。设计公开操作能探测只按文章 ID 读页数的回归，同时确保回到原订阅页数不丢。核实已有断言。',(F,74,97),(F,135,182),(J,303,356))
read('reorder','选中项排序变化后，验证状态跟随原来源而非位置。区分旧按钮与新列表的真实操作。',(F,76,95),(F,137,168),(J,313,357),(F,472,493))
read('rebind','探测来源 ID 相同而 URL 更换时旧位置是否仍有效，检查能否从现有夹具的有效数据构造。',(F,78,83),(F,472,494),(J,474,509),(R,1,55))
read('shrink','原第二页在更新后缺失且随后再次存在，判断裁剪、恢复各自的可达时刻和可声明契约。',(F,136,182),(F,472,490),(J,489,552))
read('empty-source','核实空订阅、撤掉最后一项后是否保留一个失效的正文，找出应测的可达步骤。',(F,84,97),(F,134,158),(F,472,493),(J,323,357))
read('fairness','核对交错归并对长度不一和空列表的行为，找到能区分简单拼接的最小公开断言。',(F,84,98),(F,184,215),(J,303,341))
read('conflict','核对同一订阅同一 ID 重复和冲突两类情形是否被实际消费方区分，作出可执行反例。',(O,53,117),(J,575,630))
read('resume-request','追踪在途刷新被取消后到达旧记录时的显示，限定在公开事件和可见数据。',(O,130,191),(F,110,135),(J,529,562))
read('page-change','比较同源切换文章与重新选择已读文章对原页数的处理。给出检测丢页的一条路线。',(F,136,186),(F,201,227),(J,365,418))
read('cache-pair','同一缓存输入中两条快照来自不同来源，核实单条不一致时是否会显示另一条的正文。',(K,1,75),(L,40,102))
read('late-choice','旧的阅读动作遇到快速切换数据，核实目标绑定和选择时机能否阻止错误跳页。',(F,135,185),(F,202,226),(J,432,490))
def save(key,q,*p):add(key,'M1-SAVE',q,*p)
save('format-copy','对比摘录复制和书籍文件导出是否明确拥有两种格式，给出能推翻格式冲突指控的直接断言。',(B,1,29),(Q,101,144),(X,1,50))
save('passage-tag','审查通道间段落编号的输入类型，核对两者互换时现有拒绝断言，指出最小未覆盖场景。',(B,1,29),(Q,99,144),(X,119,156))
save('byte-count','核实带中文和 emoji 的摘录渲染结果与传输协议的长度单位，判断当前断言能否识别按字符数计量。',(D,55,135),(Q,83,135))
save('render-stale','检验 Board 选择了不同记录后，先前渲染结果是否可发回当前记录，区分已有断言和缺少的动作。',(D,47,116),(Q,42,93))
save('saved-order','区分打开笔记定位与普通手动跳转后的刷新处理。核对现有相反顺序是否都有可见断言。',(X,66,151),(X,162,218))
def host(key,q,*p):add(key,'M1-REMOUNT',q,*p)
host('retry-unsent','核对一次发送失败后，同一对挂载声明是否可以再次报告。要求能观察到实际接收方消息。',(M,80,100),(M,241,278))
host('report-pair','分开只改第一端和只改第二端的情形。哪个断言能检测错误地仅跟踪一个 generation？',(M,88,99),(M,242,278))
host('before-exit','核对在子进程退出之前排空消息的条件，判断间歇性失败的具体因果路径和可运行的复验。',(M,193,240),(M,313,370))
host('last-seen','分析挂载更新、退出和重复报告的时序，给出让旧结果不应被当成本轮结果的反例。',(M,193,240),(M,283,324),(M,345,370))
def kit(key,q,*p):add(key,'M1-CI',q,*p)
kit('renamed','Solid 组件从原名仅作为其它名字重新导出，现有检查能否发现注册名实际消失？仅提出能运行的最小对照。',(E,196,226),(U+'base.jsx',1,20),(U+'base.tsx',38,48))
kit('public-surface','核对包公共入口与独立组件文件的导出关系，判断从入口移除一个真实名称会否被现有检查捕获。',(E,196,236),(U+'index.js',1,35),(U+'index.jsx',1,30),(U+'base.jsx',1,20))
kit('type-versus-value','比较运行时值导出与只存在于注释和类型声明中的文本。给一个语法仍有效但导出检查必须失败的输入。',(E,196,226),(U+'base.jsx',1,20),(U+'base.tsx',5,49))
kit('duplicates','核实注册表长度和名称覆盖是否能发现一个成员被另一个重复成员替代。列明需要从其他检查补齐的证据。',(E,196,226),(E,237,258),(U+'index.js',1,30))
kit('reactive-check','区分导出名存在、可渲染、状态变更可见，基于真实断言界定是否能发现仅交互失效的变化。',(E,65,125),(E,142,185),(E,225,255))
def witness(key):
    return '只在 d680ce6e 此组输入内独立评估。每项只给一条必要发现，证据不足直接说明。不可由摘录推断全仓缺测，严禁修改文件或授权合并。'
