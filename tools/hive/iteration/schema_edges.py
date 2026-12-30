from agents import *
rt='crates/cavetto-runtime/src/'
mc='crates/cavetto-dev-mcp/src/'
dh='crates/cavetto-dev-host/src/desktop/'
fh='crates/cavetto-foundation-host/src/'
jobs=[]; paths=set()
def add(name,role,goal,items):
 data=[]
 for p,a,b in items:
  paths.add(p)
  data.append(source(p,a,b))
 jobs.append((name,role,goal+' 仅返回 {"finding":"有据可查的事实","test":"一组最小且可运行的正反例输入或 Rust 测试片段","change":"最小修正及正确输入类型","limits":"不能判定内容"}，合计不超过 380 汉字，不猜实现，不更改权限，不添加具体业务特判。','\n'.join(data)))
add('save','review','重新检查双方完整身份去重、通道失败重试和进程退出后读取顺序。',[(dh+'managed/mounted.rs',87,260),(dh+'managed.rs',240,266)])
add('restored','review','检查已选第二个接收应用重启后真实的选择、双代次和回执验证。',[(fh+'save_mounts/tests/registered.rs',36,117),(fh+'save_mounts/tests/registered.rs',259,343)])
add('projection','review','检查 UI 选择器、搜索深度和别名定义在 MCP 与 Runtime 是否一致。',[(mc+'schema/ui.rs',1,76),(rt+'lib.rs',185,226),(rt+'lib.rs',5647,5703)])
add('budget','develop','预算多字段变更如后项不合法，已有项是否应保持原样？给出最小直接测试和修复思路。',[(rt+'jobs.rs',15,36),(rt+'jobs.rs',102,160),(rt+'lib.rs',4160,4175)])
add('store','test','设计符合公开参数契约的 storage.export/cleanup/uninstall 纯输入 schema，注意选项别名、互斥和路径。从不执行清理或卸载。',[(rt+'storage_args.rs',23,154)])
add('observe','test','检查公开观察字段和别名，指出可见的未覆盖回归。',[(rt+'lib.rs',913,997),(mc+'schema/ui.rs',12,55)])
add('clock','test','提炼虚拟时钟方法的实际可选参数、默认值和取值范围，给出一组调用方验收输入。',[(rt+'lib.rs',2342,2453)])
add('trajectory','develop','核实手势、轨迹与录制服务的参数层级和必填字段。',[(rt+'lib.rs',4799,4848),(rt+'stress_replay.rs',1,78),(rt+'lib.rs',2451,2467)])
add('states','develop','按申明和真实消费列出 state.register_provider、read、dispatch 关键字段类型与错误输入。',[(rt+'lib.rs',2504,2545),(rt+'lib.rs',2599,2637),(rt+'intervention.rs',22,67)])
add('fixture','develop','对照 MCP 用户如何调用实际 test_control 和 fixture，找最小结构化描述。',[(rt+'test_control.rs',8,75),(rt+'lib.rs',1906,1961),(rt+'lib.rs',2756,2788)])
add('record','test','明确 record.start 和 ingest 条件字段和默认值；不生成包含实际记录或用户内容的测试。',[(rt+'lib.rs',3799,3912),(rt+'recording.rs',14,52)])
add('replay','develop','如何在 MCP 声明 replay.* 的兼容别名而避免错记必填项？',[(rt+'lib.rs',3981,4086)])
add('visual','review','核查 Golden 和 capture 参数是否真正被相应操作接收，以及可改进的输入结构。',[(rt+'golden.rs',298,319),(rt+'golden.rs',349,388),(rt+'fixtures.rs',114,153),(mc+'schema/ui.rs',81,133)])
add('jobs','test','从 operation.batch 和 job.submit 提取形状差异，聚焦步数、批处理和参数检查。',[(rt+'lib.rs',4175,4229),(rt+'lib.rs',4266,4330)])
add('motion','test','读 motion.watch 游标，明确独立验收的限制、键名和空值。',[(rt+'motion_watch.rs',1,91),(rt+'lib.rs',2239,2287)])
add('scenario','develop','对照实际调用代码提出 scenario.run schema 兼容性和回执验证，检查包装对象与内联结构。',[(rt+'scenario.rs',39,98),(rt+'lib.rs',1958,2015)])
add('events','test','提取覆盖率、性能快照和飞行记录方法的实际字段与错误类型。',[(rt+'lib.rs',4086,4155),(rt+'lib.rs',4595,4653)])
add('tests','develop','提取测试开始、步骤、暂停和完成的准确字段类型、字面量与缺失处理。',[(rt+'lib.rs',2958,3052),(rt+'test_run.rs',15,55)])
add('package','test','核查 app.update 相关 MCP 输入的嵌套类型、互斥和兼容别名。',[(rt+'update.rs',10,75),(rt+'lib.rs',3696,3767),(rt+'fixtures.rs',140,157)])
add('artifacts','review','核对证据读取分页与文件输入的实际含义，避免把上限当成报错。',[(rt+'lib.rs',866,913),(mc+'schema/ui.rs',128,194)])
claim_wave('schemaedges1',sorted(paths),jobs)
