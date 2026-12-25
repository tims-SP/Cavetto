"""Order interleavings requested by the first independent review."""
from books_trial import APP,TEST,PATHS,REV,CASES_ADD,assertions,update,I,git,replace,sp,Halt,proof,json
from books_recipe import CHECKS,MSG,CONTRACT,context,check
from delivery import verify,Invalid
import books_recipe
GOAL=books_recipe.GOAL+' 连续打开 A 和 C 且先收到 A 时，保留最近要求打开的 C 摘录。旧书 B 的解析修订变化不应吞掉请求。若目标本身换版、缺失或被撤回则必须放弃。'
REVIEW='logs/flow-artifacts/books-q1/f67fd76871aa412fa0001dd541a83b2d.json'
def controls(source,steps):
    anchor='  const changed = loaded(a, [earlier]);'
    body=''
    if 'revision' in steps:
        body+='''  // An updated edition of the book being left is not the requested source.
  const refreshed = openBooks();
  refreshed.message("state", loaded(b, [earlier, later]));
  refreshed.click("excerpt-pick-0");
  assert.deepEqual(refreshed.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
  const revised = loaded(b, [earlier, later]);
  revised.current.revision = "f".repeat(64);
  refreshed.message("state", revised);
  refreshed.message("state", loaded(a, [earlier, later]));
  checkExport(refreshed, earlier);

'''
    if 'requests' in steps:
        body+='''  // Two successive Open source requests can cross in flight. The first
  // response must neither restore its old pin nor consume the newer request.
  const c = publication("third.txt", "c", "f", "Third publication");
  const selected = { ...c.excerpt, index: 26, passage: 2 };
  const recent = { ...c.excerpt, index: 39, passage: 3 };
  const shelf = [original, b.shelf, { ...c.shelf, passages: 3 }];
  const library = (book: typeof a) => ({
    ...snapshot(book, [earlier, later, selected, recent]), shelf,
    current: { ...book.current, passages: book === b ? 1 : 3 },
  });
  const queued = openBooks();
  queued.message("state", library(b));
  queued.click("excerpt-pick-0");
  assert.deepEqual(queued.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
  queued.click("excerpt-pick-2");
  assert.deepEqual(queued.click("book-excerpt-open"), { action: "books_select", id: c.shelf.id });
  queued.message("state", library(a));
  checkExport(queued, later);
  queued.message("state", library(c));
  checkExport(queued, selected);
  assert.deepEqual(queued.click("book-excerpt-return"),
    { action: "books_locate", id: c.shelf.id, revision: c.current.revision, position: 1 });
  queued.message("state", library(a));
  checkExport(queued, later);

'''
    # Keep the two in-flight interactions separate from the earlier reader.
    slot='  reader.message("state", loaded(b, [earlier, later]));\n  assert.equal(reader.click("book-export"), null);\n  reader.click("excerpt-pick-0");\n  assert.deepEqual(reader.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });\n'+anchor
    return replace(source,slot,body+slot)

def ordered(text):
    text=replace(update(text),'    if (!match) openingSource = undefined;','''    // Retire the request when its own publication arrives or its evidence
    // disappears. Other publications can still have a reply in flight.
    if (!match || !current || current.id === opening?.id) openingSource = undefined;''')
    return replace(text,'    openingSource = undefined;\n    const confirmed =','    const confirmed =')

def baseline(flow):
    data=books_recipe.baseline(flow)
    report=json.loads((I/REVIEW).read_text())
    if report['verdict']!='repair' or not report['blocking']:raise Halt('missing first review')
    data['evidence'].append(proof(I/REVIEW))
    for k,a,b in (('revision',17,7),('requests',39,26)):
        path=I/'logs'/('books-order-red-'+k+'.log')
        if any(s not in path.read_text() for s in ('AssertionError','books_export',f'+   index: {a}',f'-   index: {b}')):
            raise Halt('unrelated first candidate error')
        data['evidence'].append(proof(path))
    data['summary']+=' 第一候选被独立复核退回，旧 B 修订变化后实际 17 而非 7，连续要求 A 和 C 后收到 A 再收到 C，实际 39 而非 26。两个都由原始公共操作独立复现。'
    return data

def proposal(flow,prior):
    return books_recipe.proposal(flow,prior)+'\n需要一份明确的最近打开意图。只在目标返回、依据撤回或用户后续操作时释放。reason 请核对跨书回执和同书更版。'
def transform(original,decision):
    first=books_recipe.transform(original,decision)
    return {APP:ordered(original[APP]),TEST:controls(first[TEST],['revision','requests'])}

def simulate():
    repo=I/'verified/books-sim'
    def initial(key):return sp.check_output(['git','show',REV+':'+key],cwd=repo).decode()
    original=initial(APP)
    app=repo/APP
    if app.read_text()!=update(original):raise Halt('unexpected baseline')
    text=assertions(initial(TEST),CASES_ADD)
    for k in ['revision','requests']:
        (repo/TEST).write_text(controls(text,[k]))
        with (I/'logs'/('books-order-red-'+k+'.log')).open('xb') as log:
            rc=sp.run(['node','tools/run-ts.mjs',TEST],cwd=repo,stdout=log,stderr=sp.STDOUT,timeout=75).returncode
            print(k,rc)
    (repo/TEST).write_text(controls(text,['revision','requests']))
    app.write_text(ordered(original))
