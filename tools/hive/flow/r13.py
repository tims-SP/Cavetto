"""Question-specific evaluation of real frame, click, scroll and remount evidence."""
from pathlib import Path
P='tools/e2e/'
M=P+'uikit_remount.py'
G=P+'uikit_remount_trace.py'
V=P+'uikit_viewport.py'
C=P+'run-web-carousel.py'
W=P+'run-web-preview-source.py'
H=P+'run-uikit-cli-suite.py'
R='tools/verify_remount.py'
T='tools/tests/test_uikit_remount.py'
U='tools/tests/test_uikit_viewport.py'
A='tools/tests/test_uikit_remount_trace.py'
TASKS={}
def add(key,topic,question,*parts):
    TASKS[key]=(5 if topic=='M1-REMOUNT' else 4,topic,question,*parts)
def mount(key,q,*parts):add(key,'M1-REMOUNT',q,*parts)
def scroll(key,q,*parts):add(key,'M1-SCROLL',q,*parts)
mount('handoff','检查相同宽度而不同所有者能否混淆。设计对照使重复挂载、旧节点复用和新节点可区分。',(R,24,60),(T,85,109))
mount('source','审查两条宿主路径是否真的绑定同一份应用及打包来源，指出证据归属的最小补项。',(R,68,105),(T,137,157),(W,1,23))
mount('carry','判断卸载清空轨道后重新挂载的初始值与保存的模型如何核对，分辨正常恢复和重置。',(M,48,83),(M,170,197),(R,24,34))
mount('stale-motion','区分代理完成和被中断的回执要求，明确真实输入后清理和复用的判据。',(M,69,99),(R,33,62),(T,225,242))
mount('cycles','评估多轮重复覆盖的极限，提出有界观测窗口检查持续增长，避免根据单次收敛作出结论。',(M,128,169),(G,40,79))
mount('pixel','检查颜色对比判据是否会把对话框外的变化当作关闭，给出真实局部掩码对照。',(M,99,128),(T,108,135))
mount('proxy','验证活动代理确实可见并改变指定区域，保证基线、关闭帧和过渡帧不可相互替代。',(M,108,129),(T,184,209))
mount('receipt','确认输入前后边界完整并允许前一次绘制与相邻事件相等，找严格和非严格不等式的临界值。',(M,155,169),(T,158,185))
mount('trace','比较分段导出重叠、缺口和向前清理窗口，提出一项可执行的分段对照。',(G,1,54),(A,1,31))
mount('epoch','检查新挂载同名窗口与前一轮会话如何区分，保留各轮时间与标识唯一性。',(G,48,88),(M,128,154),(T,205,225))
mount('offset','评估父容器中途变化是否已被覆盖，设计真实窗口最小滚动或偏移轨迹，不增加内部事件。',(M,190,252),(V,101,124))
mount('dialog','判断是否同时验证关闭后重开与原本缺失两种路径，定位输入、绘制和语义状态之间的缺口。',(M,247,305),(R,95,124))
scroll('wheel','分析滚轮回执与实际内容位置及着色帧的关系，列出假滚动必须失败的条件。',(H,82,140),(U,17,33))
scroll('reveal','部分裁切控件在滚动限位如何判断已可点击，检查水平裁切的处理。',(V,101,143),(U,61,83))
scroll('restore','避免滚动容器自身坐标不动导致的假恢复，校验切换面板前的真实内容位置。',(V,110,137),(U,80,104))
scroll('intersection','分析屏幕边界、嵌套裁切与隐藏控件的可测范围；给出不能空集合通过的对照。',(V,257,304),(U,145,182))
scroll('position','检查从真实输入到滚动目标可见的收敛策略，会不会将暂时静止视为最终滚动。',(V,153,216),(H,139,159))
scroll('calendar','核对日期跨年后选中、页切换和原有选项的断言，排除用文本相同误判月份切换。',(V,64,101),(U,32,61))
scroll('carousel-start','检查轮播从显示切换到手势输入的前提，给出交互前不能开始计时的场景。',(C,35,104))
scroll('drag','考虑中途反向拖动和松手后页面定位，设计一条补充真实指针动作的判别轨迹。',(C,104,175))
scroll('carousel-end','判断拖动完成后的最终画面证据是否与实际选择关联，区分末帧错误、延迟和抖动。',(C,157,218))
add('M1-focus'.lower(),'M1-INPUT','检查 Linux、macOS 与 Windows 输入焦点如何确认。只有当前真实窗口可接收按键。',(H,199,262),(U,109,139))
add('boot-canvas','M2-BOOT','判断真实浏览器中首帧出现、可响应和状态可观测的测量边界。',(W,1,82),(R,75,94))
add('boot-desktop','M1-RUNE','检查启动描述到第一帧的超时能否真正区分宿主未就绪与应用未渲染。',(H,41,108),(H,267,288))
add('boot-web','M1-RUNE','评审实际源码展示与收到点击对同一 app 的绑定，找可公开复现的输入和绘制闭环。',(W,23,84),(C,200,246))
def witness(k):
    return '当前版本两批回归中，挂载、轨道追踪和视口测试已实跑。本轮只为同提交的 Linux 窗口与 Web Preview 真实验收寻找具体缺口，不以夹具替代宿主，也不把缺失片段当作事实。'
