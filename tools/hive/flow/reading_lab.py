"""Exercise compiled Reader in detached copies with source/ID progress controls."""
import os,subprocess as sp,tempfile
from pathlib import Path
from delivery import replace,I,git,proof,Halt
REV='e939e1b4c18ddcdf48971585c7346ac4f593c639'
TEST='tests/ts/run-reader-online-subscriptions.ts'
APP='apps/foundation/feed-reader.tsx'
PATHS=(TEST,)
def assertions(text):
    return replace(text,'''  assert.equal(text(body), "south2");
  click("reader-online-next-page");
  click(list + "earlier");''','''  assert.equal(text(body), "south2");
  click("reader-online-next-page");
  assert.equal(text(body), "south2 end");
  // Both sources publish post-2 with the same title. Only south advanced.
  click(list + "pick-4");
  assert.equal(text(body), "north2");
  click(list + "pick-5");
  assert.equal(text(body), "south2 end");
  click(list + "earlier");''')
def shared(text):
    return replace(text,'position?.pages.get(article.id) ?? 0',
        '[...positions.values()].find(row => row.pages.has(article.id))?.pages.get(article.id) ?? 0')
def reset(text):
    return replace(text,'pages:prior?.pages ?? new Map()','pages:new Map()')
def raw(repo,p):return sp.check_output(['git','show',REV+':'+p],cwd=repo).decode()
def contrast(repo,folder,prefix,variants,edited=False):
    if git(repo,'rev-parse','HEAD')!=REV:raise Halt('wrong Reader snapshot')
    app=raw(repo,APP)
    test=raw(repo,TEST)
    if edited and (repo/TEST).read_text()!=assertions(test):raise Halt('candidate differs')
    # Use clean archives. No mutation ever reaches the checkout or its dist.
    with tempfile.TemporaryDirectory(prefix='reader-study-') as tmp:
        base=Path(tmp)
        sp.run(['git','checkout-index','--all','--prefix='+str(base)+'/'],cwd=repo,check=True,timeout=110)
        if (base/TEST).read_text()!=test or (base/APP).read_text()!=app or git(repo,'diff','--cached','--name-only'):
            raise Halt('unexpected index')
        (base/'node_modules').symlink_to(repo/'node_modules',target_is_directory=True)
        env=dict(os.environ)
        env.pop('npm_lifecycle_event',None)
        outcomes=[]
        for name,new,fn in variants:
            (base/TEST).write_text(assertions(test) if new else test)
            (base/APP).write_text(fn(app) if fn else app)
            log=folder/(prefix+'-'+name+'.log')
            with log.open('xb') as out:
                code=sp.run(['node','tools/run-ts.mjs',TEST],cwd=base,stdout=out,stderr=sp.STDOUT,env=env,timeout=135).returncode
            text=log.read_text(errors='replace')
            outcomes.append((name,code,proof(log)))
            print(name,code,len(text),flush=True)
        return outcomes
STUDY=(('origin',False,None),('shared',False,shared),('revised',True,None),('detect',True,shared),('lost',True,reset))
if __name__=='__main__':contrast(I/'verified/reader-q1',I/'logs','read-exp1',STUDY)

def list_collision(text):
    # Only All saved uses a selected article. Per-feed opening must stay intact.
    return replace(text,'pages:prior?.pages ?? new Map()',
    'pages:(selected && [...previous.positions.values()].find(row => row.pages.has(selected.id))?.pages) ?? prior?.pages ?? new Map()')
SCOPED=(('origin',False,None),('only-list',False,list_collision),('revised',True,None),('detected',True,list_collision))
