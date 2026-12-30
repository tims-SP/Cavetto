"""Reproduce and protect a non-default selection made while Open source is in flight."""
from books_order import REV,APP,TEST,PATHS,MSG,CONTRACT,context,replace,I,git,sp,Halt,proof,json
import books_order,books_recipe
from books_lab import REPO
from graph import label
from agents import save
CHECKS={**books_order.CHECKS,'intents':('npm:books',)}
GOAL=books_order.GOAL+' 用户等 A 期间在 A 的多个摘录间多次改选时，必须保住最后选中的非默认项，而非仅仅重置。'
REPORT='logs/flow-artifacts/books-q2/617f6895144c49599dc1a66ffcb70e42.json'
def baseline(flow):
    data=books_order.baseline(flow)
    report=json.loads((I/REPORT).read_text())
    if report['verdict']!='repair' or not report['blocking']:raise Halt('missing independent challenge')
    data['evidence'].append(proof(I/REPORT))
    path=I/'logs/books-choice-red.log'
    if any(x not in path.read_text() for x in ('AssertionError','books_export','+   index: 17','-   index: 7')):raise Halt('missing earlier pin failure')
    data['evidence'].append(proof(path))
    summary=I/'logs/books-choices-q2/observations.json'
    v=json.loads(summary.read_text())
    if len(v['errors'])!=40 or len(v['observations'])!=50:raise Halt('unexpected old selection distribution')
    data['evidence'].append(proof(summary))
    data['summary']+=' 第二候选的旧对照 7→17 与默认 17 重合，复核提出的 7→17→7 实际仍回到 17。五个初始项乘五个手选终点乘 false/null 共 50 次，40 次回退到默认，与用户选择相反。'
    return data
def proposal(flow,prior):
    return books_order.proposal(flow,prior)+' 这里 cancel_later_choice 为 true 表示撤回旧的定位意图，同时为将打开的同一来源更新为用户当前选择，禁止只清空后依赖默认值。'
def manual(source):
    return replace(source,'''    openingSource = undefined;
    pinIndex(index);''','''    // A later choice on the requested book supersedes the original locator.
    // Do not rely on the last excerpt being the one the reader selected.
    const pending = openingSource;
    if (pending) {
      const note = excerpts().find(item => item.index === index);
      openingSource = note?.revision === pending.revision && sourceBook(note)?.id === pending.id
        ? { ...pending, index: note.index, passage: note.passage, key: note.key }
        : undefined;
    }
    pinIndex(index);''')
def extra(source):
    anchor='  // An updated edition of the book being left is not the requested source.'
    return replace(source,anchor,'''  // The last quotation is also the default. Pick a different one last so
  // that a reset cannot pass as a successful handoff.
  for (const back of ["excerpt-pick-0", "book-excerpt-prev"]) {
    const changedMind = openBooks();
    changedMind.message("state", loaded(b, [earlier, later]));
    changedMind.click("excerpt-pick-0");
    assert.deepEqual(changedMind.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
    changedMind.click("excerpt-pick-1");
    changedMind.click(back);
    changedMind.message("state", loaded(a, [earlier, later]));
    checkExport(changedMind, earlier);
    assert.deepEqual(changedMind.click("book-excerpt-return"),
      { action: "books_locate", id: a.shelf.id, revision: a.current.revision, position: 1 });
  }

'''+anchor)
def transform(original,decision):
    prev=books_order.transform(original,decision)
    return {APP:manual(prev[APP]),TEST:extra(prev[TEST])}

HARNESS=r'''
  for(let start=0;start<5;start++)for(let end=0;end<5;end++){
    const r = openBooks();
    const notes = Array.from({length:5},(_,n)=>({...first,index:7+10*n,passage:n+2,key:"k"+n,text:"Q"+n}));
    function model(book){
      return {...snapshot(book,notes),shelf:[{...original,passages:6},b.shelf],current:{...book.current,passages:book===a?6:1}};
    }
    r.message("state",model(b));
    let visible=0;
    function choose(n){
      const desired=n<4?0:1;
      if (visible!==desired) r.click(desired?"excerpt-later":"excerpt-earlier");
      visible=desired;
      r.click("excerpt-pick-"+n);
      assert.deepEqual(r.click("book-export"),{action:"books_export",index:notes[n].index});
    }
    choose(start);
    assert.deepEqual(r.click("book-excerpt-open"),{action:"books_select",id:a.shelf.id});
    choose((end+1)%5);
    r.message("state",{...model(b),status:"Waiting"});
    choose(end);
    r.message("state",model(a));
    const exported=r.click("book-export");
    const located=r.click("book-excerpt-return");
    console.log(JSON.stringify({mismatch,start,end,index:exported?.index,position:located?.position,valid:exported?.index===notes[end].index && located?.position===end+1}));
  }
}
'''
def matrix(repo,folder):
    folder.mkdir()
    text=(repo/TEST).read_text()
    anchor='  reader.message("state", loaded(b, [earlier, later]));'
    if anchor not in text:raise Halt('missing selection fixture')
    code=replace(text.split(anchor)[0],'from "./foundation-bundle.js"','from '+json.dumps(str(repo/'tests/ts/foundation-bundle.ts')))
    entry=folder/'matrix.ts'
    entry.write_text(code+HARNESS)
    with (folder/'build.log').open('xb') as out:
        for cmd in [['node','tools/build.mjs','--target=books','--profile=debug'],
                    [repo/'node_modules/.bin/esbuild',entry,'--bundle','--format=esm','--platform=node','--outfile='+str(folder/'choices.mjs')]]:
            sp.run(cmd,cwd=repo,stdout=out,stderr=sp.STDOUT,check=True,timeout=90)
    import os
    p=sp.run(['node',folder/'choices.mjs'],cwd=repo,env=dict(os.environ,npm_lifecycle_event='test:ts'),text=True,capture_output=True,timeout=90)
    if p.returncode:raise Halt('could not run choice matrix '+p.stderr[-140:])
    rows=[json.loads(line) for line in p.stdout.splitlines() if line.startswith('{')]
    if len(rows)!=50 or {(r['mismatch'],r['start'],r['end']) for r in rows}!={(m,a,b) for m in (False,None) for a in range(5) for b in range(5)}:raise Halt('incomplete choice matrix')
    failed=[r for r in rows if not r['valid']]
    save(folder/'observations.json',dict(observations=rows,errors=failed,app=proof(repo/'dist/books.debug.js')))
    return dict(passed=not failed,summary=dict(selections=len(rows),errors=len(failed),scenario='5 starting excerpts × 5 final choices × false/null, locator and export'),evidence=[proof(p) for p in sorted(folder.iterdir())])
def check(flow,ctx):
    if ctx.name=='intents':return matrix(flow.stage,flow.folder/ctx.token)
    return books_order.check(flow,ctx)
def simulate():
    repo=I/'verified/books-sim'
    prior=I/'verified/books-q2'
    if any((repo/key).read_bytes()!=(prior/key).read_bytes() for key in PATHS):raise Halt('first candidate changed')
    (repo/TEST).write_text(extra((repo/TEST).read_text()))
    with (I/'logs/books-choice-red.log').open('xb') as log:
        rc=sp.run(['node','tools/run-ts.mjs',TEST],cwd=repo,stdout=log,stderr=sp.STDOUT,timeout=65).returncode
        print('before',rc,flush=True)
    print(matrix(repo,I/'logs/books-choices-q2')['summary'],flush=True)
    (repo/APP).write_text(manual((repo/APP).read_text()))
    print(matrix(repo,I/'logs/books-choices-q3')['summary'],flush=True)
