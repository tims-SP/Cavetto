"""Generate bounded investigation scopes only for measured competing outcomes."""
from books_lab import REV,APP,TEST,CASES,HARNESS
from ledger import snapshot
from delivery import verify
from graph import Halt
import json
TASKS={}
NOTES={}
with snapshot() as c:
    origin='books-q1-lab'
    row=c.execute("SELECT revision FROM flow_run WHERE name=? AND state='open'",(origin,)).fetchone()
    if not row or row[0]!=REV:raise Halt('missing comparison')
    for raw, in c.execute("SELECT j.result FROM job j JOIN flow_node n USING(id) WHERE n.run=? AND j.role='compare' AND j.state='done'",(origin,)):
        result=json.loads(raw)
        k=result['case']
        p=json.loads(verify(result['evidence']).read_text())
        if p['revision']!=REV or p['case']!=k or k not in CASES:raise Halt('invalid experiment')
        rows=p['rows']
        if len(rows)!=2 or [r['index'] for r in rows]!=result['indices']:raise Halt('mismatch')
        if result['verdict']=='matched':continue
        step=next(line.strip() for line in HARNESS.splitlines() if ('case "'+k+'"') in line)
        NOTES[k]=step+'；结果 '+str([(r['index'],r['position']) for r in rows])+'；分类 '+result['verdict']
        scope=[(APP,194,215),(APP,229,240),(APP,285,302),(TEST,56,82)]
        if k=='picked-later':scope.append((APP,580,592))
        if k=='from-shelf':scope.append((APP,428,448))
        if k in ['missing-source','empty-shelf-frame','different-source','different-edition']:scope.append((APP,271,285))
        TASKS[k]=(5,'M4-MEDIA','界定 '+k+' 的可达性、用户意图及确切断言。区分真实应用错误、应保留的取消与不可能的夹具，设计一条消除歧义的控制。',*scope)
if len(NOTES)!=16:raise Halt('not all expected scenarios recorded')
for key,question,more in [
  ('manual-intent','确定更晚的明确选摘意图应该在哪几个入口取消 pending，避免同步恢复后覆盖新选择。',[(APP,228,239),(APP,350,376),(APP,580,600)]),
  ('selection-key','确认 pending 的身份可重用条件，索引、上下文、段落、键和来源匹配标记哪一项可以删，如何证明。',[(APP,270,312),(TEST,75,98)]),
  ('picker-change','同一书架中按标题筛选、选择后打开与打开摘录来源分别是否要清除等待标记，比较三个入口。',[(APP,285,302),(APP,370,377),(APP,428,454)]),
  ('surface-redraw','基于已编译应用测试，判断同对象重复发送与不同对象但值相同为何会给出相反证据。要求可复现反例。',[(TEST,8,26),(TEST,59,82)]),
  ('late-reply','两个打开动作先后发生时，什么有限状态可兼顾最新选择与已撤销操作的迟到结果，不增加宿主协议。',[(APP,269,308),(TEST,59,95)]),
  ('data-change','同书新摘录追加与旧摘录删除时如何区分原有选择重置和等待打开状态，给出最小负例。',[(TEST,59,103),(APP,339,368)]),
  ('title-alias','相同字节的 Markdown 与 TXT 切换是否误用旧文本定位，给出保持只读导出的正反例。',[(TEST,28,49),(TEST,94,124),(APP,270,307)]),
  ('denied-restore','对短暂清空列表再恢复，如何区分原有手动选择与未完成的来源打开；指出什么条件需要规格决定。',[(APP,217,241),(TEST,65,91)]),
  ('projection-shape','检查测试构造中的索引 7/17、matchesCurrent 真假与 null 的职责，哪些不能据此推断为真实宿主行为。',[(TEST,25,84),(APP,271,310)]),
]:
    TASKS[key]=(4,'M4-MEDIA',question,(APP,194,222),*more)
def witness(k):
    return ('真正编译的 Books 应用，初始读 B，已选 A 的早期摘录 7。请求打开 A 后插入状态或用户动作，然后推送 A，读取导出索引和定位位置；正确控制无插入得到 7 和 1。原对象重复得到 7，复制一份 B 或只更新提示得到 17，暂时改选摘录 17 后收到 A 却又回到 7。两条记录分别对应 unrelated matchesCurrent=false 与 null。只审本例，未提供的接口不可猜测。'+NOTES.get(k,''))
