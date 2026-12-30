"""Independent diagnoses of a package-only Reader test failure and its platform assumptions."""
D='crates/cavetto-foundation-host/'
B=D+'src/'
C='crates/cavetto-capability-gateway/'
F=B+'feed.rs'
T=B+'feed/tests.rs'
R=B+'feed/request.rs'
W=B+'workspace.rs'
G=C+'src/file_dialog.rs'
L=C+'src/file_dialog_linux.rs'
core='crates/cavetto-core/src/file_import.rs'
man=(D+'Cargo.toml',15,44)
dev=('crates/cavetto-dev-host/Cargo.toml',42,67)
gate=(C+'Cargo.toml',13,29)
host=(L,17,42)
support=(G,39,88)
cfg=(G,504,543)
select=(F,175,227)
state=(F,234,280)
touch=(R,48,99)
fixture=(T,994,1022)
management=(W,199,218)
update=(W,584,642)
auth=(core,128,179)
TASKS={}
def case(key,goal,*parts):
    TASKS[key]=(5,'M1-CI',goal,fixture,*parts)
case('resolver','Linux 只测 foundation-host 与和 dev-host 一起测，两个构建的特性如何区分？给出最少的 cargo tree 验收条件。',man,dev,gate)
case('scope','若使用 Linux 专属 dev-dependencies 支持用例，哪些生产边界仍可从依赖图验证？列出增加和不应增加的依赖。',man,dev,gate)
case('no-display','Linux 门户已启用但无 DISPLAY 或 WAYLAND_DISPLAY。为什么已有 D-Bus 会话不够？给出可确认的失败位置及两组环境。',host,select,auth)
case('fallback','有显示器却无会话总线，选择文件和打开目录能否分别工作？如何让环境前提缺失成为明确的诊断？',host,support,cfg)
case('stub','未编译门户的 Linux 适配器和已编译却缺少运行条件，哪些信号可从当前 API 区分？禁止增加生产接口。',support,cfg,host)
case('synthetic-platform','给 DesktopContext 设置 android 后，在 Linux 单元测试里到底走哪个平台？列出能证明由宿主决定的断言。',select,management,cfg)
case('current-source','Welcome / Local / Legacy 中哪一种不会被允许打开？如果故意改变初始来源，应观察状态和操作有何不同？',select,state,touch)
case('independence','将管理 UI 关掉并保留有效文件选择，如何证明两者独立？给出应该失败的单点变更。',select,management,touch)
case('stale-press','已渲染可打开，分发前取消文件选择能力。按调用栈列出应复核的门槛与最小测试序列。',touch,update,select)
case('switch-back','关闭再重开文件选择，如何在复用同一 Workspace 时证明入口重新出现且未添加站点权限？',update,management,state)
case('active-reader','同一 Reader 权限在进入和离开前台后，能否仍从隐藏页面打开选择？指出补验与现有断言的差异。',touch,(F,286,324))
case('document','已授权文件选择却缺活动调用方，哪层应拒绝？从公开 API 找出可测试的最小边界。',auth,select)
case('source-legacy','将普通内置来源换成显式来源，现有 Android 相关断言中哪项最能防止误放开？',select,(T,1023,1086))
case('ios-route','iOS 测试安装了专属 reader picker，是否能用于替代原 Linux 阳性例？区分接口与已覆盖的条件。',select,(T,348,397))
case('post-cancel','选择错误或取消时应清除哪些状态？用现有单元场景找一处确实未覆盖的状态保留边界。',(T,934,992),touch)
case('android-only','本用例证明了哪些跨端契约，哪些必须通过 Android 实机才能确认？列出可验证证据，避免把 Linux 特性当作移动依赖。',select,(C+'src/file_dialog_android.rs',1,32),cfg)
case('retire','新 Reader 接替拿着旧选择器的实例，结合既有回归指出一个必须继续为拒绝的控制路径。',(T,1368,1415),touch)
case('opml','在管理入口关闭时验证 Open 和 OpenOpml 互不代替的精确条件。列出当前试验还缺的前提。',touch,(R,100,139),select)
case('ci-build','现有工作流在哪些构建中统一特性？如果只测试单个包会错过什么条件？给出能暴露遗漏的最小额外执行范围。',man,dev,('.github/workflows/cavetto-cross-platform-runtime.yml',113,140))
case('isolated-test','能否不改生产代码、不修改环境全局状态也不提前 return 的前提下保持阳性断言？比较外部测试前提与测试注入的真实覆盖。',host,cfg,select)
case('inactive','当真正的平台不提供选择器，但传入上下文表示有入口时，该如何用独立进程验证负向行为？',select,touch,host)
case('stale-support','Runtime 空间、调用方代次、平台文件能力这三类拒绝在 feed_state 中如何合并？证据不足的部分明确标记。',auth,select,state)
case('refresh-trigger','仅 file_picker_available 变化时，Reader 的发布和刷新是否有机会遗漏？对照其他字段指出最小检查。',update,management,state)
case('in-progress','已在选择文件时再请求打开入口如何拒绝，能否由本用例无 UI 同步模拟？',touch,(T,934,992),(F,286,321))
case('feature-parity','在 Linux 仅显式打开 linux-file-portal 能否等价重现此特定正例？指出应排除的其他特性和宿主依赖。',man,dev,gate,host)
def witness(key):
    return '89ef 在相同 Linux 虚拟显示与会话中，单包在 select_file 阳性断言失败，桌面组合通过。请检查当前版本，不要削弱该断言或宣称实机覆盖。'
