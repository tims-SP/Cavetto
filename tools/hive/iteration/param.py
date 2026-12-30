import sys
ns={}
part=open(__file__.replace('param.py','field.py')).read().split('if sys.argv[1]')[0]
exec(part,{'__file__':__file__},ns)
import re
D,src,commands=map(ns.get,['D','src','commands'])
seen=set()
def compact(code):
 v=re.sub(r'//.*','',code)
 v=re.sub(r'\s+',' ',v)
 v=re.sub(r'(?:(?:let (?:(?:mut )?[a-z0-9_]+) = )?)\bp\.get\("(\w+)"\)',r'@\1',v)
 v=re.sub(r'\.or_else\(\|\| @(\w+)\)',r'/\1',v)
 v=re.sub(r'\.and_then\(Value::as_(\w+)\)',r':\1',v)
 v=re.sub(r'\.ok_or(?:_else)?\(.*?"INVALID_ARGUMENT".*?\)\?',r'!',v)
 return v
for term in sys.argv[1:]:
 a,b=map(int,(term+'-'+term).split('-')[:2])
 for k,name in enumerate(D):
  if not a<=k<=b:continue
  i,j=commands[name]
  if i in seen:continue
  seen.add(i)
  block='\n'.join(src[i-1:min(j,i+165)])
  tokens=[]
  for expr in block.split(';'):
   if not re.search(r'\bp\b',expr):continue
   v=compact(expr)
   tokens.extend(re.findall(r'@\w+(?:/\w+)*(?::\w+)?(?:(?:\.unwrap_or\(.{0,22}?\)(?:\.clamp\(.{1,22}?\))?|!))?',v))
  print(k,name,' '.join(tokens))
