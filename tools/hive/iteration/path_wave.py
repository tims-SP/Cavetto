from agents import *
d='tools/e2e/run-linux-'; files=[d+p+'.py' for p in ['board-restore','reading','foundation-retrieve','books-removal']]
goal='仅回 {"summary":"简短成因","code":"最小变更片段，带断言","risk":"后续风险"}，总计300字。'
model=source('crates/cavetto-foundation-host/src/providers.rs',735,747)+source('tests/fixtures/book-context.json')
app=source('apps/foundation/books.tsx',195,215)+source('apps/foundation/books.tsx',528,560)
claim_wave('journey-seams',files+['tools/e2e/foundation_x11.py'],[
('remove','test','移除后应手动选保留书摘，本地文本文件 SHA 是解析后的上下文。修正原测试，不改用户选择策略。'+goal,source(files[3],48,92)+model+app),
('passage','develop','根据真实 Rust 解析契约用 Python 从已知的两行纯文本独立推导 revision，保持原字节验证。不得从回执反推或读私有索引。'+goal,model+source(files[2],19,35)+source(files[3],12,19)),
('board','develop','分页 Board 不使用下标，合并现有 UI Kit 标识和已知的原文 ID 校验。'+goal,source(files[1],33,82)+source('apps/foundation/staging-board.tsx',309,335)+source('apps/foundation/welcome.xml')),
('retained','test','旧测试断言仅 legacy v1 列表，当前 Board v2。保留对顺序、重复、字节和失败恢复原断言。'+goal,source(files[0],30,85)+source('apps/foundation/board-document.ts',63,110)),
('navigation','read','Reader 到 Board 到 Files 再到 Books 实测。定位一个使用链条中断及不放宽权限情况下的最小修正建议，不采信未提供的路径。'+goal,source(files[2],151,188)+source('apps/foundation/file-manager.tsx',397,447))])
