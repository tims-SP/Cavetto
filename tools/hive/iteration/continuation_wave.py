from agents import *
core='crates/cavetto-core/src/'
host='crates/cavetto-dev-host/src/desktop/'
sm='crates/cavetto-spidermonkey/src/'
sdk='packages/cavetto-sdk/src/'
f='crates/cavetto-foundation-host/src/'
paths=[core+'tasks.rs',core+'tasks/admission.rs',host+'managed.rs',host+'managed/tests.rs',sm+'native.rs',sm+'spidermonkey.rs',sdk+'admission-result.ts','tests/ts/run-app-sdk.ts',f+'provider_access.rs',f+'save_mounts.rs',f+'workspace.rs',core+'app/mounted.rs',core+'lib.rs',sdk+'storage.ts',f+'save.rs',f+'lib.rs']
jobs=[]
def add(key,kind,request,*ranges):
 data='\n'.join(source(paths[i],a,b) for i,a,b in ranges)
 jobs.append((key,kind,request+' 只处理现有签名应用任务，授权由可信本地宿主复核，不接受应用提供的主体或身份。不要读取文件或执行命令，不给通用扩权建议。返回 {"finding":"已知与待验证","anchor":"材料中的一行子串","change":"可直接落地的最小改动或测试片段","limits":"限制"}，合计不超过500字。',data))
add('checkpoint','develop','给出 TS 校验只含原任务 UUID 和 32 字节游标的实现。不得用类型断言或 JSON.stringify 原输入，需兼容事先冻结的记录。',(6,1,33),(0,32,45),(0,418,436),(13,1,45))
add('codec','develop','基于 Core 终态定义编写 TS 严格解码建议，拒绝非终态、不确定成功、错误任务、未推进游标。',(0,45,64),(0,107,139),(6,1,34),(7,271,296))
add('negative','test','SDK 读取当次许可结果、更新私有计数与游标。写出 4 条有辨别力的 JS 断言，不用泛化能力。',(7,266,350),(6,1,33))
add('delivery','develop','给出如何在限定一个消息回合内临时挂载宿主已核准结果，复用Runtime::message，出错或提前返回均不可泄漏，消息与授权分离。',(4,70,93),(4,1424,1441),(4,1570,1610),(5,1026,1045),(5,1083,1110))
add('recheck','review','审查如何保证签名VM读取只发生在请求对应的已确认执行回合。明确旧安装、试运行、调试暂停与缺桥等情况。',(4,67,120),(4,1258,1281),(5,1286,1326),(12,100,121))
add('cohost','develop','原进程同时持有两份签名应用 VM，如何从一次受管子进程退出证明两个同进程代次确已退出？要求严格绑定每个签名 VM，并兼容现有单应用回执。',(2,18,98),(2,166,187),(2,268,313),(0,842,895))
add('fence','review','审查原进程获双端批准、完成任务后退出、同安装重启的正例要求。比较现有任务所有者和持锁结果可复用依据，禁止仅凭 ID 或未复查的历史授权读取。',(0,846,906),(1,22,88),(2,68,100),(11,93,130))
add('process','test','以现有测试夹具和原始授权、签名、进程退出为依据设计跨进程连续执行一次测试，不使用恒真校验。',(3,25,106),(0,724,755),(1,22,50),(8,470,510))
add('mount','develop','比对签名挂载双端与受管子进程。列可复用证明与两者不可混用的地方，给最短可测宿主调用方案。',(9,44,95),(9,170,205),(2,31,97),(11,100,129))
add('native','develop','设计真实已确认批准的读结果入口，只有仍获授权的原始双端已选挂载可读，历史业务路径保持。',(10,315,380),(8,471,525),(0,841,894))
add('history','review','避免把普通保存整体切换成 admission 使已验证历史和活动接口失效，如何让两类记录保持边界并补齐专用回执。',(0,1156,1198),(14,115,159),(15,2542,2599),(9,767,790))
add('owner','develop','设计在无额外服务和持久授权副本下，受信拥有者调用Tasks::read_rebound_admission_result并仅向当前请求者送回一份结果的最小 Rust 接口。',(0,841,897),(1,22,56),(2,41,99),(4,1420,1448))
add('cursor','test','设计先显示终态、进程退出，再从原游标找回并与效果同写的反例。明确进度、拒绝和空结果。',(0,892,930),(0,1204,1247),(7,292,355))
add('install','review','审阅最新首装差异，审查非Linux与Linux创建权限、错误时保留已有文件，不做额外风险研究。',(12,100,120))
jobs[-1]=(*jobs[-1][:3],source('crates/cavetto-core/src/install/first_install.rs',1,92)+'\n'+source('crates/cavetto-core/src/install/first_install.rs',413,488))
add('runtime','test','在真实 SpiderMonkey 已签名 VM 中核对一次性只读结果，测试限当前调用与下一次无桥，如何用消息观察而不引入额外应用逻辑。',(4,610,641),(4,1327,1369),(4,1424,1442),(4,1590,1608),(5,1025,1048))
paths.append('crates/cavetto-core/src/install/first_install.rs')
claim_wave('continuation1',paths,jobs)
