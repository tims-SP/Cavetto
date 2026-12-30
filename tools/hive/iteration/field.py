import re,json,sys,pathlib
D=json.loads((pathlib.Path(__file__).parent/'inputs/schema-dsh.json').read_text())
src=pathlib.Path('crates/cavetto-runtime/src/lib.rs').read_text().splitlines()
index=[(i,[q for q in re.findall(r'"([\w.]+)"',line) if q in D]) for i,line in enumerate(src[:5370]) if line.startswith('            "') and '=>' in line]
commands={k:(i+1,j) for (i,group),(j,_) in zip(index,index[1:]+[(5380,[])]) for k in group}
def allkeys(s):
 return sorted(set(re.findall(r'(?:\bp|\bparams)(?:\s*\.get\(\s*"(\w+)"|\s*\[\s*"(\w+)")',s)))
if sys.argv[1]=='find':
 for name in sys.argv[2:]:
  a,b=commands[name]
  body=src[a-1:b]
  print(name,a,b)
  for i,line in enumerate(body):
   if re.search(r'\bp\b|\.get\("|\.as_(?:str|u64|bool|array|f64)|unwrap_or\(|::from_value|INVALID_ARGUMENT',line):
    print(a+i,line.strip()[:100])
else:
 for i,(name,r) in enumerate(D.items()):
  if not int(sys.argv[1])<=i<=int(sys.argv[2]):continue
  a,b=commands[name]
  actual=set(''.join(pair) for pair in allkeys('\n'.join(src[a-1:b])))
  fields=' '.join((('*' if k in r.get('required',[]) else '')+k+('' if not sys.argv[3:] else ':'+str(v)[:17])) for k,v in r.get('fields',{}).items())
  print(i,name,a,b,fields,'+'.join(sorted(actual-r.get('fields',{}).keys())),str(r.get('follow',''))[:28])
