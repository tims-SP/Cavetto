from agents import *
p='apps/foundation/media-workspace.tsx'
files=[p,'apps/foundation/file-manager.tsx','tests/ts/run-foundation-media.ts','tools/e2e/run-web-books.py']
goal='Books Saved articles & excerpts 目前不能选择 Board 保存的 Documents 或 Archive 中 excerpt-<16位小写十六进制>.txt。只修复应用筛选，禁止改变授权、现有文章路径与其他格式，按 Files 定义保持一致。'
data=source(p,16,34)+'\n'+source(files[1],71,86)+'\n'+source('platforms/web/cavetto-foundation.js',344,352)
claim_wave('excerpts',files,[
('filter','develop',goal+'只输出 {"old":"media-workspace 中完整的 if (props.id === \\"book\\") 那一行，不含换行","new":"单行替换，匹配精确文件名，保留原缩进","reason":"简短说明"}。',data),
('test','test',goal+'仅输出 {"positive":["两个完整路径"],"negative":["五个真实边界错误路径"],"check":"编译后验证说明"}。',data+'\n'+source(files[2],614,647)),
('durable','review',goal+'审查真实测试添加一次删除原书后打开副本、重启的可行性，指出要检查的真实数据字段。仅输出 {"finding":"说明","check":"回归测试"}',data+'\n'+source(files[3],186,209)+'\n'+source(files[3],230,247))])
