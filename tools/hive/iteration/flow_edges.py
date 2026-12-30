from agents import *
app='apps/foundation/'
r=app+'feed-reader.tsx'; online=app+'reader-online-subscriptions.ts'; cache=app+'reader-subscription-cache.ts'; review=app+'reader-resource-review.ts'
host='crates/cavetto-foundation-host/src/'; feed=host+'feed.rs'; ws=host+'workspace.rs'; opml=host+'feed/opml.rs'
web='platforms/web/cavetto-foundation.js'; book=app+'books.tsx'
dh='crates/cavetto-dev-host/src/sm_host/desktop.rs'
core='crates/cavetto-core/src/execution/'
lib='crates/cavetto-host-feeds/src/lib.rs'
jobs=[];paths=set()
repo=I/'verified/full-contracts'
def add(name, role, goal,*items):
 data=[]
 for p,a,b in items:
  paths.add(p)
  data.append(p+'\n'+'\n'.join((repo/p).read_text().splitlines()[a-1:b]))
 jobs.append((name,role,goal+' 只处理本地产品逻辑与测试，不接触真实外部网站、账户或用户数据，不模拟授权。返回 {"finding":"可由材料证实的缺口或已满足项","change":"最小修改或实现片段","test":"独立验收用例和断言","limits":"未证实项"}，合计不超过340个汉字。','\n'.join(data)))
add('directory','develop','把确认的订阅目录投影给有能力的已安装应用，如何保持本地导入路径不变？',(opml,1,107),(feed,306,365),(ws,438,488))
add('offline','test','检查多订阅离线数据的最新性、重开和失效处理，给出可复现的回归用例。',(cache,1,75),(online,186,244))
add('state','develop','现有应用合并同一订阅连续请求是否会在失败/取消时丢失旧内容或覆盖新版本？提出最小修复。',(online,36,212))
add('reader','test','记录订阅阅读位置、切换后返回、同时刷新时应该如何验收？',(r,66,214),(r,354,390))
add('feedparse','develop','用现有 L2 解析 RSS/Atom/JSON Feed 并返回可交给 Reader 的不可执行数据；要核对哪些边界？',(lib,11,34),(lib,482,561),(online,1,91))
add('identity','review','核实目录快照变化时 sourceId 和基于 URL 的缓存键的稳定性，区分当前注册和持久标识。',(core+'resource_registration.rs',30,112),(cache,25,74),(opml,43,102))
add('flow','review','指出从原生触发后到接收端目前仍未装配的步骤，保持原生确认的职责不可移交给应用。',(feed,383,452),(dh,438,510),(ws,410,458))
add('delivery','develop','给出真实应用切换、取消或关闭时晚到消息的安全丢弃和 UI 恢复办法。',(dh,96,195),(ws,499,556))
add('declaration','test','核对 v3 存储声明与应用包、Host 支持、非 v3 旧来源的兼容关系，验收升级对旧用户是否有破坏。',(cache,1,31),('tools/app-build.mjs',185,269),('crates/cavetto-core/src/app/artifact.rs',272,329))
add('feedback','develop','分析订阅刷新状态机中用户可能卡住的反馈与操作，给出实际可回归的一例。',(r,85,207),(review,1,40),(online,117,183))
add('history','test','检查 OPML 导入、导出、重开失败后保持原目录和当前订阅文章的验证方式。',(opml,1,171),(app+'reader-subscriptions.ts',1,36))
add('jsonfeed','review','评估 JSON Feed 输入与 RSS/Atom 文本、文章 ID 及链接归一化的可见差异，指出实证缺口。',(lib,342,538))
add('epub','test','如何让真实 Web Books EPUB 验收走到实际章节标题、重开和读者笔记，区分已有 harness 与实窗？',('tools/e2e/run-web-books-epub-app.py',24,80),('tools/e2e/run-web-books-epub-app.py',157,207),(book,420,509))
add('cancel','review','核对 Web EPUB 获确认、丢失主体、异步取消后重新导入的数据一致性。',(web,3857,4005))
add('pages','develop','检查 Web Books 文章章节页、书签和导航是否有跨书错误，定位复现。',(book,189,321),(book,414,458))
add('files','develop','从 Files 业务动作找一个可验证缺口，核实失败、取消和切换状态。',(app+'file-manager.tsx',225,342),(app+'file-manager.tsx',401,506))
add('board','review','分析混合类型集合在过滤、取消选择、删除时可能出现的身份错配。',(app+'staging-board.tsx',43,222),(app+'board-list.ts',1,122))
add('documents','test','给出 Board 多类型内容快照在历史版本上迁移和重启加载的一组正反回归用例。',(app+'board-document.ts',1,201))
add('intake','develop','检查 Files 共享至 Board 的已实现范围，找出一个最小且真实的用户操作断点。',(app+'board-files-share-receiver.ts',1,151),(app+'staging-board.tsx',218,261))
add('notes','test','对照 Web 存储索引和已有 Books UI，给出笔记、章节、主题实际可验收链路和关键缺口。',(web,1821,1903),(book,417,516))
claim_wave('productlinks5',sorted(paths),jobs,repo=repo)
