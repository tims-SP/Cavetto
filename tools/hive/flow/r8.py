"""Prioritize actual interactive and packaging behavior, tied to the six witnessed runs."""
W='platforms/web/cavetto-web-runtime.js'
B='tools/e2e/run-preview-startup.py'
T='tools/tests/test_preview_preparation.mjs'
P='tools/package_interactive.py'
K='tools/package_core.py'
Q='tools/tests/test_package_interactive.py'
M='tools/tests/test_browser_metrics.py'
D='crates/cavetto-dev-host/src/sm_host/desktop.rs'
L='crates/cavetto-capability-gateway/src/file_dialog_linux.rs'
F='crates/cavetto-foundation-host/src/feed/tests.rs'
TASKS={}
def group(topic,questions):
    for name,problem,*parts in questions:TASKS[name]=(5,topic,problem,*parts)
group('M2-BOOT',[
 ('boot-metric','根据采样时点，首次可操作是否可独立于舞台绘制上报，给出不引入计时偏差的断言。',(W,1444,1463),(W,2516,2543),(B,23,43)),
 ('stale-proof','检查刷新后是否会接受上一轮的首次内容帧，验证身份和修订判定是否足够。',(B,23,42),(B,85,117),(W,2446,2458),(W,2528,2538)),
 ('fetch-overlap','并发加载测试可能把哪些未下载的资源当成真实重叠。给出最小无缓存反例，保留合法热缓存。',(B,41,55),(B,100,117),(W,2460,2495)),
 ('paint-cost','根据第五步真实动作，说明如何测量提交到首个有内容帧的等待，不把 CLI 总开销当作绘制。',(B,54,76),(W,1443,1472)),
 ('warm-assert','热启动中时序或重复请求可能逃过哪些检查，需要验证什么用户行为。',(B,29,54),(B,85,115),(T,14,61)),
 ('load-deadline','预加载源失败或卡住时，模块和存储超时会不会被覆盖，验证已有测试反例。',(W,2432,2445),(W,2460,2496),(T,14,63)),
 ('late-preload','源请求比模块慢时什么时候消耗 Worker 预算，怎样与准备预算同时保持一致。',(W,2432,2445),(W,2473,2497),(W,2514,2528),(T,35,63)),
 ('boot-clean','首次请求超时或模块编译失败后是否仍会有旧实例抢占后续控制，检查可观测的清理。',(W,2480,2498),(W,2575,2619),(T,66,97)),
 ('first-ready','首帧已画出但初始遥测未送达时，如何判别真实可操作与启动控制端收到数据，补一项正反例。',(W,2527,2562),(B,23,43)),
 ('phase-overlap','将现有实测中容易重复计时的字段分开，最小记录能否分离主线程等待与 Worker 开销。',(W,2463,2496),(W,2510,2536),(B,34,49)),
 ('screen-check','集合面板是否被错误的同修订帧或前轮动作满足，以当前实际五步验证为限。',(B,53,77),(B,101,116)),
 ('metric-guard','度量导入是否能识别 bool、缺失、无穷与不一致首帧结果，哪些是历史兼容保留。',(M,70,116),(M,132,162),(B,30,43)),
])
group('M1-CI',[
 ('pack-failure','检查缺失、损坏和不匹配的 source map 导致生成不可启动包的路径，限定公开打包入口。',(K,23,45),(P,77,103),(Q,116,148)),
 ('pack-reader','比较同时发布到已有空目录时的保证，是否可能替换他人结果。提出单机可执行的实验，不改生产。',(P,77,92),(P,100,125),(Q,117,132)),
 ('pack-arch','检查真实 Linux arm64 的 Web 包说明是否错误声称其他架构，确定从何处取得架构事实。',(P,1,23),(P,75,121),(Q,93,116)),
 ('pack-argv','对照三个入口检查无参数、Redux、未知选项和工作目录含空格时的等价性。',(P,12,65),(Q,78,118)),
 ('pack-bridge','实际服务入口是否有足够的失败回执来区分桥接器缺失、无法启动和静态文件误用。',(P,46,77),(P,90,118),(Q,206,254)),
 ('pack-abi','静态 Web 与 Preview 对引擎和视频支持的共同契约，是否真的验证部署后可用模块。',(K,99,133),(Q,132,182)),
 ('pack-exec','只检查发布后可执行权限的可达反例，分别判断 Unix 和 Windows 的契约。',(P,67,77),(P,93,118),(Q,213,265)),
 ('pack-rollback','判断中途失败是否会留下不完整的交互包，尤其是第二个应用或二进制失败时。',(P,77,119),(Q,116,134),(Q,210,249)),
])
group('M5-CATALOG',[
 ('scan-urgent','正在扫描时退出的刷新意图要在旧扫描完成后保留一次，比较只维护一次截止时间和额外布尔字段的实现。',(D,284,303),(D,414,442),(D,555,639)),
 ('scan-backoff','复核子进程反复未退出、扫描耗时超过轮询间隔或创建线程失败时有无连续快速重试。给出纯时钟反例。',(D,548,641)),
 ('scan-publish','以一次混合完整和失败扫描结果为例，检验发布失败后是否仍阻断旧入口并能再次恢复。',(D,475,523),(D,590,641)),
])
group('M1-SAVE',[
 ('picker-backend','现有选择文件断言在哪些宿主和功能开关下成立。保持真实门户覆盖，提出可验证的测试分界。',(L,1,47),(F,973,1011)),
 ('picker-matrix','分离 Android 模拟上下文和 Linux 真实能力，定位选文件断言能否在没有桌面时验证反例，禁止简单跳过。',(F,970,1032),(L,19,42)),
])
def witness(k):
    if k.startswith('picker-'):
        return 'Linux 无显示无 portal 的默认构建在 996 行失败；真实带功能的 X11 环境另验，不擅自改授权判据。'
    if k.startswith('pack-'):
        return '本机 Linux arm64 构建；开发套件已通过原始冷暖交互测试。交互分发包单独检查，不把存在文件当成功。'
    if k.startswith('scan-'):
        return '契约允许一次轮询间隔内收敛。意图在活动扫描中可能正好被覆盖，不能把它表述成已确认的权限漏洞。'
    return '固定同包 Chromium CPU 3 次空载、3 次四路负载，冷暖共12次，真实五步均过。第五步 CLI 为 157.09 至 461.96 毫秒，1200 毫秒预算针对交互绘制。冷启动可交互为 0.69 至 1.83 秒。'
