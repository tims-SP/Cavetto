"""Cross-check actual adjacent modules before proposing new work."""
D='crates/cavetto-dev-host/src/'
F='crates/cavetto-foundation-host/src/'
P='tools/e2e/'
C=D+'bin/cavetto.rs'
R=D+'sm_host/desktop/resource_dialog.rs'
T=R[:-3]+'/tests.rs'
G=R[:-3]+'/prompt.rs'
V=D+'sm_host/desktop/resource_confirmation.rs'
H=D+'sm_host/desktop.rs'
W=F+'workspace.rs'
M=D+'desktop/managed/mounted.rs'
A=D+'desktop/managed.rs'
L=F+'feed/resources/delivery.rs'
S='platforms/web/site/start.js'
I='platforms/web/site/index.html'
B=P+'run-web-board-pages.py'
U=P+'run-web-product.py'
Y=P+'run-web-board-recovery.py'
X='tests/ts/run-contract-and-parity.ts'
J='tools/tests/test_uikit_parity.mjs'
Z='packages/ui-kit/solid/'
TASKS={}
def add(k,t,q,*parts):TASKS[k]=(5 if t in ('M1-CI','M1-REMOUNT','M1-RECOVERY') else 4,t,q,*parts)
def read(k,q,*parts):add(k,'M4-SOURCE',q,*parts)
def host(k,q,*parts):add(k,'M1-REMOUNT',q,*parts)
def web(k,q,*parts):add(k,'M2-BOOT',q,*parts)
def kit(k,q,*parts):add(k,'M1-CI',q,*parts)

read('receiver-reset','核对“弹窗打开失败后一定残留 review”是否能由状态持有者证明。给出清空后再次打开的可测断言。',(R,58,72),(R,119,177),(H,91,155))
read('review-ownership','由调用栈判断 Prompt::open 失败前，读取开始状态是否已经发布到 Workspace。只对可见的所有者下结论。',(R,136,178),(W,411,444),(L,193,230))
read('prompt-result','检查本机对话框命令不可用、无法启动和返回取消三条路径的可见结果。找最有辨识度的单一正反对照。',(G,1,105),(R,145,178))
read('review-slot','核实新请求在正常取消和清空接收状态之后能否再次建立；提出只使用已有测试资源的回归步骤。',(H,123,158),(V,25,67),(R,62,70),(T,110,145))
read('projection','本机打开弹窗失败的错误沿哪一层回到 UI？判断是否有可达的永远忙碌状态，指出所需的缺失上下文。',(H,422,468),(R,155,180),(W,415,440))
read('request-clear','核对普通关闭、取消中途操作、投递完成后的清理是否对外一致。只找仍能通过正常界面操作触发的问题。',(R,71,119),(R,177,220),(T,150,211))
read('second-open','评估测试能否证明不同来源依次打开时对话框选择和显示名称互不串用。断言须是已有程序可观察值。',(T,105,215),(R,29,57))
read('cached-result','从真实构建的业务测试核对缓存替换失败后 UI 与文件的一致性，指出测试是否只检查一个维度。',(F+'feed/resources/tests.rs',171,231),(L,249,292))
host('unix-guard','核对非 Unix 目标是否真的会编译 trusted_save_mounts_are_only_for_the_bundled_workspace。在模块层和字段层分别追踪 cfg。',(C,25,54),(C,351,404))
host('observer-retry','聚焦正常的短暂发送失败。核对失败后下一轮同一对登记能否重试，测试能否区分失败更新 last 的错误实现。',(M,86,101),(M,133,163),(M,241,278),(A,442,454))
host('missing-notify','判断在正常进程退出前最后一次通知写入失败能观察到哪些指标。仅讨论可用性、最后可见消息的定义和测试，禁止更改身份规则。',(M,86,101),(M,145,165),(M,193,239),(A,445,453))
host('exit-drain','复核结束时排空待处理通知与 wait 顺序，区分先退出、后退出两种日常时序，说明现有 burst 测试覆盖边界。',(M,192,238),(M,311,370))
host('read-queue','针对两条连续有效通知，消费端首条或末条生效的断言是否明确。核对实际读取循环，区分没有新值和通道关闭。',(A,238,283),(M,193,239),(M,347,370))
host('repeated','对相同两端重复登记，查明去重是按单端还是成对。评估遗漏最后重复登记是否影响可见结果。',(M,87,98),(M,140,166),(M,241,276))
web('retry-visible','验证“startup 已隐藏且 retry 可见仍会误报启动成功”这一假设。必须结合 retry DOM 祖先和实际失败处理，区分属性与可见性。',(B,39,51),(I,13,32),(S,1,32),(S,97,132))
web('after-start','启动完成后仍有动作。判断脚本是否可能仅因隐藏启动页就通过整条用例，指出实际画布操作的第一项有力断言。',(B,41,90),(U,87,122))
web('restart-offline','正式静态站点断网重开能否确认加载的是同一应用和真实保留数据？给一个既有断言或缺少的数据对照。',(U,152,244),(S,40,74))
web('idb-selection','比较 OPFS 与 IndexedDB 两次用户操作的证据，判断能否识别意外回退到同一后端。',(B,29,46),(B,68,92),(Y,99,124),(Y,211,236))
web('board-reopen','核实仅重开和正常恢复的测试验证的是同一个结果还是不同结果，隔离一项用户可观察差异。',(Y,165,256))
web('row-page','40 条阅读条目的分页、检索和删除后回流是否存在不可达分支，指出一个使测试更具辨识度的内容断言。',(B,1,25),(B,45,92))
kit('public-and-group','核对独立 TS 命令与完整 Node 路径验证的层次。保留各自独立运行能力，识别已有链接器检查能否复用。',(X,196,232),(J,1,36),(Z+'index.js',1,37))
kit('alias-resolution','对组件文件仅将 Button 别名化的临时对照，列出公共入口、单组导出、合计注册表哪些断言会先失败。',(X,197,225),(J,11,34),(Z+'base.jsx',1,20),(Z+'index.js',1,24))
kit('separate-entries','对 index.js 和 index.jsx 直接核对导出时，保留原有分组入口覆盖有什么价值？给一个公共入口通过、分组入口不通过的可运行情形。',(J,11,34),(Z+'index.js',1,102),(Z+'base.jsx',1,20))
kit('count-and-names','比较只核对 81 和按名称唯一性对齐。给一个能独立证明差异的最小注册表对照并指明已有覆盖。',(X,196,224),(J,1,34))
kit('report-provenance','检查导出核验失败能否可靠中止本轮 parity 报告发布。保留 CLI 输出和原有渲染基准语义。',(X,9,28),(X,193,265),(J,12,33))
def witness(k):
    return 'ab7581fe 的 31 个同版宿主场景已完成。静态站点使用真实 Chromium，桌面工作区使用 Linux X11，均未运行非 Unix 原生应用。只对给定源码可确证内容下结论，不能由一次通过推定所有情况。'
