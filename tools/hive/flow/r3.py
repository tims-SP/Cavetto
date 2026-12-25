"""Independent blockers based on release/host failures and the pinned delivery queue."""
B='apps/foundation/staging-board.tsx'
E='tests/ts/run-shell-connection-recovery.ts'
C='tests/ts/run-board-list-compiled.ts'
L='apps/foundation/board-list.ts'
R='tests/ts/run-live-intervention-and-replay-e2e.ts'
S='apps/settings-redux/store.js'
V='apps/settings-redux/App.tsx'
X='tools/e2e/run-xvfb-e2e.py'
M='tools/e2e/uikit_remount.py'
A='tools/e2e/uikit_remount_trace.py'
T='tools/verify_remount.py'
Q='tools/e2e/run-uikit-cli-suite.py'
F='docs/product/features/FTR-ECO-003-article-save.md'
TASKS={}
def area(feature,priority,items):
 for key,question,*parts in items:TASKS[key]=(priority,feature,question,*parts)
area('FTR-ECO-003',5,[
 ('read-old','逐步定位只撤保存时按旧 Reader 控件无动作的具体失效条件。保留过期身份隔离。',(B,127,144),(B,337,364),(E,61,82)),
 ('read-vs-save','判断不重新安装整个卡片而仅替换受影响的一个按钮所需的最小不变量。',(B,132,141),(B,165,181),(B,340,364)),
 ('legacy-binding','如果旧格式绑定只按 id 复用，哪些回调会误用旧条目的 canRead 和 canSave，如何约束。',(B,130,143),(B,165,209),(B,339,366)),
 ('view-fence','仅复核分页 DTO 的 cursor、generation、data 和 view，哪些变化必须替换所有操作节点。',(B,72,91),(B,131,142),(L,1,35),(C,53,75)),
 ('read-revoke','补充只撤读取权限、保留保存权限时的原有节点正反例，如何排除伪阳性。',(E,7,39),(E,60,83),(B,342,361)),
 ('unavailable','判定先 storageDenied、后同 id 新数据时旧读/删/存是否仍有效。',(B,98,145),(B,340,365),(E,62,81)),
 ('excerpt-id','核对文章与摘录相同摘要的场景下是否会沿用旧读取对象。',(C,151,190),(L,24,44),(B,340,366)),
 ('board-selection','维持原 head、更换 head、空列表再恢复对 second 选择的影响是否符合现有断言。',(B,98,134),(E,59,82)),
 ('board-draft','只撤文件保存能力时应否保留仍可读条目的编辑草稿，指出最强现有验证。',(B,139,157),(C,76,128),(F,27,29)),
 ('board-query','查询回执晚到时，如何验证查询内容与首条选中目标不会错配？',(B,68,92),(L,111,150)),
 ('board-controls','在修改窗口绑定之后，保留可重试上次保存与本次读取的独立性。提出一个最小黑盒测试。',(B,164,191),(B,398,433)),
])
area('M3-TOOLS',5,[
 ('retry-transition','从保存失败到重新提交，判断是哪一侧决定显示 saved-toast，提出最小现场观测项。',(V,104,116),(V,137,154),(V,182,190),(S,148,198)),
 ('retry-fault','从一次性错误注入的 install、remove 和两次点击判断错误可能复用的条件。',(R,94,169),(S,147,183)),
 ('retry-mode','判断 nativeInput 如何选择，与 X11 实际框架及设置环境的配合。',(R,42,74),(R,131,156),(X,228,256),(X,451,468)),
 ('retry-provider','定位应用访问端口调用与设置 API 结果结构的匹配条件。',(S,116,195),(R,132,149)),
 ('retry-events','核对 Toast 与 fault-alert 渲染和点击 target 退役是否存在可证反例。',(V,89,119),(V,138,189)),
 ('retry-isolation','外部真实会话重放测试首次运行异常时是否会留存干扰下一步，隔离到同一测试流程内。',(R,104,188)),
 ('retry-payload','用户重试保存时更改 endpoint 的兼容性，是否会成功提示错误的值，如何观察。',(S,34,75),(S,152,194),(V,181,190)),
])
area('M1-REMOUNT',5,[
 ('motion-repeat','重复挂载是否能发现同一旧源晚到的帧，给出保持断言可执行的输入。',(M,47,94),(M,123,169)),
 ('motion-trace','对照丢事件与连续归档的差异，判定是否能发现重复或缺口。',(A,12,87)),
 ('motion-proxy','确认弹层裁切后代理与交互验证分辨的粒度，找出真实像素证据要求。',(M,99,127),(M,168,201)),
 ('motion-cancel','仅复核活动轨道直接卸载时有无偏移、残影和无主节点观测。',(M,197,280)),
 ('motion-platform','查清 Web 引擎和 Native 端各自依赖与复用边界，给出本机运行的最小先决条件。',(Q,428,499),(Q,928,955)),
 ('motion-handoff','检查交接时证据是否绑定同一构建和运行条件，给出反例。',(T,1,78)),
 ('motion-budget','复核多轮压力时输入截止时间、内存或窗口成本哪些仍缺可测数据。',(M,126,167),(M,261,305)),
])
def witness(key):
 topic=TASKS[key][1]
 if topic=='FTR-ECO-003':return '原测试在两份独立调试构建中均为 staging-board board-read 得到 null，期望 read_collected second。不要降低任一断言。'
 if topic=='M3-TOOLS':return 'Linux 本地 Xvfb 真实 redux 窗口，完成注入、保存、出现错误提示、重试点击，随后等待 saved-toast 超过 6000ms，禁止扩大时限。'
 return '仓库目录显示验收失败。原始校验单元测试在本机通过，不能据此认定实机验收成功。'
