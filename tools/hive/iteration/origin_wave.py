from agents import *
paths=['apps/foundation/books.tsx','tests/ts/run-books-export.ts','tests/ts/run-foundation-media.ts','apps/foundation/feed-reader.tsx','tools/e2e/run-linux-reading.py']
ctx=source(paths[0],182,225)+source(paths[0],251,285)+source('crates/cavetto-foundation-host/src/providers.rs',1227,1247)+source('platforms/web/cavetto-foundation.js',3079,3086)
reader=source(paths[3],314,342)+source(paths[3],510,528)+source(paths[3],580,612)+source('tests/ts/run-reader-find-focus.ts',34,62)
t='仅回 {"summary":"原因","code":"最小建议改动","check":"验证"}总计250字。'
claim_wave('origin-ui',paths,[
 ('origin','develop','跨书打开来源后只能对返回的确切内容跳段；Native 不匹配当前书为 false，Web 为 null，不能仅因 false 拒绝打开其他书。'+t,ctx),
 ('selection','test','选中另一书的第一条摘录，源书有两条。打开源书后须仍可回指定段落、非末条。设计跨重开及过期反例。'+t,ctx+source(paths[1],52,70)),
 ('fit','develop','320x568 deck 分屏 Reader 实际视口约288x156，搜索框单行和 Source 被挤到不同排，title 不见了。不改变 focus/input 节点关系，压缩非搜索状态排布使标题两行可见。'+t,reader),
 ('ux','read','从当前 TSX 看是否能在不遮挡标题时保留 Find text 与 Source 功能。避免检测宽度硬编码。'+t,reader)])
