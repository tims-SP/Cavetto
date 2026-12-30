"""Small reproducible two-file change. Compare against a clean checkout on both passes."""
from books_lab import APP,TEST,CASES,EXPLORATORY,compile_harness,execute
from delivery import replace,Halt,I,proof,verify
from agents import save,git
import subprocess as sp,json
from pathlib import Path

PATHS=(APP,TEST)
REV='4f49412e95e3f00062237fe2ee8db9bc84bd2856'
CASES_ADD={
'refresh':('  pending.message("state", { ...loaded(b, [earlier, later]), status: "Refreshing" });','earlier'),
'picker':('  pending.click("excerpt-pick-1");','later'),
'move':('  pending.click("book-excerpt-next");','later'),
'shelf':('  assert.deepEqual(pending.click("book-select"), { action: "books_select", id: a.shelf.id });','later'),
'retract':('  pending.message("state", { ...loaded(b, [earlier, later]), shelf: [b.shelf] });','later'),
'withdraw':('  pending.message("state", loaded(b, []));','later'),
}
def assertions(source,keys):
    target='  const changed = loaded(a, [earlier]);'
    if len(keys)==1:
        act,expect=CASES_ADD[keys[0]]
        add='''  const pending = openBooks();
  pending.message("state", loaded(b, [earlier, later]));
  pending.click("excerpt-pick-0");
  assert.deepEqual(pending.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
'''+act+'''
  pending.message("state", loaded(a, [earlier, later]));
  checkExport(pending, '''+expect+''');
'''
    else:
        add='''  // Intermediate state for the old book must not consume Open source.
  // A newer selection or a withdrawn source must cancel the old locator.
  for (const step of ["refresh", "picker", "move", "shelf", "retract", "withdraw", "append"] as const) {
    const pending = openBooks();
    pending.message("state", loaded(b, [earlier, later]));
    pending.click("excerpt-pick-0");
    assert.deepEqual(pending.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
    switch (step) {
      case "refresh": pending.message("state", { ...loaded(b, [earlier, later]), status: "Refreshing" }); break;
      case "picker": pending.click("excerpt-pick-1"); break;
      case "move": pending.click("book-excerpt-next"); break;
      case "shelf": assert.deepEqual(pending.click("book-select"), { action: "books_select", id: a.shelf.id }); break;
      case "retract": pending.message("state", { ...loaded(b, [earlier, later]), shelf: [b.shelf] }); break;
      case "withdraw": pending.message("state", loaded(b, [])); break;
      case "append": break;
    }
    pending.message("state", loaded(a, step === "append" ? [earlier, later, appended] : [earlier, later]));
    const expected = step === "refresh" ? earlier : step === "append" ? appended : later;
    assert.deepEqual(pending.click("book-excerpt-return"),
      { action: "books_locate", id: a.shelf.id, revision: a.current.revision, position: expected.passage - 1 });
    checkExport(pending, expected);
  }

'''
        anchor='  checkExport(reader, appended);\n'
        return replace(source,anchor,anchor+'\n'+add)
    return replace(source,target,add+target)

def trial():
    path=I/'verified/books-sim'
    if git(path,'rev-parse','HEAD')!=REV or git(path,'status','--porcelain'):raise Halt('not clean')
    text=(path/TEST).read_text()
    for key in CASES_ADD:
        (path/TEST).write_text(assertions(text,[key]))
        log=I/'logs'/('books-base-'+key+'.log')
        with log.open('xb') as w:
            rc=sp.run(['node','tools/run-ts.mjs',TEST],cwd=path,stdout=w,stderr=sp.STDOUT,timeout=120).returncode
        print(key,rc,flush=True)
    (path/TEST).write_text(assertions(text,CASES_ADD))


def update(text):
    def region(s,a,b,body):
        if s.count(a)!=1 or s.count(b)!=1 or s.index(a)>=s.index(b):raise Halt('unexpected Books version')
        return s[:s.index(a)]+body+s[s.index(b):]
    text=region(text,'  let openingSource:', '  const preferredNote = ','''  type Opening = { id: string; revision: string; index: number; passage: number; key: string | undefined; count: number };
  let openingSource: Opening | undefined;
  const selectionScope = createMemo<{ scope: string; pin: number | undefined } | undefined>(previous => {
    const current = state().current;
    const opening = openingSource;
    const match = opening && opening.count === excerptCount() && sourceBook(opening)?.id === opening.id
      ? excerpts().find(note => note.index === opening.index && note.key === opening.key &&
          note.passage === opening.passage && note.revision === opening.revision)
      : undefined;
    if (!match) openingSource = undefined;
    if (!excerptCount()) return previous;
    const scope = JSON.stringify([current?.id, current?.revision, excerptCount()]);
    // The host can refresh the old book before it sends the requested book.
    if (previous?.scope === scope) return previous;
    openingSource = undefined;
    const confirmed = opening && current?.id === opening.id && current.revision === opening.revision &&
      match?.matchesCurrent === true;
    return { scope, pin: confirmed ? match.index : undefined };
  });
  const [pinnedIndex, pinIndex] = createSignal<number | undefined>(() => selectionScope()?.pin);
  function selectNote(index: number | undefined) {
    openingSource = undefined;
    pinIndex(index);
  }
''')
    text=replace(text,'    pinIndex(items[','    selectNote(items[')
    text=replace(text,'      pinIndex(existing.index);','      selectNote(existing.index);')
    text=replace(text,'onPick={note => pinIndex(note.index)}','onPick={note => selectNote(note.index)}')
    text=replace(text,'''  const excerptSource = createMemo(() => {
    const note = selectedNote();
    if (!note?.revision''','''  function sourceBook(note: { revision?: string; passage: number }) {
    if (!note.revision''')
    text=replace(text,'    // matchesCurrent describes the open book, not other shelf entries.', '''    return source;
  }
  const excerptSource = createMemo(() => {
    const note = selectedNote();
    const source = note && sourceBook(note);
    if (!source) return;
    // matchesCurrent describes the open book, not other shelf entries.''')
    text=replace(text,'function openBook(source: BookSummary | undefined) {','function openBook(source: BookSummary | undefined, opening?: Opening) {')
    text=replace(text,'    choose(source);','    choose(source);\n    openingSource = opening;')
    text=replace(text,'''    openingSource = { id: source.id, revision: note.revision, index: note.index, passage: note.passage, key: note.key };
    openBook(source);''','''    openBook(source, { id: source.id, revision: note.revision, index: note.index,
      passage: note.passage, key: note.key, count: excerptCount() });''')
    return replace(text,'  function choose(entry: BookSummary) {','  function choose(entry: BookSummary) {\n    openingSource = undefined;')

def compare(repo,folder):
    folder.mkdir()
    refs=compile_harness(repo,folder)
    rows={k:execute(repo,k,folder/'check.mjs') for k in CASES}
    expected={k:v for k,v in CASES.items() if k not in EXPLORATORY}
    expected.update({'new-note':41,'missing-source':17,'empty-shelf-frame':17,'deny-then-retry':17})
    mismatches={k:rows[k] for k,v in expected.items() if not all(r['index']==v and r['position']==(1 if v==7 else 2) for r in rows[k])}
    path=folder/'results.json'
    save(path,dict(rows=rows,required=expected,unexpected=mismatches))
    if mismatches:raise Halt('unexpected selection '+str(list(mismatches)))
    return dict(passed=True,summary=dict(compiled=2*len(rows),asserted=2*len(expected),exploratory=2*(len(rows)-len(expected))),evidence=refs+[proof(path)])
