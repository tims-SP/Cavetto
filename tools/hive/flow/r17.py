"""Identify achievable Linux UI and scheduling follow-ups against real host observations."""
R='tools/e2e/'
M=R+'run-linux-manager.py'
P=R+'manager_publisher.py'
U=R+'manager_title.py'
C=R+'manager_compact.py'
X=R+'manager_x11.py'
Q=R+'project_x11.py'
D=R+'run-ecosystem.py'
J=R+'project_sdk.py'
N=R+'run-native-project.py'
T='tools/tests/test_linux_manager.py'
W='crates/cavetto-dev-host/src/sm_host/desktop.rs'
V='crates/cavetto-dev-host/src/bin/cavetto/manager/'
F=V+'mod.rs'
Y=V+'tests.rs'
TASKS={}
def c(k,q,*parts):TASKS[k]=(5,'M1-CJK',q,*parts)
def compact(k,q,*parts):TASKS[k]=(4,'M1-INSTALL',q,*parts)
def cat(k,q,*parts):TASKS[k]=(5,'M5-CATALOG',q,*parts)
c('title-entry','跟踪默认包名与 SDK 名称的分叉。默认安装流程在哪个条件下不会生成 title-rendering？能否直接复用现有入口？',(P,57,89),(M,163,199),(J,107,122),(D,275,294))
c('title-delivery','复核分发的成功是否就能证明四次首帧中文字观测。找出不依赖固定名称且能确证中文抽样的输入条件或遗漏。',(M,167,202),(M,381,421),(D,164,231))
c('title-first','按采样器与激活的执行顺序，首张截图究竟能证明首个绘制帧还是首次观察？如何客观表达漏采风险？',(U,90,161),(M,186,200),(T,98,134))
c('title-redraw','判断四秒窗口内先正确、后缺字、再恢复的失败是否能保留初张、错误张、末张。指出测试覆盖条件。',(U,91,161),(T,97,135))
c('title-heading','确认绿色标题阈值与中文区域可独立判定。固定裁切与文字换行如何出现可重现的误判？',(U,30,90),(T,88,134))
c('title-scaling','对 1.5 倍缩放，哪些像素阈值与窗口尺寸需要重测，哪些校验应保持不变？基于真实脚本给出首先能落地的步骤。',(U,31,91),(N,68,96),(M,187,200))
c('title-coords','在紧凑与宽窗之间选择首个可交付的高 DPI 用例。核对现有屏幕坐标系与点击坐标转换，区分物理像素与逻辑像素。',(Q,85,153),(N,69,91),(N,112,127),(M,108,141))
c('title-equality','现有宽度断言能否排除同一缺省占位符重复两次？指出当前保证的边界和仍可运行的仿真对照。',(U,63,100),(T,82,128))
c('title-invalid','首张与错误张相同时，截图沉淀和点击确认的顺序能否阻止带缺字的结果被标为通过？',(U,95,128),(M,168,216),(T,111,138))
c('title-time','观察区间、最大间隔、首次间隔的计时原点是否足以证明启动耗时？指出应另采集的单一变量。',(U,91,157),(D,38,96),(M,166,195))
c('title-loop','窗口关闭或观测进程先退出时，重试与清理有没有稳定边界，可加哪一条独立的单测？',(U,30,62),(U,128,161),(M,181,202))
compact('compact-select','窄屏预选无需经过文件选择器。当前断言能否确认被选中的应用与最终落盘版本一致？',(C,1,84),(M,81,109))
compact('compact-clean','验证保留数据卸载、取消删除、确认删除和重新安装后的结果，是否存在仅靠移除列表项就会误通过的情况？',(C,24,85),(M,216,260))
compact('compact-resize','对读取布局与按钮位置，核查窗口缩放前后的旧坐标如何失效，给一个最小独立对照。',(M,123,144),(X,212,262),(T,133,169))
compact('compact-session','核查新进程打开前是否已关闭旧窗口和确认上次状态写入。找出反例或已有保证。',(C,22,85),(M,330,362))
compact('first-data','已保存的第一条笔记跨更新与回滚使用的断言是否足以发现回滚后丢失最后编辑？',(M,219,256),(M,295,345))
compact('picker-cancel','取消选择和成功选择是否经不同断言收口？挑出一个能只用隔离 X11 复现的误判或已有保证。',(X,139,212),(M,111,181),(T,145,184))
cat('burst-after-start','在一次扫描中多个请求合并后，下一次扫描期间又有请求。现有状态机是否会吞掉请求？给确定时钟的边界断言。',(W,283,318),(W,620,679),(W,680,719))
cat('slow-finish','当扫描比间隔更长，下一次最早何时真正发起？区分扫描完成时刻与处理响应时刻及用户显式请求。',(W,285,319),(W,622,670),(W,696,720))
cat('while-busy','从收到目录变更到写入下一次调度请求，检查正在扫描时是否会启动第二条线程。列出能观察重复刷新或丢更的证据。',(W,442,476),(W,577,674))
cat('failed-read','目录读失败后首次用户动作采用的是上一次缓存还是重新获取？区分管理器与工作区刷新实现。',(F,79,159),(Y,167,227),(W,614,670))
cat('current-retry','一项卸载完成但列表读取失败，重试是否会重复应用已提交的卸载？跟踪回执、状态、下一次读取。',(F,76,149),(Y,185,264))
cat('partial-catalog','部分记录不可读的列表是否会走空列表提示？优先现有测试能直接证明的分支，找出缺少的用户验证。',(F,80,160),(Y,281,321))
cat('old-selection','更换文件失败后旧选项能否被确认？对比 GUI 选择器和状态机断言，提出可以观测的断言。',(Y,322,361),(M,110,176))
cat('explicit-retry','立即失败后的自动间隔和用户再次请求退避分别如何工作？声明边界并推荐最小实验。',(W,282,318),(W,600,671),(W,692,718))
def witness(k):
    return '同版 Linux ARM64 发行程序，X11 软件绘制。普通 Field Journal 安装无标题采样，独立生态路径的 Cavetto 笔记有 4 次共 765 帧、各约 4 秒且未报告缺字。紧凑流程 17 次点击和 27 张截图。未证明物理屏幕、高 DPI 或其它平台。目录三个 ScanSchedule 单测已通过。仅复核给定证据，不要声称独立实际运行。'
