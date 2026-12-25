"""Closed evidence questions to fix the shipped Settings demos on Linux and Web."""
R='apps/settings-redux/App.tsx'
S='apps/settings-solid/App.tsx'
TR='tools/tests/test_settings_redux.mjs'
TS='tools/tests/test_settings_solid.mjs'
C='packages/ui-kit/solid/calendar.tsx'
I='packages/ui-kit/solid/inputs.tsx'
B='packages/ui-kit/solid/base.tsx'
T='packages/ui-kit/tokens.ts'
Q='packages/ui-kit/solid/collections.tsx'
L='tools/package_interactive.py'
D='tools/tests/test_uikit_calendar.mjs'
TASKS={}
def add(items):
    for name,question,*ranges in items:
        TASKS[name]=(4,'FTR-UIK-004',question,*ranges)
add([
 ('redux-root','定位默认深色底标题接近不可见、窗口下半区纯白的最小共因。仅修应用侧。',(R,79,107),(S,171,200),(B,292,303),(T,7,45)),
 ('redux-outline','浅色下 Reset 与模式按钮不可读，检查哪一层丢失主题，并保留按钮外观变体。',(R,135,180),(B,40,69),(T,101,149)),
 ('theme-toggle','确认切换主题不会重置已编辑、已保存和故障重试的状态，指出现有验收缺什么。',(R,75,105),(R,133,158),(TR,13,32)),
 ('layout-test','定位真实主题改变后可在应用测试观察的最少独立事实，不假设字号和颜色数值。',(TR,12,33),(R,84,104),(B,40,69)),
 ('solid-calendar','日历应能容纳完整七列和前后月导航。比较自然尺寸、固定列宽两种局部修复，说明如何实测。',(S,236,245),(S,292,308),(C,277,315),(B,100,118),(T,166,181)),
 ('grid-end','怎样通过真实 DOM 之外的实际场景检查最右日、上个月和下个月可用，避免点击其他同名按钮。',(S,292,308),(C,235,313)),
 ('week-geometry','判断单宽变化是否足以容纳日历行、星期行与月份标题，区分外框和内边距。',(C,243,315),(T,167,181),(S,290,307)),
 ('calendar-skin','日历在主题切换后的选中日、范围边界及导航按钮分别使用哪个输入，明确最小修复。',(S,292,308),(C,235,300),(C,322,360)),
 ('theme-input','两种示例的文本框主题如何传给控件，是否需要改变未传 theme 的公用默认值。仅收敛到局部行为。',(I,43,88),(S,236,249),(R,111,128)),
 ('theme-switch','开关和复选框分别怎样把选中值、可读颜色和事件传递给宿主，新增主题时要保留什么。',(I,135,181),(S,245,262),(R,121,138)),
 ('theme-menu','展开后切换主题，Select 的按钮、菜单和当前值能否一致更新，给出应用级观察点。',(Q,177,227),(R,112,134),(S,260,278)),
 ('badge-tone','区分徽章颜色与标题主题继承，实现默认和故障两条路径的最小一致修改。',(B,85,100),(R,87,108),(S,185,202),(T,7,53)),
 ('retry-color','保存失败后的提示和重试按钮有没有绕过现有自选主题。给出不更改故障时序的验收。',(R,98,118),(R,139,158),(B,119,139),(TR,19,26)),
 ('schedule-event','Solid 选择日后状态是否可被测试独立观察，是否应以页面文案作断言。',(S,55,92),(S,294,307),(TS,12,25),(C,322,361)),
 ('held-editor','输入新内容、切肤、再保存时验证原字符串的最少动作。不要调用真实网络。',(TR,14,33),(R,85,103),(R,112,153)),
 ('held-page','数据页切换主题后如何检查旧分页和当前行，避免只验证初始挂载。',(TS,19,58),(S,184,210),(S,308,338)),
 ('button-theme','检查 outline、secondary、主按钮是否都能通过公共 theme 属性刷新，哪些 properties 是静态快照。',(R,137,180),(B,40,81),(T,108,158)),
 ('stage-contract','已发布 Linux 启动器为何可能显示 Redux Toolkit 标题却未启用调试专用依赖，区分正式界面与调试流。',(L,12,48),(L,77,118),(R,65,106)),
 ('cold-switch','如何证明 UI 变化并非启动动画，能验证两次主题切换的最小真实窗口证据。',(S,173,217),(R,83,106),(T,7,50)),
 ('sample-default','不改三个入口名称，明确同一二进制实际加载哪个独立包的可靠证据。',(L,14,64),(L,77,118),(S,177,197),(R,83,107)),
])
def witness(k):
    return ('真实 Linux arm64 发布包，X11 CPU，初始窗口 960×680。Redux 标题深色底黑字，图像下部从 y=404 纯白；切到浅色后 Reset 和模式按钮接近不可见。'
            'Solid 日历卡片右边界 x=944，最右列与向后箭头部分出界。用户期望两个示例都可交互；只提本题最小可运行检查，不要重复其他问题。')
