"""Counter-experiments for disputed review results and genuine host failures."""
P='crates/cavetto-foundation-host/src/'
D=P+'feed/resources/delivery.rs'
G=P+'feed/resources/tests.rs'
M=P+'workspace.rs'
A=P+'provider_access.rs'
S=P+'save/admission.rs'
SUB='apps/foundation/reader-registered-resources.ts'
READ='apps/foundation/reader-online-subscriptions.ts'
T='tests/ts/run-reader-online-subscriptions.ts'
V='tests/ts/run-live-intervention-and-replay-e2e.ts'
J='shared/scene.js'
K='packages/cavetto-devtools-redux/index.js'
C='crates/cavetto-runtime/src/controlled_dependency.rs'
R='apps/settings-redux/store.js'
B='tools/e2e/run-web-article-receipt.py'
W='tools/e2e/web_canvas.py'
TASKS={}
def cases(topic,rows):
 for key,goal,*parts in rows:TASKS[key]=(5,topic,goal,*parts)
cases('M1-SAVE',[
 ('ordinary-path','给出反例判断内置桌面确认是否必须走实时签名证明，严禁破坏已有内置授权。',(A,734,782),(S,64,91),(A,1028,1050)),
 ('early-failure','复核签名挂载解析错误能否引发普通存储回退。联系真实登记函数，不从单一分支推断结果。',(A,740,760),(S,65,108),(A,334,349)),
 ('live-proof','核查已验证确认对应的同一审批是否可能在换代后重用，需要哪一种真实负面场景。',(A,482,532),(A,902,936)),
 ('request-role','区分用户点击最终确认、review 阶段和普通内置首登，给出具体前置条件。',(A,163,184),(A,635,659),(A,788,850)),
 ('registration-owner','真实宿主首次登记依赖哪些作用域一致性，现有绑定测试是否覆盖。',(M,1048,1106),(S,76,110)),
 ('no-side-effect','文件写入受阻与审批登记受阻时，测试能否排除多余文件和任务。',(A,1030,1080),(S,65,95)),
])
cases('M4-SOURCE',[
 ('pending-before','复核替换测试缺失正向断言的问题，基于实际方法提出两行可执行的断言。',(G,126,143),(G,257,283),(D,112,139),(M,439,474)),
 ('old-vs-new','替换后使用旧 id 与新 id 完成时的失败是否来自不同身份，如何区分。',(D,85,142),(G,253,291)),
 ('retire-changed','旧回复晚到能否擦除新请求，给出可观测的顺序验收。',(D,128,182),(G,258,293)),
 ('snapshot-revision','反证所报小数和超界 revision 进入已提交状态的问题。检查共享解码器是否已拒绝。',(SUB,54,67),(READ,60,74),(READ,93,114)),
 ('snapshot-title','交叉核对空标题、空分页、冲突文章是否会显示为有效缓存。',(SUB,52,66),(READ,74,115)),
 ('directory-key','只依据订阅、注册和审核三张表给出重名源或重复 URL 保守恢复的局部验收。',(SUB,67,107),(T,240,278)),
 ('refresh-overflow','最大安全 revision 为有效历史，递增禁止溢出。观察替换失败后是否保留旧缓存。',(SUB,30,65),(READ,115,148)),
])
cases('M3-TOOLS',[
 ('stub-consumption','对比 storage 消费和 settings.api 的模拟返回解包，检查真实路径可能在哪个 await 退出。',(R,153,211),(J,765,804),(K,208,242)),
 ('runtime-budget','对照真实受控依赖在第二次调用对单次 fault 的处理，是否需要移除覆盖。',(C,8,88),(V,109,133)),
 ('observed-trace','从 SDK 操作回执与 Runtime 事件的对应关系，给出一次失败的无敏感信息定位策略。',(V,145,178),(C,8,50)),
 ('selection-path','宿主是否发送了点击根信息，如何用现有受控依赖测试排除错误的主张。',(C,90,162),(V,144,174)),
 ('sdk-stub','返回对象只有 stub_response 时 baseQuery 可否依赖 override.failure 或错误分类，指出实际分支。',(K,208,268),(V,135,155)),
 ('host-event','只核对 JS 到宿主请求何时挂起、何时结束。提出一个不暴露载荷的完成观测。',(J,766,827),(R,157,178)),
 ('request-commit','给出保存进行时修改 endpoint 后成功提示与当前设置错配的确定性复现实验，不需要外部服务。',(R,27,81),(R,151,222),('apps/settings-redux/App.tsx',181,190)),
])
cases('FTR-ECO-003',[
 ('save-click','点击 save-as 前状态变更与可见画面未同步的证据，如何保留用户输入原条件。',(B,72,95),(W,119,162)),
 ('save-storage','定位该次尚未弹出目录选择和后续替换/删除验收之间的时间边界，确定可排除的条件。',(B,137,191)),
 ('paired-page','点击后是否已有业务成功但观测脚本错误，基于快照查找条件提出一个可区分的反例。',('tools/e2e/run-web-article-pair.py',39,61),(W,119,162),(B,73,96)),
 ('receipt-ready','核对 DOM、controller 和 Worker 就绪条件，首个用户动作是否早于应用真可用。',(B,126,181),('tools/e2e/run-web-article-pair.py',15,59)),
 ('save-backend','只评价 IndexedDB 和 OPFS 结果能否按当前位置独立归因，不把一次超时视为存储损坏。',(B,20,72),(B,186,210)),
])
def witness(key):
 t=TASKS[key][1]
 return {'M1-SAVE':'局部审查提出，在无挂载或挂载解析错误时可能降级为普通保存。原生内置保存仍应可用，实时验证分支不可降级。',
 'M4-SOURCE':'注册替换测试缺少正向控制。应用实测注册来源的版本号测试，1、2、最大安全整数恢复，小数、越界和非数字共8种无效输入未恢复。',
 'M3-TOOLS':'Xvfb Redux 故障提示已出现，第二次点击后 saved-toast 在 6 秒内未出现。不可修改时限或去掉测试。不可传递会话信息。',
 'FTR-ECO-003':'正式 Web 的 OPFS 组在 collect 已显示 Autumn 后，点击 save-as 等待 picker-title 超时。相同脚本同一版本后续 12 个对照场景均通过。'}[t]
