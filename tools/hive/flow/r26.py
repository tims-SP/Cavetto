"""Functional controls for remount, input and two reported review discrepancies."""
L='tools/e2e/run-linux-registered-save.py'
H='crates/cavetto-dev-host/src/bin/cavetto.rs'
D='crates/cavetto-dev-host/src/desktop/managed/mounted.rs'
W='tools/e2e/run-web-books-chapters.py'
B='platforms/web/cavetto-foundation.js'
M='tools/e2e/uikit_remount.py'
T='tools/tests/test_uikit_remount.py'
X='tools/tests/test_uikit_remount_trace.py'
U='packages/ui-kit/solid/motion.tsx'
C='tools/e2e/run-web-carousel.py'
TASKS={}
def entry(k,f,g,*parts):TASKS[k]=(5,f,g,*parts)
def motion(k,g,*parts):entry(k,'M1-REMOUNT',g,*parts)
def input_case(k,g,*parts):entry(k,'M1-SCROLL',g,*parts)
for key,g,parts in (
 ('normal-owner','用户正常关窗后再次打开，哪个进程成为窗口拥有者？审查建议改为一律重取子进程。逐个分支核对并提出最小身份断言。',[(L,68,149),(H,190,232)]),
 ('unexpected-owner','在非正常退出且管理器取得回执之后判断窗口归属。区分管理器自己继续初始化与再次派生，核对一律改为子进程的建议。',[(D,166,238),(H,190,230),(L,105,146)]),
 ('close-failure','正常关闭与恢复时，原脚本如何断言无意外重启？指出能区分两个路径的一处额外对照，不增加人为等待。',[(H,194,217),(L,83,153)]),
 ('observation-owner','脚本读取文件和界面时如何界定恢复完成？识别 PID 并不足以证明的结果，提出必须保留的验证。',[(L,1,69),(L,115,152),(D,119,152)])):
    entry(key,'M1-SAVE',g,*parts)
for key,g in (
 ('absence','审查建议损坏偏好后读取 viewPreferences.value。判断缺失外层字段与 value 为空分别由哪些具体分支产生。'),
 ('saved-view','前一章节、另一本书与损坏设置会否共用同一组偏好？指出如何用实际持久化状态证明被选中的书生效。'),
 ('reset-view','如何在设置损坏后验证既未发送旧偏好也未错误清空其他状态？列出一组最小正反断言。'),
 ('reload-view','若用户在错误提示后再次设置，哪些状态和重载步骤能证明落盘？指出与仅刷新画面之间的可观察区别。')):
    entry(key,'M4-MEDIA',g,(W,56,134),(B,3078,3161))
motion('dispose-owner','哪些清理在 Solid 卸载时发生，哪些必须由运行时完成？从轨道声明消失到所有权图收敛，指出可测断言。',(U,84,165),(M,47,98))
motion('active-track','当前切页前是否保证了活动动画？若需要验证在主动动画进行中卸载，指出现有序列缺少的一步和准确时机。',(M,48,97),(M,206,294),(T,34,60))
motion('panel-repeat','判断重复循环的最终几何与首轮是否可比。提出受滚动、容器尺寸变化影响时适用的局部对照。',(M,125,168),(M,224,303),(T,85,108))
motion('parent-offset','如何将动态父级位移与内容本身位移区分？从当前边界和像素检查找出最小可落地的父级偏移夹具。',(M,69,127),(U,129,177),(T,65,85))
motion('hidden-view','隐藏状态变更如何重放？分清状态模型变化、重新挂载和显示身份复用，设计不依赖快照绝对时间的测试。',(M,172,211),(M,216,303),(T,82,108))
motion('source-lookup','一个节点移除后什么证据才能证明定位映射也被回收？检查错误分类和被测节点是否能排除其他诊断。',(M,27,48),(M,184,227),(T,24,45))
motion('closed-dialog','如何证明关闭的是目标弹窗而非背景变化？检查局部像素对照与持久性，给出现有断言的反例或确认。',(M,98,129),(M,228,279),(T,107,130))
motion('reverse-track','双向共享动画中先移除原节点，逆向退出时的身份与几何哪些已有独立验证？提出最小失效轨道。',(X,143,210),(M,64,112),(U,123,178))
motion('overflow','当前环形跟踪记录溢出是否能解释为丢失？给出超过容量但仍完整与实际丢事件两种判据及实测建议。',(X,22,109),(M,168,212))
motion('presence-delay','元素离开动画过程中短时间重新挂载，旧定时器能否让现有元素消失？按代码找出是否有取消与清理，补充配对断言。',(U,255,410))
motion('resize','窗口尺寸改变后如何区分代理停留与重新布局导致的正常偏移？从当前采样点设计一次可插入的对照。',(M,72,129),(M,170,217),(M,236,303))
motion('cost','据循环保存的信息，哪一项可捕获资源线性增长，哪一项还缺少观测？设计短期重复与长会话的验收界限。',(M,126,168),(M,213,305),(T,79,117))
input_case('touch','触屏拖动路径如何证明使用触摸而不是鼠标走了同一路径？设计可独立采集的可观察对照。',(C,47,129),(C,152,210))
input_case('momentum','释放后到最终稳定帧的顺序是否有可重复判据？审查当前哪个检查证明了惯性，哪些只证明最终选中。',(C,54,110),(C,134,207))
input_case('hit-coordinate','坐标转换在容器偏移时如何验证？指出触摸和鼠标测试需共享的尺度来源及最小误差对照。',(C,37,126),(M,171,214))
input_case('navigation','快速切换标签后控件重新挂载，再次操作时怎样避免读到前一选择的稳定帧？列出需记录的身份与递增值。',(C,35,94),(C,146,220),(M,128,168))
input_case('evidence','图像、选择状态和可见位置之间哪两类证据是独立的？按现有记录指出实际验收里最值得先补的一条断言。',(C,76,140),(C,166,267))
def witness(key):
    return '04eae8fa 实际产品候选，研究真实可达行为与可证伪测试，不扩展用户权限，不代替真机验证。Linux 注册保存三种模式和 Web 章节脚本有过实测；审查提出了相反解释，必须结合代码判断。'
