"""Test the exact compiled Books application with independent host snapshots."""
from pathlib import Path
from graph import I,Flow,Spec,Action,Result,identity,Halt,label
from ledger import snapshot
from agents import git,digest,save
from delivery import proof,verify,replace
from investigate import BASE
import os,json,subprocess as sp,sys,shutil

REV='732ed6e6a5795fc7b86a559776d939f3a2cbf431'
REPO=I/'verified/books-trial'
APP='apps/foundation/books.tsx'
TEST='tests/ts/run-books-export.ts'
CASES={'direct':7,'duplicate':7,'notice':7,'order':7,'empty-shelf-frame':None,
       'busy':7,'same-position':7,'again':7,'reordered-excerpts':7,'blank':None,'new-note':41,
       'removed-target':17,'different-index':17,'new-book':None,'different-edition':None,
       'missing-source':None,'current-false':17,'changed-passage':17,'changed-key':17,
       'picked-later':17,'next-note':17,'from-shelf':17,'append-after':41,'deny-then-retry':7,
       'different-source':None}
# Unspecified cases are observations only. Do not promote a policy choice to a passing test.
EXPLORATORY={'empty-shelf-frame','blank','new-note','new-book','different-edition','missing-source','different-source','deny-then-retry'}
HARNESS=r'''
  const k = process.argv[2];
  earlier.key = "older";
  later.key = "newer";
  const old = loaded(b, [earlier, later]);
  const target = loaded(a, [earlier, later]);
  const append = { ...later, index: 41, text: "Appended" };
  reader.message("state", old);
  reader.click("excerpt-pick-0");
  assert.deepEqual(reader.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
  const send = state => reader.message("state", state);
  switch (k) {
    case "duplicate": send(old); break;
    case "notice": send({ ...old, status: "Refreshing" }); break;
    case "busy": send({ ...old, busy: true }); break;
    case "same-position": send({ ...old, current: { ...old.current } }); break;
    case "again": send(old); send(old); send(old); break;
    case "order": send({ ...old, shelf: [...old.shelf].reverse() }); break;
    case "empty-shelf-frame": send({ ...old, shelf: [] }); break;
    case "blank": send({ ...old, current: null }); break;
    case "deny-then-retry": send({ ...old, excerpts: [] }); break;
    case "reordered-excerpts": send({ ...old, excerpts: [...old.excerpts].reverse() }); break;
    case "new-note": target.excerpts.push({ ...append, matchesCurrent: true }); break;
    case "removed-target": target.excerpts.shift(); break;
    case "different-index": target.excerpts[0].index = 91; break;
    case "new-book": target.current.id = "z".repeat(16); break;
    case "different-edition": target.current.revision = "f".repeat(64); target.excerpts.forEach(x => x.matchesCurrent = false); break;
    case "missing-source": send({ ...old, shelf: [b.shelf] }); break;
    case "current-false": target.excerpts[0].matchesCurrent = false; break;
    case "changed-passage": target.excerpts[0].passage = 1; break;
    case "changed-key": target.excerpts[0].key = "replacement"; break;
    case "next-note": reader.click("book-excerpt-next"); break;
    case "picked-later": reader.click("excerpt-pick-1"); break;
    case "from-shelf": reader.click("book-select"); break;
    case "different-source": send(loaded(md, [earlier,later])); break;
  }
  send(target);
  if (k === "append-after") send(loaded(a, [earlier, later, append]));
  const locate=reader.click("book-excerpt-return");
  const chosen=reader.click("book-export");
  console.log(JSON.stringify({case:k, mismatch, index:chosen?.index ?? null,position:locate?.position ?? null}));
}
'''
def build_script(repo):
    source=(repo/TEST).read_text()
    snippet=source.split('  reader.message("state", loaded(b, [earlier, later]));')[0]
    if len(snippet)==len(source) or 'const original = ' not in snippet:raise Halt('test harness moved')
    return replace(snippet,'from "./foundation-bundle.js"', 'from '+json.dumps(str(repo/'tests/ts/foundation-bundle.ts')))+HARNESS

def compile_harness(repo,folder):
    entry=folder/'cases.ts'
    entry.write_text(build_script(repo))
    with (folder/'build.log').open('xb') as log:
        sp.run(['node','tools/build.mjs','--target=books','--profile=debug'],check=True,cwd=repo,stdout=log,stderr=sp.STDOUT,timeout=120)
        sp.run([repo/'node_modules/.bin/esbuild',entry,'--bundle','--platform=node','--format=esm','--outfile='+str(folder/'check.mjs')],cwd=repo,check=True,stdout=log,stderr=sp.STDOUT,timeout=30)
    return [proof(entry),proof(folder/'check.mjs'),proof(folder/'build.log')]

def execute(repo,key,script):
    command=['node',script,key]
    p=sp.run(command,cwd=repo,env=dict(os.environ,npm_lifecycle_event='test:ts'),text=True,capture_output=True,timeout=55)
    if p.returncode:raise Halt('application launch failed '+str(p.returncode)+' '+p.stderr[-180:])
    rows=[json.loads(line) for line in p.stdout.splitlines() if line.startswith('{')]
    if [row.get('mismatch') for row in rows]!=[False,None] or any(row['case']!=key for row in rows):raise Halt('missing outputs')
    return rows

def launch(name):
    if git(REPO,'rev-parse','HEAD')!=REV or git(REPO,'status','--porcelain'):raise Halt('source moved')
    for p in ('books-trial-master','books-trial-worker'):
        prep=I/'plans'/p
        if (prep/'work-sha').read_text().strip()!=REV or BASE not in (prep/'plan').read_text() or not (prep/'audit').stat().st_size:raise Halt('missing audit')
    folder=I/'logs'/label(name)
    folder.mkdir(exist_ok=True)
    def compiler(ctx):
        d=folder/ctx.token
        d.mkdir()
        refs=compile_harness(REPO,d)
        return Result(dict(evidence=refs,bundle=digest((REPO/'dist/books.debug.js').read_bytes())))
    def observation(ctx):
        before=ctx.inputs['build']
        if before['bundle']!=digest((REPO/'dist/books.debug.js').read_bytes()):raise Halt('bundle moved')
        key=ctx.spec.params['case']
        script=verify(before['evidence'][1])
        if script.name!='check.mjs' or script.parent.parent!=folder:raise Halt('wrong runner')
        rows=execute(REPO,key,script)
        report=folder/(ctx.token+'.json')
        save(report,dict(rows=rows,revision=REV,expected=CASES[key],case=key))
        result='observe' if key in EXPLORATORY else 'matched' if all(r['index']==CASES[key] for r in rows) else 'investigate'
        return Result(dict(evidence=proof(report),case=key,verdict=result,indices=[r['index'] for r in rows],tests=len(rows)))
    def aggregate(ctx):
        from collections import Counter
        for row in ctx.inputs.values():verify(row['evidence'])
        return Result(dict(counts=dict(Counter(r['verdict'] for r in ctx.inputs.values())),candidates=[k for k,r in ctx.inputs.items() if r['verdict']=='investigate'],failed=[],skipped=[],verifications=len(ctx.inputs)*2))
    version=identity([REV,Path(__file__).read_text()])
    jobs={'compiler':Action(compiler,resources=lambda s:('dist:books-trial',),version=version),'compare':Action(observation,version=version),'aggregate':Action(aggregate,version=version)}
    group=Flow(I/'dispatch.db',name,REV,BASE,jobs,max_nodes=27)
    group.add([Spec('build','compiler',attempts=1),*[Spec(k,'compare',{'case':k,'task':'M4-MEDIA'},('build',),risk=4,attempts=1) for k in CASES],Spec('summary','aggregate',after=tuple(CASES),attempts=1)])
    from station import Station
    from live import connect_delivery
    from cli import publish
    station=Station()
    connect_delivery(station,group,False)
    print(station.run(publish=publish))
if __name__=='__main__':launch(sys.argv[1])
