"""Follow actual caller chains from the mixed fixture, golden image inputs and Web Books turns."""
W='platforms/web/cavetto-foundation.js'
Q='platforms/web/cavetto-spidermonkey.js'
A='apps/foundation/'
B=A+'books.tsx'
C=A+'book-chapters.ts'
S=A+'book-search.ts'
P='tools/e2e/run-web-books-'
H=P+'chapters.py'
E=P+'epub-app.py'
R=P+'receipt.py'
V=P+'recovery.py'
X=P+'excerpt-compat.py'
D=A+'board-document.ts'
T=A+'board-document-transport.ts'
F=A+'source-excerpt.ts'
Y='tests/ts/run-board-document.ts'
G='crates/cavetto-runtime/src/golden.rs'
GT='crates/cavetto-runtime/src/golden/tests.rs'
M='crates/cavetto-dev-mcp/src/schema/ui.rs'
TASKS={}
def book(k,q,*parts):TASKS[k]=(5,'M4-MEDIA',q,*parts)
def board(k,q,*parts):TASKS[k]=(4,'M1-SAVE',q,*parts)
def golden(k,q,*parts):TASKS[k]=(5,'M1-DEBUG',q,*parts)
book('turn-order','用户点击和异步导入结束能否并发改同一书？逐一追命令与 wake 的队列，列出能证实或推翻并发假说的入口。',(Q,310,365),(Q,395,414),(W,2893,2911),(W,3977,4026))
book('chapter-projection','检查生成 current 后等待目录与摘要计算期间能否切换书导致章节对错书。给出实际写入点、序列化条件及可测反例。',(W,3066,3106),(W,3122,3145),(W,4005,4026),(Q,312,325),(Q,346,367))
book('storage-turn','存储清理是否绕开命令队列重入 publish，或有其他调用方可达？证据仅限给定源码。',(Q,346,375),(Q,395,455),(W,4577,4600),(W,3307,3330))
book('cancel-epub','在选择文件后完成前取消导入，旧操作是否仍能提交？按真实分支指出遮挡条件，优先能复现的问题。',(W,3730,3742),(W,3910,4037))
book('epub-duplicate','同一路径再次导入，判断是否会覆盖已有书进度。核对测试覆盖到哪一层。',(W,3977,4037),(E,100,193))
book('epub-result','比较选择 EPUB 后的成功、拒绝与过期回执，找出测试无法区分的一个用户可见分支并给断言。',(W,3932,4028),(E,167,230))
book('chapter-boundary','多书同名章节、同一章多段的章首与章末，已有跳转测试能否检出错误地跳到单段？给最小对照。',(C,1,45),(H,17,108),(B,576,603))
book('chapter-fallback','章节明细超出邮箱预算时的当前章导航退化，读 optional window 与 starts 的先后次序。判断缺失条件下是否发布了错误按钮。',(W,3066,3088),(W,3124,3149),(C,1,44),(B,578,607))
book('chapter-kind','真实跳章所用的 action 需要绑定 id、revision、position 哪些信息？沿按钮、处理、写入核对相邻书切换。',(B,253,280),(B,578,605),(W,4062,4097),(H,55,98))
book('locate-old','搜索结果出现后换书再定位，判断旧结果和迟到的分块如何隔离，区分本地 UI 与宿主验证。',(S,1,90),(B,114,150),(W,4080,4090))
book('scan-wake','轮询与取消扫描在同时有 EPUB 操作时是否会饿死另一个结果？跟踪 wake 设置与消费。',(W,2818,2842),(W,2892,2948),(W,3710,3736),(Q,310,326))
book('annotation-roundtrip','同一段已有笔记时切换高亮是否可能把笔记抹掉？识别读改写和冲突判定，要求一个真实失败或已覆盖结论。',(A+'book-annotations.ts',1,28),(B,73,116),(W,4065,4085))
book('bookmark-input','旧书签集上的更改与跨书同页编辑的处理，检查界面发送的数据和宿主如何比对。',(B,266,300),(W,4095,4117),(H,65,112))
book('excerpt-current','源书已经换版但同名，摘录回到原文的显示与授权是否仍然一致，核对实际字段。',(B,289,339),(X,29,114),(W,4082,4091))
book('export-conflict','已有导出文件且正文冲突的用户动作，验收是否区分失败后保留旧文件与静默成功。',(W,4124,4179),(R,172,252))
book('restore-state','对损坏索引恢复，核对上次备份、确认快照、现有选择和实际写入，指出可重复的缺口或反证。',(W,3110,3121),(W,3164,3213),(V,102,175))
board('snapshot-render','审查提出 render_excerpt 会把数字 passage 交给仅接受字符串的函数。请逐个核对实际引用和传输状态，给出真实调用链。',(T,1,16),(T,108,128),(F,1,46),(D,36,55),(Y,104,135))
board('decimal-wire','从 Books 直接导出与 Board 渲染摘录是否应共用 passage 的同一种 wire 类型？找出格式不同的原因与边界。',(F,1,47),(D,35,55),(B,177,214),(W,4122,4146))
board('immutable-entry','render_excerpt 读取原始快照还是已改动条目？核对输出字节与状态切换后可见结果。',(T,50,134),(Y,78,142))
board('board-validation','测试是否会发现错误将数字 passage 接受为字符串或排除数字？检查真正会触发的反例。',(D,1,57),(F,1,45),(Y,71,143))
board('missing-entry','移除条目后继续以旧 key 导出的失败是否覆盖，有无会把上一条输出当新成功的路径。',(T,82,151),(Y,100,158))
golden('missing-actual','审查建议 actualPath 与 actualPngBase64 必须有且只有一个。追踪两者均缺失时执行动作，列出会被该约束拒绝的合法流程。',(M,113,154),(G,278,322),(G,340,372))
golden('both-images','同时给出两个 actual 图像来源如何处理？对照 schema、实际检查与测试，区分冲突和省略。',(M,112,152),(G,282,310),(GT,62,124))
golden('expected-actual','对比 expected 与 actual 各自的互斥及缺省规则，核对 golden.diff 的成功与拒绝动作。',(M,113,154),(G,328,378),(GT,50,105))
golden('update-capture','使用 golden.update 的实时截图与传 PNG 两种路径，找出已有断言或可复现的协议空白。',(M,113,155),(G,272,328),(GT,1,100))
def witness(k):
    return '7231c6eb 的同版回归已通过。审查提出的说法只是假设。先查实际调用和相反证据。缺少复现所需源码则选 unclear。禁止推断已获得真实宿主 UI 验收。'
