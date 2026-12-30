"""Bounded follow-up to release review. A claim from a prior reviewer is only a hypothesis."""
B='apps/foundation/books.tsx'
S='apps/settings-solid/App.tsx'
T='tools/tests/test_settings_solid.mjs'
Q='packages/ui-kit/solid/data_content.tsx'
W='tools/e2e/run-linux-registered-save.py'
M='crates/cavetto-dev-host/src/bin/cavetto.rs'
I='tools/package_interactive.py'
C='tools/package_core.py'
P='tools/tests/test_package_interactive.py'
F='crates/cavetto-foundation-host/src/feed.rs'
R='crates/cavetto-foundation-host/src/feed/resources.rs'
D='crates/cavetto-dev-host/src/sm_host/desktop/resource_dialog.rs'
TASKS={}
def group(task,rows):
    for k,question,*spans in rows:TASKS[k]=(5,task,question,*spans)
group('M4-MEDIA',[
 ('excerpt-arrival','从打开另一本书到正确页面到达，选取标记会在哪些中间快照被消费。请给出可重复场景。',(B,190,227),(B,276,304)),
 ('excerpt-scope','同一 ID 的文本替换时，什么独立断言能排除把旧摘录位置带到新书。',(B,190,234),(B,294,317)),
 ('excerpt-explicit','用户在等待打开期间手动选择其他摘录，明确保留或撤销旧选择请求的最小改动。',(B,200,236),(B,596,626)),
 ('excerpt-zero','空摘录或无当前书的短暂状态下，旧钉选会保留多久，什么负例能辨别错误的恢复。',(B,190,227),(B,289,309)),
 ('excerpt-unavailable','目标书丢失或其篇章变更时，打开来源和跳转按钮应该如何维持一致。',(B,265,326),(B,594,622)),
 ('excerpt-match','成功打开来源时如何确保选择原摘录，而非碰巧匹配当前书最新一条。给出至少两条摘录的控制组。',(B,190,232),(B,290,306)),
 ('excerpt-noop','如果状态更新只重建了当前书对象，未更改 ID 和摘录总数，判断是否可能清除待定位目标。',(B,188,219),(B,286,302)),
])
group('M1-SAVE',[
 ('restart-owner','重开窗口使用 owner.pid 是否确实错误，逐分支对照正常关窗与意外退出。',(W,96,143),(M,190,223)),
 ('restart-proof','判断工作区首次启动和重开占用哪一进程，用最少外部观察量证明，保留原契约。',(M,196,231),(W,96,146)),
 ('closed-command','核对成功关窗后第二次启动是否仍带管理参数，明确哪些输入决定实际打开者。',(W,78,128),(M,195,212)),
 ('changed-file','核对交接后的只读持久化断言能否区分已确认和未确认状态，指出独立证据来自何处。',(W,55,84),(W,115,147)),
])
group('M1-CI',[
 ('web-doc-pair','同时核对两套发布说明是否错误限制桥架构，已有包的最小可移植说法是什么。',(I,47,62),(I,91,105),(C,135,170)),
 ('pack-control','定位 Python 打包交互测试中适合插入用户提示回归的位置，使原说明会失败且通用说明可通过。',(P,1,73),(I,89,108)),
 ('pack-launch','梳理主发布和交互发布 Web 入口与静态预览的差别，明确只可改动哪些用户提示。',(I,50,73),(C,135,168)),
 ('pack-language','只从打包器事实给出验证启动前提的操作步骤，区分系统名称和可执行文件支持的 CPU。',(I,76,117),(C,154,175)),
])
group('M1-BEHAVIOR',[
 ('grid-observer','表格的默认行没有背景时，如何用可见属性证明浅色主题应用到了表格，避免空值误判。',(S,312,328),(Q,146,200),(T,41,63)),
 ('tab-selection','如何验证主题切换前后激活标签未变且显示颜色更新，不直接调用应用状态写入。',(S,174,189),(S,221,234),(T,42,70)),
 ('page-selection','能否在当前分页覆盖中加入浅色切换，保证排序、页码、页面显示行未丢失。',(S,311,340),(T,45,82)),
 ('dialog-state','弹窗单独切换页面主题后再打开，何处可以确保取消不重置此前保存状态。',(S,359,390),(T,85,99)),
 ('chart-scope','核对图表和 Trace 接收的主题能力，与表格区别处理，判断是否需要扩大公用组件改动。',(S,313,340),(Q,207,249),(Q,260,286)),
])
group('M4-SOURCE',[
 ('update-contract','对已确认的 Reader 更新，核对发起和应用时分别依赖哪些条件，区分代码未提供的信息。',(F,365,385),(F,428,456),(F,593,652)),
 ('current-review','核对动作与当前复核状态在应用时如何关联。仅判断既有契约可达路径，给出正向验证。',(F,427,453),(F,525,549),(F,593,642)),
 ('resource-owner','区分持有资源、读取和展示的现有职责，确定复核材料是否足以裁决；信息不足请列出缺失的具体函数。',(R,65,137),(F,327,372)),
 ('dialog-lifecycle','桌面应用在异步读取期间切换站点，确认原 UI 的更新和清理时点，给出可见状态验收。',(D,64,125),(D,175,219)),
 ('dialog-cancel','取消和给定接收者消失后，应在何处观察取消提示，避免为旧请求重复发布结果。',(D,127,178),(D,181,221)),
])
def witness(k):
    return {'M4-MEDIA':'旧测试分支复核提出打开摘录来源的定位可能被无关刷新消耗。只审本次材料，不预设结论。','M1-SAVE':'旧复核质疑重开时的 PID。给定的是脚本和入口的真实两个分支，请独立确认。','M1-CI':'实包 Linux arm64 的 Web 桥已启动交互，说明中却有硬编码的 x86_64。','M1-BEHAVIOR':'实测四个组件未接主题。中间试验表格行无背景属性，表头颜色能观察。只允许应用和测试变化。','M4-SOURCE':'仅检查当前正常流程的状态归属和用户反馈。不推断未提供的方法，不能批准合并。'}[TASKS[k][1]]
