"""Pin disputed review evidence to real call sites, and isolate the smallest acceptance increment."""
H='crates/cavetto-foundation-host/src/'
F=H+'feed.rs'
P=H+'permissions.rs'
L=H+'lib.rs'
R='apps/foundation/feed-reader.tsx'
V='tests/ts/run-reader-online-subscriptions.ts'
A='apps/foundation/reader-registered-resources.ts'
G='apps/foundation/source-excerpt.ts'
Z='apps/foundation/books.tsx'
B='tools/e2e/run-web-books-chapters.py'
J='tools/e2e/run-linux-registered-save.py'
M='crates/cavetto-dev-host/src/bin/cavetto.rs'
D='crates/cavetto-dev-host/src/sm_host/desktop.rs'
U='crates/cavetto-host-feeds/src/lib.rs'
K='apps/foundation/book-search.ts'
S='tests/ts/run-book-search.ts'
TASKS={}
def add(topic,items):
 for k,q,*parts in items:TASKS[k]=(5,topic,q,*parts)
add('M4-SOURCE',[
 ('feed-offer','抽离显示决策与宿主操作可用性校验。根据两个实际调用方判断哪些应留在宿主。',(F,350,402),(R,613,654)),
 ('upgrade-event','版本 2 升 3 的确认事件与原版本 1 升 2 可能错用状态吗，先核对实际事件。',(F,430,454),(F,525,551),(R,616,655)),
 ('upgrade-coherence','当读操作进行中能不能请求升级，检查按钮状态与宿主验证的不同职责。',(F,357,393),(F,429,455),(R,434,457),(R,617,641)),
 ('cancel-pending','取消升级后哪一处负责释放 review，是否有保留用户已读内容的实际验收。',(F,611,657),(V,273,317)),
 ('scope-shape','只审查应用计算的业务 UI 暴露是否可以使用既有宿主事实值，给出保持现有线上行为的最小调整。',(F,355,427),(R,433,453),(R,619,656)),
 ('reopen-removal','重新挂载时切换 sourceId 和删除快照是否被混为一个断言，给出仅改变快照的测试。',(V,207,271),(A,49,80)),
 ('revision-data','用现成绑定 sourceId 和 snapshot 独立检验 1、最大安全整数、小数和越界值，要求有可读正例。',(A,35,84),(V,213,272)),
 ('reopen-title','重挂后有相同 URL、不同 id 同时出现，能否把已确认的点击归入其他来源。只提出明确可观察序列。',(V,198,268),(A,54,105)),
 ('snapshot-fallback','快照撤销后本地文章是否重新出现，检查恢复的页码与标题，和关闭历史选择的实际测试。',(V,225,271),(R,442,465)),
 ('html-heading','核对 XHTML 两个 th 之间、th 内嵌行内节点和 td 的文字边界，给出本地与订阅共同回归。',(U,359,399),(U,482,513),(U,625,646)),
 ('inline-spacing','区分转义 HTML 和嵌套 XML 进入哪个投影，如何避免修复时改变纯文本和行内格式。',(U,347,399),(U,482,515),(U,625,645)),
])
add('M4-MEDIA',[
 ('appearance-merge','并发窗口写入 night 后再点击变小，原断言能否排除色调被还原，给出精确可运行断言。',(B,63,121)),
 ('appearance-stale','同样大小、不同 tone 的偏好并发写入如何覆盖两种冲突决定，定义一次追加操作及预期。',(B,72,120)),
 ('appearance-damaged','文件不可读后重新修复时，哪些状态不能跨损坏保留，如何核对目录没有被改变。',(B,83,129)),
 ('export-owner','复核权限夹具是否真的将 Books 业务放入生产宿主，区分测试装配和生产源码，并指出最小收敛。',(L,3120,3158),(P,57,100),(G,1,29),(Z,648,658)),
 ('fixture-routing','书籍导出的测试回调怎样使用已有应用入口，避免在通用 provider_script 增加业务分支。保持测试独立性。',(P,47,102),(G,1,29),(L,3122,3156)),
 ('book-callback','导出请求双重投递是否会读到渲染状态之外的应用内容。只评估格式化纯函数确定性。',(L,2809,2860),(G,1,29),(Z,646,663)),
 ('book-data','格式化过程从 string 转 passage Number，需要什么最小正反例来限制错误的测试替身。',(G,1,29),(P,75,98),('tests/ts/run-board-document.ts',122,144)),
 ('page-assert','16 条片段的第一页被注入边界错误后下一个断言报 undefined，如何让首个断言准确拦下。',(K,27,50),(S,8,35)),
 ('book-cross','正文前一段末尾和后一段开头都有空格，如何验证去重空格、跨页归属和多处命中的顺序。',(K,53,77),(S,7,32)),
])
add('M1-SAVE',[
 ('closed-window','正常关闭后重新打开，X11 应绑定 owner 或其子进程，不能将崩溃路径套到这个分支。',(J,93,141),(M,181,216)),
 ('owner-window','根据监督者正常和崩溃后的真实控制流判断 X11 PID 在 verified、changed 两种场景的值。',(M,188,229),(J,97,147)),
])
add('M5-CATALOG',[
 ('refresh-deadline','最小化调度修改，如何保留工人扫描期间收到的立即刷新要求，又避免扫描耗时超过周期后永不休眠。',(D,285,340),(D,551,644)),
 ('refresh-visibility','只比较切走又切回和始终可见时的时间线，判断是否需要丢弃在途快照及依据。不得更改定期扫描基准。',(D,420,440),(D,588,642)),
 ('refresh-failure','工作线程启动失败、扫描完成但失败和可用结果三个分支的下一次调度，避免紧密循环和过期展示。',(D,586,644)),
 ('refresh-load','如果快照读取超过两秒，对比基于发起时间和完成时间的调度对桌面负载的真实影响，给出无需等待的测试。',(D,30,46),(D,590,641)),
])
def witness(key):
 return {'M1-SAVE':'复核提出重开进程号错误，但既有三种实际 X11 场景通过，必须联系启动器验证。',
 'M4-SOURCE':'前轮报告既有 Reader 重挂阴性测试混合两种输入变化，另有权限职责争议。表头文字相连已在本地主机用最小回归复现。',
 'M4-MEDIA':'仅有局部复核意见，必须独立验证。隔离临界条件实验显示 16 条分片的测试在下一页报 TypeError。',
 'M5-CATALOG':'已有局部判断扫描完成会覆盖立即刷新的要求。契约允许并发操作在下一轮显示。禁止自行改变授权与验证策略。'}[TASKS[key][1]]
