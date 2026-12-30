"""Concrete design and control tasks selected from the refreshed SDK, capture and renderer lanes."""
A='tools/cavetto-app.ts'
S='tests/ts/run-app-sdk.ts'
P='tools/package-sdk.mjs'
D='packages/cavetto-sdk/package.json'
G='crates/cavetto-runtime/src/golden.rs'
T='crates/cavetto-runtime/src/golden/tests.rs'
F='crates/cavetto-runtime/src/golden/freshness_tests.rs'
M='crates/cavetto-dev-mcp/src/'
C='crates/cavetto-rune-host-renderer/tests/compositor_turns.rs'
TASKS={}
def issue(key,topic,goal,*parts):TASKS[key]=(5,topic,goal,*parts)
install=(S,526,570)
fail=(S,563,613)
cli=(A,66,144)
for key,goal,parts in (
 ('sdk-dirty','安装后向已有目录发起 init，失败后怎样证明用户原有文件逐字节未变？优先找断言缺口，不扩大安装权限。',[install,cli]),
 ('sdk-debug','按两次构建输出与失败断言，核对类型错误后包、映射与清单的保留契约。确定最小不变性对照。',[fail,cli,(S,40,78)]),
 ('sdk-release','发布构建输入不完整时，如何证明不会改变已发布的 debug 产物？指出可复用的现有校验，检查是否缺少 release 的第一次成功。',[fail,(S,613,661),cli]),
 ('sdk-policy','从 validateConfig 真实分支选择尚未覆盖的普通用户配置错误，给出准确的诊断、修复后重试和文件保留断言。',[(A,19,70),fail]),
 ('sdk-archive','临时目录安装到底执行打包产物中的哪一份命令？找出会误用仓库环境而令结果不可信的具体可观察条件。',[(S,15,44),install,(P,1,60),(D,1,37)]),
 ('sdk-offline','前置缓存、npm pack、初始化、独立安装的依赖如何划界？提出可以离线验证的安装链，避免把宿主缓存当成项目内容。',[(S,1,46),install,(D,1,75)]),
 ('sdk-types','按 package.json 声明入口和真实拷贝清单，选择一条 UI Kit 声明依赖需要在干净消费者中编译的成功与失败用例。',[(D,1,75),(P,1,59),install]),
 ('sdk-recover','比较编译错误、无效配置、锁创建失败三者的可观察结果。区分应报告环境失败与产品失败的证据，不把磁盘故障当作预期失败。',[(S,17,43),fail,cli]),
 ('sdk-blank','判断空目录与已存在目录的行为，定位模板或运行时写入中断时应保证的最小回滚单元与验证方法。',[cli,install,(P,43,63)]),
 ('sdk-output','比较 debug 映射与发布产物的边界，评估单看 bundle 内容能否证明声明与原始源码对应及生产模式不附带调试映射。',[(S,43,97),(S,596,651),(A,110,147)])):
    issue(key,'M3-SDK',goal,*parts)
for key,goal,parts in (
 ('capture-source','用户提供已有 PNG 与实时渲染的来源字段应如何区分？找出能覆盖错误分类和来源同时保留的最小接口测试。',[(G,286,350),(F,166,202),(M+'lib.rs',68,79)]),
 ('capture-fresh','画面像素一致但目标窗口已变化，调用方如何区分实际不匹配与过期帧？找出下一条可读的精确错误断言。',[(G,225,282),(F,148,178),(F,201,225)]),
 ('capture-compare','相同场景重绘与窗口回退判定是否互斥？从两类正反回执列出用于 SDK 的最小一致性字段。',[(G,298,350),(F,197,244)]),
 ('capture-update','已有基线与清单同时存在时，失败更新会否改变任一文件？仔细阅读保存顺序和已有测试后判断。',[(G,425,538),(F,246,324)]),
 ('capture-threshold','核对逐通道和比例阈值的边界，设计一组预期相同、刚好越界和格式错误的控制。',[(G,27,94),(G,351,425),(T,1,64)]),
 ('capture-size','用户请求不可用的尺寸或比例时，MCP 描述与运行时限制应如何校验？找出最小可达的差异或证实一致。',[(M+'schema/ui.rs',72,132),(G,43,94),(G,224,273)]),
 ('capture-input','检查用户显式提供真实样本和默认实时截帧时的参数优先级，确定重复输入应被拒绝还是明确处理。',[(G,195,225),(G,289,352),(F,174,202)]),
 ('capture-diff','输出 diff 失败和真实差异如何分别呈现？在不变更产物格式的前提下提出有效状态检查。',[(G,350,425),(T,74,174)]),
 ('capture-schema','检查工具清单描述与运行时的截图、比较、更新行为。定位一个适合负向接口测试的细节，并说明应走哪层验证。',[(M+'lib.rs',65,81),(M+'schema/ui.rs',84,147),(G,201,225),(G,445,496)])):
    issue(key,'M3-TOOLS',goal,*parts)
for key,goal in (
 ('paint-oblique','为已有 90 度测试选取一个非直角旋转场景，推导两个确定远离边缘的内部像素和一个外部像素的窗口坐标及命中结果。'),
 ('paint-nested','复用当前几何，指出哪一处可以加入第二层旋转裁切。给出第一层可见而第二层不可见的像素和命中对照。'),
 ('paint-fraction','引入分数平移时如何保证样本不落在抗锯齿边沿？给出已有矩形上的两组稳定点和相应误差范围。'),
 ('paint-negative','负角度与大角度约简在相同窗口里应满足何种等价关系？设计一对非直角输入及相应预期。'),
 ('paint-old','当前测试按相同可见变换循环。改变角度后如何发现上一帧内容残留与旧命中缓存？指出最小反例与必须刷新的坐标。'),
 ('paint-alpha','在组透明度下重叠的两个子节点是否在正确层次混合？从当前像素断言推导非直角场景下一处能区分错误逐节点透明度的稳定样本。')):
    issue(key,'M1-PAINT',goal,(C,1,123))
def witness(key):
    return '04eae8fa 已有本地回归。SDK 场景曾因磁盘不足在创建构建锁时中断，同版独立重跑全通过。聚焦真实产品功能与可证伪的下一步；仅可对给出的片段定位，不假设其他模块缺失。'
