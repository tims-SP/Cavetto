"""Read the actual pixel comparison implementation, public schema, and runtime clients together."""
G='crates/cavetto-runtime/src/golden.rs'
V='crates/cavetto-evidence-store/src/visual.rs'
C='crates/cavetto-runtime/src/capture.rs'
M='crates/cavetto-dev-mcp/src/schema/ui.rs'
T='crates/cavetto-runtime/src/golden/tests.rs'
F='crates/cavetto-runtime/src/golden/freshness_tests.rs'
TASKS={}
def case(name,goal,*parts):TASKS[name]=(4,'M3-TOOLS',goal,*parts)
pixel=(V,136,216)
schema=(M,99,148)
profile=(V,10,102)
decode=(V,102,137)
geometry=(C,12,89)
actual=(G,298,350)
diff=(G,351,375)
compare=(G,375,425)
threshold=(G,43,83)
tests=(T,1,78)
fresh=(F,177,244)
for key,goal in (
 ('alpha','两像素只在透明度不同或透明像素的颜色不同，差异按哪几个通道计算？给出能区分逐通道与整像素统计的断言。'),
 ('boundary','2×2 图中只有一个像素越界，ratio 等于 0.25 与低于 0.25 应产生哪几项不同的输出？'),
 ('channel','对 0、1、254、255 四个通道差值选择能查出 > 与 >= 错误的最小样本，写出期望 mismatch 与最大差值。'),
 ('diff-png','未变化和变化像素在输出差分 PNG 中具体是什么 RGBA？找能防止整屏填充错误的控制。'),
 ('artifact','匹配、超差但比例合格、真正不匹配，如何验证差异产物的存在性和 outcome 是一致的？'),
 ('dimension','不同宽高但总像素相同，运行时是参数错误还是结果不匹配？应当观察到哪些实际输出？'),
 ('channels','2 个像素，各有多个通道超过阈值，检查分母和比较次数。提出不会依赖误差舍入的精确测试。'),
 ('threshold-wire','从外部输入经过阈值解析到比较结果，整数与小数通道值的行为是否满足声明？找一个可复现的端到端对照。')):
    case(key,goal,pixel,threshold,diff,tests,schema)
for key,goal,parts in (
 ('profile-scale','相同图像尺寸但 scale_factor 不同，真实渲染与外部图片的配置来源分别如何校验？', [actual,profile,compare,fresh]),
 ('profile-gpu','只声明 os 和尺寸的样本与指定 gpu_renderer 的基线，匹配规则是否对称？识别缺失、空值、有效值区别。',[profile,actual,tests]),
 ('capture-geometry','比较 Geometry::parse 与 render_size 的尺寸范围、零值及比例，判断最大像素限制在哪一层生效。',[geometry,threshold,decode,schema]),
 ('mixed-scale','公开工具同时支持 scaleFactor 与 scale_factor。golden 的输入互斥约束与别名声明会否互相覆盖？只就材料作结。',[schema,geometry,actual,(M,1,35)]),
 ('decoded','头部尺寸正确但非完整 PNG，显式导入的 diff、compare 与 update 各自在哪一步确认完整像素？',[decode,geometry,actual,diff,compare,(G,445,472)]),
 ('limit-pixels','16384×1024 与 16384×1025，给出不需要分配完整图片的尺寸校验，指出哪里可以仅检验头部，哪里必须拒绝。',[decode,geometry,(C,342,389),threshold]),
 ('source-label','同一图由用户提供与由非 Web 运行时捕获，哪些来源字段必须可见？给出精确路径与缺失时的失败断言。',[actual,compare,fresh,geometry]),
 ('manifest-default','新条目中的 profile 缺字段是否允许由默认值补全？分别检查加载与更新动作，不能借机修改保存格式。',[(G,93,185),profile,schema,(G,445,496)]),
 ('profile-zero','profile.scale_factor=0、空 os、宽度为零，各自怎样被阻止进入正式比较？挑选一项公开接口最缺的对照。',[schema,profile,threshold,actual]),
 ('update-previous','一次更新已有图片，第二次更新同名条目，如何证明 previousArtifact 引用了本次之前的那一版？',[(G,445,496),(T,79,130),actual]),
 ('update-partial','新增条目只写入 PNG 后清单写入失败时，错误信息是否足以描述真实状态？只为现有分支设计恢复判据，不改文件格式。',[(G,445,496),(T,178,262)]),
 ('source-report','当显式输入图片未指定 profile 时，返回的 profileSource 命名是否与真实来源吻合？给出区分 session_defaults 和用户配置的断言。',[profile,actual,compare,fresh]),
 ('diff-vs-compare','差异比例超过阈值时 golden.diff 和 golden.compare 的返回结果如何区分？要求同时覆盖 ok、matched 与产物。',[diff,compare,pixel,schema,fresh]),
 ('render-coherence','窗口未变但场景重新绘制时，哪些捕获必须接受，哪些需返回 FRAME_CHANGED？给出与像素差异分离的控制。',[(G,225,298),(F,63,118),fresh]),
 ('device-scaling','非整数缩放后物理图像尺寸与逻辑宽高取整是否一致？提出可复验的分数输入与实际尺寸对照。',[threshold,geometry,profile,actual]),
 ('schema-source','显式只提供预期样本、没有实际样本时 diff 和 compare 分别走什么路径？从工具描述给出可以收窄的措辞。',[schema,actual,diff,compare,('crates/cavetto-dev-mcp/src/lib.rs',68,79)]),
 ('numeric','maxMismatchRatio 的默认值、负数、大于一和有效小数如何跨 JSON 与 Rust 断言？从可达条件选一种尚未端到端验证的有效输入。',[threshold,schema,pixel,tests])):
    case(key,goal,*parts)
def witness(key):
    return 'M3-TOOLS 的对外图片比较契约。仅评估可观察结果、参数、真实验收与样本。已知单元测试覆盖部分无效阈值，请先检查覆盖，不做权限、底层存储或服务连接改动。'
