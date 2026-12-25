"""Pinned briefs. Each owns one question and can produce a test design, never a write."""
HOST='crates/cavetto-rune-host-renderer/src/input/slider.rs'
WEB='platforms/web/cavetto-foundation.js'
BOOK='tools/e2e/run-web-books-epub-site.py'
MODEL='apps/foundation/books.tsx'
R='tools/e2e/run-web-runtime-resizable.py'
T='tools/e2e/run-web-runtime-table.py'
S='apps/foundation/workspace-settings.tsx'
SCOPE='docs/product/features/FTR-UIK-006-data-content-components.md'
G='crates/cavetto-capability-gateway/src/persistence.rs'
P='crates/cavetto-foundation-host/src/provider_storage.rs'
A='platforms/web/site/app-storage.js'
IMG='apps/foundation/images.tsx'
D='docs/specs/capability-and-platform.md'
F='apps/foundation/image-item-sender.ts'
TASKS={
 'key-observe':(5,'FTR-UIK-006','该测试每次 Shift+Tab 的有效观测条件，给出不依赖固定时间的最小判据。',(R,84,120),(T,88,110)),
 'state-ready':(5,'FTR-UIK-006','能否直接复用现有 STATE 取同一帧的焦点？反例含 frame 先变 focus 后变、连续 Enter。',(R,23,54),(R,102,118)),
 'split-ownership':(4,'FTR-UIK-006','判断卸载和重新启用后保持 80% 的断言是否符合应用所有权，覆盖表格排序保持。',(S,25,52),(S,93,117),(SCOPE,63,81)),
 'capture-remove':(5,'FTR-UIK-006','识别销毁仍在拖动的 Slider 时可由既有实机测试验证的副作用，检查是否还需附加断言。',(HOST,103,164),(R,94,122)),
 'input-order':(4,'FTR-UIK-006','只核对 Web GCP 反馈语义和 frameSeq 的使用限制，观察失效帧能否导致误判。',('crates/cavetto-rune-web-host/src/page.rs',433,480),(R,26,34)),
 'epub-no-write':(5,'FTR-ECO-002','拒绝导入后如何验证没有 books.json 业务写入，区分首次缺失与空集合。',(BOOK,23,37),(BOOK,66,93),(WEB,2493,2513)),
 'epub-late':(5,'FTR-ECO-002','核对取消迁移后旧 EPUB 完成信号如何避免覆盖新一次请求。',(WEB,3921,3998),(WEB,4277,4291)),
 'epub-path':(4,'FTR-ECO-002','原件替换与用户选定版本不符时，重试需要丢弃哪些引用？',(WEB,3128,3157),(WEB,4036,4087),(MODEL,300,319)),
 'epub-position':(3,'FTR-ECO-002','跨章后笔记和书签定位的冲突，检查现有重开断言能否发现错章。',(BOOK,80,124),('apps/foundation/book-chapters.ts',1,51)),
 'book-offline':(4,'FTR-ECO-002','验证现有导入与离线重开能否区分缓存的 UI 与真实持久化数据，给出最小反证。',(BOOK,48,125)),
 'book-import':(3,'FTR-ECO-002','选定已有目标格式的一种负面分支，核对 Web 再次选错格式是否重复调用。',('tests/ts/run-web-books-import-formats.ts',23,106),(MODEL,296,318)),
 'book-style':(5,'FTR-ECO-002','核实 Books 设置 expected 来源与读取快照、连续点击的并发约束。',(MODEL,315,349),('apps/foundation/book-appearance.ts',1,48),(WEB,3716,3734)),
 'book-annotation':(4,'FTR-ECO-002','从现有 note editor 入口核对更换书籍、同位置新版本与草稿的隔离条件。',(MODEL,69,120),('apps/foundation/book-annotations.ts',1,62)),
 'store-race':(5,'FTR-CAP-001','给出 Rust 两个独立写者同时对同一旧值写入的最小正反用例，考虑非阻塞文件锁。',(G,43,111),('crates/cavetto-capability-gateway/src/app_gateway.rs',24,44)),
 'store-context':(5,'FTR-CAP-001','明确操作发起者、参数构造者、验证和发布者，提供最小契约文字。',(D,39,45),(MODEL,318,330),(P,50,96),(G,69,83)),
 'store-empty':(4,'FTR-CAP-001','核对 absent、JSON null、空字符串和 false 的相等性边界，给出兼容性断言。',(G,52,109),(D,42,44)),
 'store-web':(4,'FTR-CAP-001','Web 的写入序列与原生传入 expected 的边界，确定是否可共用一条黑盒断言。',(A,36,117),(G,64,92)),
 'store-identity':(5,'FTR-CAP-001','Provider 按应用身份隔离读取与写入时哪一个字段必须来自宿主？复核跨应用负例。',(P,1,92)),
 'image-collection':(3,'FTR-ECO-002','跨逻辑相册切换后搜索/选择失效或残留的可运行应用级回归。',(IMG,155,212),('tests/ts/run-foundation-images-search.ts',1,60)),
 'image-tags':(3,'FTR-ECO-002','同一图片切换标签时，回执延后、失败重试能否清理 pending？',(IMG,43,103),('tests/ts/run-foundation-image-tags.ts',1,52)),
 'image-receipt':(4,'FTR-ECO-002','核对选图后发送者已更新，晚回执是否误归入新图片。',(F,76,153),('tools/tests/test_image_item_late_receipt.ts',1,39)),
 'image-selection':(4,'FTR-ECO-002','区分用户当前图片与搜索结果的选中项，覆盖清空搜索后的授权选择。',('tests/ts/run-foundation-images-selection.ts',1,78),(IMG,168,198)),
 'reader-cache':(4,'FTR-ECO-002','Reader 离线缓存缺失、损坏、旧版时的恢复与不覆盖边界。',('apps/foundation/reader-subscription-cache.ts',1,92)),
 'reader-replace':(4,'FTR-ECO-002','Reader 聚合多个源中重复文章的冲突与重新排序，给出一个可验证的回归。',('apps/foundation/reader-subscriptions.ts',1,84)),
 'reader-offline':(4,'FTR-ECO-002','刷新中退出与失败时如何展示上次可读内容，判断有无可复现遗漏。',('apps/foundation/reader-online-subscriptions.ts',1,92)),
}
def witness(key):
    if TASKS[key][1]=='FTR-UIK-006':
        return '当前 Chromium 正式 Web 在 OPFS 与 IndexedDB 都出现退役滑块步骤超时。最后已回到设置主页。临时观察发现帧号从47升至48时焦点没变，到49才变。插入额外观测后一次 OPFS 已通过。'
    return '已有本地先前验证不覆盖全部情况，不能拿材料中未展示的部分推断缺陷。'
