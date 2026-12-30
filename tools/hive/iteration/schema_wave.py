from agents import *
library='crates/cavetto-dev-mcp/src/lib.rs'
receiver='crates/cavetto-runtime/src/lib.rs'
paths=[library,receiver,'crates/cavetto-runtime/src/protocol.rs','crates/cavetto-dev-mcp/src/schema.rs','docs/product/domains/developer-interface.md','crates/cavetto-control/src/lib.rs']
names=re.findall(r'\("([\w.]+)",', (N/library).read_text().split('let defs:')[0])
lines=(N/receiver).read_text().splitlines()
arms=[(i,[q for q in re.findall(r'"([\w.]+)"',line) if q in names]) for i,line in enumerate(lines[:5380]) if line.startswith('            "') and '=>' in line]
blocks={}
for (i,group),(end,_) in zip(arms,arms[1:]+[(5379,[])]):
 if not group:continue
 if len(group)>3: print('shared arm',group)
 body=lines[i:end]
 if len(body)>25:
  keep={0,1}
  for pos,line in enumerate(body):
   if re.search(r'\bp\b|\.get\("|\.as_(?:str|u64|bool|array|f64)|unwrap_or\(|::from_value|INVALID_ARGUMENT',line):
    keep.update(range(max(0,pos-1),min(len(body),pos+2)))
  reduced=[line for index,line in enumerate(body) if index in keep]
 else:reduced=body
 excerpt='\n'.join(line.strip() for line in reduced)
 blocks[' '.join(group)]=f'{receiver}:{i+1}\n'+excerpt
assert sorted(' '.join(blocks).split())==sorted(names)
batches=[[] for _ in range(20)]
for title,body in sorted(blocks.items(),key=lambda pair:-len(pair[1])):
 target=min(batches,key=lambda b:sum(len(v)+340 for n,v in b))
 target.append((title,body))
goal='按照本批给出的 Runtime 方法解析代码节选，为 MCP tools/list 精确描述输入。只读梳理输入结构，不执行方法、不调用网络、不提出运行控制或权限变更。只写 JSON 对象，键为所列每个方法名（同一分支可有多个名称），值一律为 {"fields":{"实际公开参数名":"类型及已知范围"},"required":["缺少即明确报错的参数名"],"follow":"需查的解析函数或类型名，无则空字符串"}。无参时 fields 为空对象。区分响应字段与参数，兼容默认值不可误标必填。嵌套如有明确字段请写在其父字段的类型文字里。未知标注 follow，禁止猜测。每方法控制在 120 字。'
jobs=[]
for k,b in enumerate(batches):
 title=' '.join(n for n,_ in b)
 content='本批方法 '+title+'\n\n'+'\n\n'.join(v for _,v in b)
 jobs.append(('contract%02d'%k,'develop' if k%3 else 'test',goal,content))
print('dispatching',len(names),len(jobs),max(len(j[-1]) for j in jobs),flush=True)
claim_wave('mcpschema1',paths,jobs)
