from agents import *
paths=['platforms/web/site/application.js','platforms/web/cavetto-spidermonkey.js','apps/foundation/books.tsx','tools/e2e/run-web-books.py','crates/cavetto-scene-mutation/src/edit.rs','crates/cavetto-rune-web-host/src/page.rs']
materials=source('docs/specs/scene-and-host.md',68,70)+'\n'+str(json.loads((I/'rapid1/report.json').read_text())['inputTrace'][-4:])+'\n'+source(paths[3],46,57)+'\n'+source(paths[3],86,98)+'\n'+source(paths[5],96,115)
problem='实际 Web 用户在输入搜索文本或笔记后马上点击查找或保存，第一次请求已发布，点击属于上个修订而被拒。禁止点击跨 revision、重放或自动补发，禁止人为延迟或削弱断言。只允许在所属层修复，可建议另增覆盖。'
jobs=[]
for k,purpose,extra in [
 ('draft','应用开发。检查草稿受控编辑是否可采用已有无需新场景的提交方式，要求保持净化、绑定与读出。',source(paths[2],62,134)),
 ('bundle','运行时开发。分析如何在同一绘制来源绑定时将真实意图同修订提交，禁止修改宿主政策。',source(paths[1],300,415)),
 ('recovery','Web 交互开发。只针对被拒的过时事件让用户知道未执行并原地继续，保持统一的反馈，不推测状态。给可用的最小代码 diff。',source(paths[0],314,425)),
 ('regression','测试开发。设计确定性复现、保留首击成功正常用例，另测旧修订被拒后的真实恢复和重开，不能把测试改成等当前输入确认。',source(paths[3],16,44)),
 ('boundary','独立审查。明确合法、能直接落地的技术方向和错误捷径。',source(paths[4],78,91)+'\n'+source(paths[4],137,182)),
 ('intent','应用开发。评估 UI 受控输入是否可以使用原有提交事件，一次键盘提交安全地进行查找和保存。',source(paths[2],442,486)),
]:
 jobs.append((k,'proposal',problem+purpose+'只输出 {"finding":"缺口","fix":"可行方案，不能确定请注明","patch":"最小片段或空字符串","check":"直接可检验负例"}，不要修改文件，最多 360 字。',materials+'\n'+extra))
claim_wave('rapidcheck',paths,jobs)
