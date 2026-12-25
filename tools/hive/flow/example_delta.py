"""Pin independently checked test fragments. No worker text is executable."""
from delivery import replace,regular,updated,Halt,I
from agents import git
from pathlib import Path
import sys

DOC='tests/ts/run-board-document.ts'
LIST='tests/ts/run-board-list.ts'
BOOK='tests/ts/run-book-search.ts'
SUB='tests/ts/run-reader-subscriptions.ts'
ONLINE='tests/ts/run-reader-online-subscriptions.ts'
CHAPTER='tools/e2e/run-web-books-chapters.py'
PATHS=[DOC,LIST,BOOK,SUB,ONLINE,CHAPTER]
def add(source,anchor,more):return replace(source,anchor,anchor+'\n'+more.strip('\n'))
def patch(files):
    out=dict(files)
    out[DOC]=add(files[DOC],'const excerpt = {kind:"excerpt" as const, id:first, snapshot};',r'''
const firstPassage = {...excerpt, snapshot:{...snapshot, passage:1}};
assert.deepEqual(readBoardDocument(JSON.stringify({version:2, entries:[firstPassage]})).entries, [firstPassage]);
for (const point of [0x7f, 0x80, 0x7ff, 0x800, 0xffff, 0x10000, 0x10ffff]) {
  const character = String.fromCodePoint(point);
  assert.equal(boardByteLength(character), new TextEncoder().encode(character).byteLength);
}''')
    out[LIST]=add(files[LIST],'assert.ok(boardByteLength(page.items[0]?.title ?? "")<=512);',r'''
const exactTitle = "甲".repeat(168) + "🙂🙂";
for (const suffix of ["", "字"]) {
  const entry = mixed.entries[1];
  assert.ok(entry?.kind === "excerpt");
  const boundary = new BoardList().project({
    version:2, entries:[{...entry, snapshot:{...entry.snapshot, title:exactTitle + suffix, chapter:"Intro"}}],
  }, {context:{...display, articles:[]}, intent:{kind:"refresh"}}, "title-limit");
  assert.equal(boundary.items[0]?.title, exactTitle);
  assert.equal(boundary.items[0]?.metadataTruncated, suffix !== "");
}''')
    out[BOOK]=replace(files[BOOK],'assert.ok(first && !first.complete && first.matches.length === 0);',
        'assert.ok(first && !first.error && !first.complete && first.next === 16 && first.matches.length === 0);')
    out[BOOK]=add(out[BOOK],'assert.throws(() => begin("x".repeat(257)));',r'''
assert.equal(begin("x".repeat(256)).query.length, 256);
const maxBook = acceptBookChunk(begin("x"), chunk("x", 0, 120000, ["x"]));
assert.ok(maxBook && !maxBook.error && maxBook.next === 1 && !maxBook.complete);
assert.ok(acceptBookChunk(begin("x"), chunk("x", 0, 120001, ["x"]))?.error);
const block = "中".repeat(1365) + "x";
const window = Array<string>(4).fill(block);
const atLimit = acceptBookChunk(begin("x"), chunk("x", 0, 4, window));
assert.ok(atLimit?.complete && !atLimit.error);
assert.deepEqual(atLimit.matches, [0, 1, 2, 3]);
assert.ok(acceptBookChunk(begin("x"), chunk("x", 0, 5, [...window, "x"]))?.error);
const spaced = begin("north gate");
assert.deepEqual(acceptBookChunk(spaced, chunk(spaced.query, 0, 2, ["North ", " Gate"]))?.matches, [0]);''')
    out[BOOK]=add(out[BOOK],'assert.ok(readPassageAnnotation({highlight:false, note:"中".repeat(1365)}));',r'''
const exactNote = {highlight:false, note:"中".repeat(1365) + "x"};
assert.deepEqual(readPassageAnnotation(exactNote), exactNote);
assert.equal(readPassageAnnotation({...exactNote, note:exactNote.note + "x"}), undefined);''')
    out[SUB]=add(files[SUB],'assert.deepEqual(planSubscriptions(directory,{token:"empty",entries:[],skipped:0}).catalog,directory);',r'''
const nearlyFull: SubscriptionDirectory = {version:1, entries:full.entries.slice(0, 31)};
const pending = {...added};
const final = planSubscriptions(nearlyFull, {
  token:"last-slot", entries:[{...old, url:"https://example.com/0"}, pending, old], skipped:1,
});
assert.equal(final.catalog.entries.length, 32);
assert.deepEqual(final.added, [added]);
assert.equal(final.skipped, 3);
pending.title = "Changed preview";
assert.deepEqual(final.catalog.entries[31], added);
assert.equal(nearlyFull.entries.length, 31);''')
    out[ONLINE]=add(files[ONLINE],'  const done = {...allowed, snapshot, result:"succeeded", requestId:"read-1"};',r'''
  for (const revision of [0, -1, 1.25, Number.MAX_SAFE_INTEGER + 1, "1", null]) {
    show({...allowed, snapshot:{...snapshot, revision}});
    assert.ok(!find(prefix+"read-saved"), "an invalid revision must not restore the saved article");
  }
  show({...allowed, snapshot:{...snapshot, revision:Number.MAX_SAFE_INTEGER}});
  assert.ok(find(prefix+"read-saved"), "the last safe positive revision remains readable");''')
    out[ONLINE]=add(out[ONLINE],'''  click("reader-online-reopened-read-saved");
  assert.equal(text("reader-online-article-title"), "Autumn");''',r'''
  show({...item, sourceId:newId, snapshot:null}, {sourceId:newId, phase:"idle"});
  assert.ok(!find("reader-online-article-title") && !find("reader-online-reopened-read-saved"));
  assert.ok(find("reader-online-reopened-site"), "the same source remains registered after clearing its snapshot");''')
    out[CHAPTER]=add(files[CHAPTER],'        assert json.loads(latest)["size"] == 22',r'''
        assert json.loads(latest)["tone"] == "night"
        assert page.evaluate("booksState.viewPreferences.value") == latest''')
    return out
if __name__=='__main__':
    repo=I/'verified/examples-q1'
    if git(repo,'rev-parse','HEAD')!='e951a99ca206f8cd5cf55378622b17343a095164' or git(repo,'status','--porcelain'):
        raise Halt('clean test checkout required')
    src={p:regular(repo/p,repo) for p in PATHS}
    for p,text in patch(src).items():updated(repo/p,text)
    print(git(repo,'diff','--stat'))
    git(repo,'diff','--check')
