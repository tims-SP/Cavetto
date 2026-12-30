import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";
import assert from "node:assert/strict";
import { passageAnnotationValue, readPassageAnnotation } from "../../apps/foundation/book-annotations.ts";
import { acceptBookChunk, beginBookSearch } from "../../apps/foundation/book-search.ts";

const id = "a".repeat(16), revision = "a".repeat(64);
const begin = (query: string) => beginBookSearch(id, revision, 1, query);
const chunk = (query: string, offset: number, total: number, passages: string[], token = 1) =>
  ({id, revision, token, query, offset, within:0, total, next:offset + passages.length, nextWithin:0,
    passages:passages.map((text, index) => ({position:offset + index, offset:0, text, end:true}))});
let scan = begin("needle across");
const first = acceptBookChunk(scan, chunk(scan.query, 0, 18, [...Array<string>(15).fill("unrelated"), "needle"]));
assert.ok(first && !first.complete && first.matches.length === 0);
scan = acceptBookChunk(first, chunk(scan.query, 16, 18, ["across this boundary", "last"]))!;
assert.ok(scan.complete);
assert.deepEqual(scan.matches, [15]);
assert.equal(scan.tail, "");
assert.equal(acceptBookChunk(scan, chunk(scan.query, 16, 18, ["across", "last"])), undefined);
assert.equal(acceptBookChunk(begin("absent"), chunk("absent", 0, 1, ["whole book"] ))?.matches.length, 0);
assert.deepEqual(acceptBookChunk(begin("CAFÉ"), chunk("café", 0, 1, ["A cafe\u0301 nearby"]))?.matches, [0]);
assert.equal(acceptBookChunk(begin("x"), chunk("x", 0, 1, ["x"], 2)), undefined);
assert.equal(acceptBookChunk(begin("x"), {...chunk("x", 0, 1, ["x"]), revision:"b".repeat(64)}), undefined);
assert.ok(acceptBookChunk(begin("x"), chunk("x", 1, 2, ["x"]))?.error);
assert.ok(acceptBookChunk(begin("x"), chunk("x", 0, 17, Array<string>(17).fill("x")))?.error);
assert.ok(acceptBookChunk(begin("x"), chunk("x", 0, 1, ["x".repeat(4097)]))?.error);
assert.ok(acceptBookChunk(begin("x"), {id, revision, token:1, query:"x", error:"permission lost"})?.error);
const long = begin("boundary emoji 🙂");
const before = acceptBookChunk(long, {id, revision, token:1, query:long.query, offset:0, within:0,
  total:1, next:0, nextWithin:4096, passages:[{position:0, offset:0, text:"x".repeat(4087) + "boundary ", end:false}]});
assert.ok(before && !before.error && before.within === 4096);
const after = acceptBookChunk(before, {id, revision, token:1, query:long.query, offset:0, within:4096,
  total:1, next:1, nextWithin:0, passages:[{position:0, offset:4096, text:"emoji 🙂", end:true}]});
assert.ok(after?.complete);
assert.deepEqual(after.matches, [0]);
assert.throws(() => begin(" "));
assert.throws(() => begin("x".repeat(257)));
console.log("PASS Books TS full-text model: complete scan, chunk boundary, Unicode, stale/cancelled and bounded responses");

assert.deepEqual(readPassageAnnotation(null), {highlight:false, note:""});
assert.equal(passageAnnotationValue({highlight:false, note:""}), null);
assert.deepEqual(passageAnnotationValue({highlight:true, note:"讨论🙂"}), {highlight:true, note:"讨论🙂"});
assert.ok(readPassageAnnotation({highlight:false, note:"中".repeat(1365)}));
assert.equal(readPassageAnnotation({highlight:false, note:"中".repeat(1365) + "🙂"}), undefined);
assert.equal(readPassageAnnotation({highlight:"yes", note:"text"}), undefined);
assert.equal(readPassageAnnotation({highlight:true, note:"text", unknown:1}), undefined);
for (const highlight of [true, false]) {
  const plain = {highlight, note: "🙂".repeat(1024)};
  assert.deepEqual(passageAnnotationValue(plain), plain);
  const header = Buffer.byteLength(JSON.stringify({highlight, note: ""}));
  const exact = {highlight, note: '"'.repeat(4096 - header) + "中" + "x".repeat(header - 3)};
  assert.equal(Buffer.byteLength(exact.note), 4096);
  assert.equal(Buffer.byteLength(JSON.stringify(exact)), 8192);
  assert.deepEqual(passageAnnotationValue(exact), exact);
  const tooLarge = {highlight, note: exact.note.slice(0, -1) + "\\"};
  assert.equal(Buffer.byteLength(JSON.stringify(tooLarge)), 8193);
  assert.throws(() => passageAnnotationValue(tooLarge), /Shorten this note/);
}
console.log("PASS Books annotation model: UTF-8 limits, empty removal and unreadable state protection");

// Check the actual Web context binding using Node's standard WebCrypto, without
// starting another browser profile or claiming a Rune/GUI operation.
const {bookRenderedContext, bookReadChunk} = await import("../../platforms/web/cavetto-foundation.js");
const raw = "f".repeat(64), key = raw.slice(0, 16);
const plain = {id:key, revision:raw, name:"same.txt", title:"same.txt", author:"", chapters:[[0,"same.txt"]], passages:["# Heading", "Body **bold** text."]};
const markdown = {...plain, name:"same.md", title:"Heading", chapters:[[0,"Heading"]], passages:["Heading", "Body bold text."]};
const plainContext = await bookRenderedContext(plain);
const markdownContext = await bookRenderedContext(markdown);
assert.notEqual(plainContext, markdownContext);
assert.throws(() => bookReadChunk({...markdown, context:markdownContext}, key, plainContext, 0));
const firstFragment = bookReadChunk({...markdown, context:markdownContext}, key, markdownContext, 0).passages[0];
assert.ok(firstFragment);
assert.equal(firstFragment.text, "Heading");
console.log("PASS Books parsed-context binding rejects same-byte TXT/Markdown substitution");

// Exercise the actual UTF-8 cuts, including a turn boundary in the same passage.
function readTurn(state: ReturnType<typeof begin>, passages: string[]) {
  const body = bookReadChunk({id, context:revision, passages}, id, revision, state.next, state.within);
  const next = acceptBookChunk(state, {...body, id, revision, query:state.query, token:state.token});
  assert.ok(next && !next.error);
  return next;
}

// İ becomes i + dot above. A later dot below sorts before that dot in NFD.
const split = ["x".repeat(4094) + "İ\u0323z"];
assert.deepEqual(readTurn(begin("ị"), split).matches, [0]);
assert.deepEqual(readTurn(begin("İ"), split).matches, []);
const turns = ["İ", "🙂" + "\u0301".repeat(8186), "goal", "İ\u0323z"];
const pending = readTurn(begin("İ"), turns);
assert.equal(pending.next, 3);
assert.equal(pending.within, 2);
assert.deepEqual(pending.matches, [0]);
const late = {...bookReadChunk({id, context:revision, passages:turns}, id, revision, pending.next, pending.within),
  id, revision, query:pending.query, token:pending.token};
assert.equal(acceptBookChunk(beginBookSearch(id, revision, 2, pending.query), late), undefined);
const stopped = acceptBookChunk(pending, {id, revision, token:1, query:pending.query, error:"permission lost"});
assert.ok(stopped?.error);
assert.deepEqual(stopped.pendingMarks, []);
assert.deepEqual(stopped.matches, [0]);
assert.equal(acceptBookChunk(stopped, late), undefined);
assert.deepEqual(readTurn(pending, turns).matches, [0]);
assert.deepEqual(readTurn(readTurn(begin("goal ị"), turns), turns).matches, [2]);

// A single cluster can outlive many fragments. Check both ends and its interior.
const cluster = ["İ" + "\u0301".repeat(10000) + "\u0323", "fin"];
for (const term of ["ị", "\u0301\u0301", "\u0301 fin"]) {
  const intermediate = readTurn(begin(term), cluster);
  assert.equal(intermediate.within, 16 * 1024);
  const width = intermediate.query.normalize("NFD").length - 1;
  assert.equal(intermediate.pendingMarks.length, 1);
  for (const run of intermediate.pendingMarks) {
    assert.ok(run.prefix.length <= width && (run.suffix?.length ?? 0) <= width);
  }
  const result = readTurn(intermediate, cluster);
  assert.deepEqual(result.pendingMarks, []);
  assert.equal(result.complete, true);
  assert.deepEqual(result.matches, [0]);
}

// The omitted middle is not adjacency. A combining grapheme joiner blocks reordering.
const separated = ["İ" + "\u0301".repeat(10000) + "\u0300"];
assert.deepEqual(readTurn(readTurn(begin("\u0307\u0300"), separated), separated).matches, []);
assert.deepEqual(readTurn(begin("İ"), ["x".repeat(4094) + "İ\u034f\u0323"]).matches, [0]);

// A UTF-8 cut after Σ can look like a word ending. Fold only for matching,
// leaving the original search key in the transport and stale-response checks.
const sigma = ["x".repeat(4092) + "ΟΣΑ", "ΟΣ", "οσ", "ος", "Ο\u0301Σ", "Ο\u03F9Α"];
assert.deepEqual(readTurn(begin("ΟΣΑ"), sigma).matches, [0]);
const finalSigma = begin("ΟΣ");
assert.equal(finalSigma.query, "ος");
assert.equal(acceptBookChunk(finalSigma, chunk("οσ", 0, 1, ["ΟΣ"])), undefined);
for (const term of ["ΟΣ", "ος", "οσ"]) {
  assert.deepEqual(readTurn(begin(term), sigma).matches, [0, 1, 2, 3]);
}
assert.deepEqual(readTurn(begin("όσ"), sigma).matches, [4]);
assert.deepEqual(readTurn(begin("ΟΣΒ"), sigma).matches, []);

const contextFixture = JSON.parse(readFileSync("tests/fixtures/book-context.json", "utf8")) as {
  name:string; source:string; expectedRawRevision:string; expectedContext:string;
  projection:{title:string; author:string; chapters:Array<[number,string]>; passages:string[]};
};
assert.equal(createHash("sha256").update(contextFixture.source).digest("hex"), contextFixture.expectedRawRevision);
assert.equal(await bookRenderedContext({...contextFixture.projection, name:contextFixture.name,
  revision:contextFixture.expectedRawRevision}), contextFixture.expectedContext);
console.log("PASS Books shared Native/Web parsed-context fixture " + contextFixture.expectedContext);
