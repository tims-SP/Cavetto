from agents import *
repo=I/'verified/resume-active'
a='apps/foundation/'
f='crates/cavetto-foundation-host/src/'
d='crates/cavetto-dev-host/src/'
c='crates/cavetto-core/src/'
g='crates/cavetto-capability-gateway/src/'
jobs=[];paths=set()
def add(name,kind,goal,*parts):
 lines=[]
 for path,start,end in parts:
  paths.add(path)
  lines.append(path+'\n'+'\n'.join((repo/path).read_text().splitlines()[start-1:end]))
 jobs.append((name,kind,goal+' 仅核对给出的应用功能和业务测试，优先给出可验证的真实用户缺口。禁止外部访问、修改文件或执行命令。只输出 {"finding":"结论","change":"最小修补建议或关键代码","test":"可独立验证的测试","limits":"范围限制"}。合计不超350个汉字。','\n'.join(lines)))
add('preflight','test','核对书摘导出前索引损坏不写入、导出后索引不可写有回执、已编辑副本冲突三分支。',(f+'permissions/provider_storage_tests.rs',580,704),(f+'lib.rs',2718,2807))
add('read','review','复核桌面自选保存接收方配置读取上界及启动前拒绝时机。',(d+'desktop/save_mounts.rs',1,139),(f+'save_mounts.rs',88,148))
add('scopes','review','核对 Apps 页面切换与授权、撤销和实际挂载身份一致。',(d+'sm_host/desktop.rs',288,363),(d+'sm_host/desktop.rs',504,565),(f+'provider_access.rs',676,748))
add('site','review','检查多站点授权变更对上次确认和无关站点的影响。',(g+'permission/http_sites.rs',1,120),(g+'app_gateway/confirmed_read.rs',155,261))
add('registration','review','检查目录重开与注册句柄撤销时绑定是否过期。',(f+'feed/resources.rs',1,105),(f+'feed/opml.rs',21,145))
add('upgrade','review','检查 v1 v2 v3 逐次确认更新、回滚和原有文件保持。',(f+'feed/upgrade.rs',1,200),(f+'feed.rs',314,430))
add('restore','develop','给出已编译应用通过消息准备快照、输入损坏时保留旧文件的独立断言。',(a+'reader-registered-resources.ts',1,150),(a+'feed-reader.tsx',387,431))
add('positions','develop','聚合多来源的文章列表如何保留分来源位置及对同名文章的正确定位？',(a+'feed-reader.tsx',65,162),(a+'reader-registered-resources.ts',1,140))
add('export','develop','核对订阅文章到 Board 并保存为文本的路径，如何复用已有应用逻辑？',(a+'feed-reader.tsx',162,256),(a+'board-document.ts',1,179))
add('feedback','test','确认站点拒绝、刷新失败、缓存仍可读、无网络权限的反馈测试缺口。',(a+'feed-reader.tsx',120,248),(a+'reader-registered-resources.ts',50,135))
add('receipt','test','查找刷新中取消、重新订阅、旧请求迟到的断言缺口。',(a+'reader-registered-resources.ts',1,130),('tests/ts/run-reader-online-subscriptions.ts',188,275))
add('dialog','develop','如何使用已有可信交互让同一时间只存在一个原生批准窗口，退到后台时安全取消？',(d+'sm_host/desktop.rs',90,200),(d+'sm_host/desktop.rs',429,496))
add('poll','develop','轮询如何复用桌面唤醒并保持后台和取消操作顺序？',(d+'sm_host/desktop.rs',573,665),(d+'sm_host.rs',309,386))
add('storage','review','如何隔离订阅缓存投影的私有访问许可，继续保留公开阅读？',(f+'provider_storage.rs',54,228),(f+'feed/resources.rs',1,90))
add('files','review','核对文件列表切换后工具栏操作目标是否会串行错选。',(a+'file-manager.tsx',211,455))
add('webdav','test','核对用户切换 WebDAV 后已选择的操作与显示目录是否相符。',(a+'file-manager.tsx',323,528))
add('board','review','核对 Board 已保存文章和文件在删除或恢复操作时是否会冲突。',(a+'staging-board.tsx',56,225),(a+'board-list.ts',1,135))
add('notes','develop','检查不同书的摘录返回原书，确认是否仍有错误定位。',(a+'books.tsx',183,323),('tests/ts/run-books-export.ts',43,135))
add('parse','test','RSS/Atom/JSON feed 的解析后标题和翻页不丢字的独立测试。',('crates/cavetto-host-feeds/src/lib.rs',366,570),(a+'reader-registered-resources.ts',1,60))
add('handoff','review','针对已挂载的不同提供方，核查受信的桌面输入交接点是否有可见反馈缺失。',(f+'workspace.rs',382,468),(f+'feed.rs',429,533),(d+'sm_host/desktop.rs',378,465))
print(claim_wave('resumeproduct',sorted(paths),jobs,repo=repo))
