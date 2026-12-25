"""Local checks share the same dependency graph and use no model calls."""
from tree_paths import checkout_root
import os,subprocess as sp
from pathlib import Path
from graph import Flow,Action,Result,Spec,I,identity,label,Halt
import matrix as unit
import application_cases as app
from agents import git,digest
from investigate import BASE

def project(name,stage,*,actions=(),base=BASE):
    repo=checkout_root(I)/label(stage)
    sha=git(repo,'rev-parse','HEAD')
    if git(repo,'status','--porcelain'):raise Halt('clean worktree required')
    root=I/'logs'/label(name)
    root.mkdir(exist_ok=True)
    work=([('node',key,unit.source(key)) for key in unit.CASES]+
          [('app',key,app.app_source(key)) for key in app.APP_TESTS])
    if actions:
        work=[x for x in work if x[1] in actions]
        if len(work)!=len(set(actions)):raise ValueError('unregistered check')
    sp.run([I/'prep',name+'-worker','tools/build.mjs',*[p for _,_,p in work]],env=dict(os.environ,N=str(repo)),cwd=repo,check=True)
    def guard(ctx):
        if not ctx.alive() or git(repo,'rev-parse','HEAD')!=sha or git(repo,'status','--porcelain'):
            raise Halt('checkout changed')
    def build(ctx):
        guard(ctx)
        log=root/(ctx.token+'.build.log')
        with log.open('xb') as f:
            rc=sp.run(['node','tools/build.mjs','--all','--profile=debug'],stdout=f,stderr=sp.STDOUT,cwd=repo,timeout=255)
        guard(ctx)
        chunks=['settings-solid','feed-reader','books','staging-board']
        if rc.returncode or any(not (repo/'dist'/(key+'.debug.js')).exists() for key in chunks):
            raise Halt('bundle failed '+log.name)
        return Result(dict(path=str(log.relative_to(I)),sha256=digest(log.read_bytes()),
                      bundles={key:digest((repo/'dist'/(key+'.debug.js')).read_bytes()) for key in chunks}))
    def check(ctx):
        guard(ctx)
        log=root/(ctx.name+'-'+ctx.token+'.log')
        key=ctx.spec.params['case']
        report=(unit.run_node if ctx.spec.role=='node' else app.app_test)(repo,key,log)
        guard(ctx)
        if not report['ok']:raise Halt('failed check '+log.name)
        return Result(dict(report=report,path=str(log.relative_to(I)),scope=ctx.spec.params['path'],sha256=report['sha256']))
    version=identity([stage,Path(__file__).read_text(),Path(unit.__file__).read_text(),Path(app.__file__).read_text()])
    registry={k:Action(check,version=version) for k in ('node','app')}
    registry['bundle']=Action(build,resources=lambda s:('debug:'+stage,),version=version)
    f=Flow(I/'dispatch.db',name,sha,base,registry,max_nodes=len(unit.CASES)+len(app.APP_TESTS)+1,parallel=4)
    specs=[Spec(role+'-'+key,role,{'case':key,'path':p},('debug',),attempts=1,
                risk=5 if key in ('uikit_parity','web_startup','web_app_storage','uik_resizable') else 2) for role,key,p in work]
    f.add([Spec('debug','bundle',attempts=1),*specs])
    return f

if __name__=='__main__':
    from collections import Counter
    result=project('checks-r2','flow-r2').run()
    print(Counter(result.values()))
    raise SystemExit(int(set(result.values())!={'done'}))
