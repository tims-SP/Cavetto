"""Propose one verifiable use case per open ticket. No provider output is trusted as proof."""
from agents import *
from ready import Pool,Job
import sys
from pathlib import Path
label=sys.argv[1] if len(sys.argv)>1 else 'journey1'
assert re.fullmatch('[a-z0-9_-]+',label)
sha=git(N,'rev-parse','HEAD')
items=json.loads((N/'docs/product/catalog.json').read_text())['delivery']['tasks']
allowed={t['id'] for t in items}
roster='\n'.join(t['id']+' '+t['title'] for t in items)
def prepare(n):
 subprocess.run([I/'prep',label+'-worker','docs/product/catalog.json'],cwd=N,check=True)
 if git(N,'rev-parse','HEAD')!=sha:raise Invalid('source moved before dispatch')
 return {'sha':sha,'catalogSize':len(allowed)}
root=label+'-scope'
jobs=[Job(root,'plan',prepare,version=sha)]
def ticket(p):
 x=json.loads(p.read_text())
 short=lambda v:v if len(v)<=3200 else v[:2200]+'\n…\n'+v[-1000:]
 body=f"#{p.stem} "+x['title']+'\n'+short(x['body'])+'\n'+short('\n'.join(x.get('notes',[])))[:900]
 content=body+'\n可关联任务\n'+roster
 name=label+'-gh'+p.stem
 goal='把给定 Issue/PR 放入实际使用场景。选最相关 1 至 4 个台账 ID，给出可操作验收步骤，设置使用角色和恢复或负例。若是提案明确标注待决，不把历史描述标通过。只返回 {"ids":["M..."],"entry":"谁在哪开始","action":"具体操作与结果","recovery":"失败后怎么继续或不能误报什么","anchor":"从 Issue/PR 正文或标题逐字摘取 6 至 32 字"}。短句，总计不超过 175 字。'
 def run(n):
  key=f'{name}-{n}'
  value=task(key,'read',goal,content,repo=N,sha=sha)
  if (not value or not isinstance(value.get('ids'),list) or not 1<=len(value['ids'])<=4 or not set(value['ids'])<=allowed or
      not all(isinstance(value.get(k),str) and 0<len(value[k].strip())<=185 for k in ('entry','action','recovery','anchor')) or
      value['anchor'] not in body or not 5<=len(value['anchor'])<=55):raise Invalid('unverified intent or source quote')
  return {'sha':sha,'response':key+'.json','source':p.name}
 return Job(name,'read',run,remote=True,after=(root,),version=digest((sha+content+goal).encode()))
jobs.extend(ticket(p) for p in sorted((I/'inputs').glob('[0-9]*.json')))
def verify_wave(n):
 import sqlite3
 with sqlite3.connect(I/'dispatch.db') as db:
  for j in jobs[1:-1]:
   val=json.loads(db.execute("SELECT result FROM job WHERE id=? AND state='done'",(j.key,)).fetchone()[0])
   assert val['sha']==sha and (I/'review'/val['response']).is_file()
 return {'count':len(jobs)-2}
jobs.append(Job(label+'-validate','evidence',verify_wave,after=tuple(j.key for j in jobs[1:]),version=sha))
print(Pool(I/'dispatch.db',jobs).run())
