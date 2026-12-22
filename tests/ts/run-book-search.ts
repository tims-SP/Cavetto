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
console.log("PASS Books annotation model: UTF-8 limits, empty removal and unreadable state protection");
