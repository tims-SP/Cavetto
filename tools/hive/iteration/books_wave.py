from agents import *
p='crates/cavetto-foundation-host/src/'
a='apps/foundation/'
paths=[a+'books.tsx',a+'source-excerpt.ts',p+'permissions.rs','tools/build-board-model-fixture.mjs','tests/fixtures/board-document.runtime.js','tests/fixtures/board-document.runtime.js.json','tests/fixtures/board-model-entry.ts',p+'permissions/provider_storage_tests.rs',p+'storage.rs']
code=source(p+'lib.rs',2744,2799)
sc=source(a+'books.tsx',1,29)+source(a+'source-excerpt.ts')+source(paths[3])+source(paths[2],78,128)
rc=source(paths[-2],612,736)+source(paths[-1],141,159)
req='仅返回 {"summary":"结论","code":"具体代码或替换块","regression":"精确预期"}。'
claim_wave('bookchecks',paths,[
 ('model','develop','最小修复：测试 provider 缺少 book_export_excerpt。让两边共用 Books 现有 TypeScript 实现，保持现有 formatBookExport 逐字节语义。为 fixture 独立 TS 入口，输入都锁摘要。'+req,sc+code),
 ('race','develop','原有目录模拟私有索引写入失败，但导出前已要求读索引。Rust 用 thread_local 限测试、限路径、一次性，在写入替换前触发真实目录阻塞，保留冲突与剩余断言。生成最小改动。'+req,code+rc),
 ('preflight','test','如何覆盖导出前索引已损坏不得写入，导出后索引不可写有回执，已编辑副本冲突不丢的三个分支，保持测试跨平台。'+req,code+rc),
 ('user','review','从用户路径判断是否需要生产功能修改、哪些是陈旧测试，列证据和风险，不臆测结论。'+req,code+rc+sc),
 ('feed','test','Linux cargo 默认独立 --lib 没 linux-file-portal 时探测失败，桌面有该特性且需 dbus+DISPLAY。设计独立构建和发布实际构建两者都测的方案，不能静默跳过或放宽。'+req,source(p+'feed/tests.rs',808,835)+source(p+'../Cargo.toml')+source('crates/cavetto-capability-gateway/src/file_dialog.rs',1,140))])
