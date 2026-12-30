import os,subprocess as sp
from collections import Counter
from portfolio import Portfolio,I
import r3

def start():
 repo=I/'verified/flow-r3'
 paths=sorted({p for risk,f,g,*parts in r3.TASKS.values() for p,a,b in parts})
 sp.run([I/'prep','flow-r3-worker',*paths],cwd=repo,env=dict(os.environ,N=str(repo)),check=True)
 run=Portfolio('work-r3',repo,'ebd96f7ee78c2a835c95bc433fd91101073e5f46','flow-r3-worker',r3)
 run.add()
 return run.flow

if __name__=='__main__':
 print(Counter(start().run().values()))
