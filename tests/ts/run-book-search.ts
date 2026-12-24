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
assert.ok(first && !first.error && !first.complete && first.next === 16 && first.matches.length === 0);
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
assert.deepEqual(acceptBookChunk(spaced, chunk(spaced.query, 0, 2, ["North ", " Gate"]))?.matches, [0]);
console.log("PASS Books TS full-text model: complete scan, chunk boundary, Unicode, stale/cancelled and bounded responses");

assert.deepEqual(readPassageAnnotation(null), {highlight:false, note:""});
assert.equal(passageAnnotationValue({highlight:false, note:""}), null);
assert.deepEqual(passageAnnotationValue({highlight:true, note:"讨论🙂"}), {highlight:true, note:"讨论🙂"});
assert.ok(readPassageAnnotation({highlight:false, note:"中".repeat(1365)}));
const exactNote = {highlight:false, note:"中".repeat(1365) + "x"};
assert.deepEqual(readPassageAnnotation(exactNote), exactNote);
assert.equal(readPassageAnnotation({...exactNote, note:exactNote.note + "x"}), undefined);
assert.equal(readPassageAnnotation({highlight:false, note:"中".repeat(1365) + "🙂"}), undefined);
assert.equal(readPassageAnnotation({highlight:"yes", note:"text"}), undefined);
assert.equal(readPassageAnnotation({highlight:true, note:"text", unknown:1}), undefined);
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

const contextFixture = JSON.parse(readFileSync("tests/fixtures/book-context.json", "utf8")) as {
  name:string; source:string; expectedRawRevision:string; expectedContext:string;
  projection:{title:string; author:string; chapters:Array<[number,string]>; passages:string[]};
};
assert.equal(createHash("sha256").update(contextFixture.source).digest("hex"), contextFixture.expectedRawRevision);
assert.equal(await bookRenderedContext({...contextFixture.projection, name:contextFixture.name,
  revision:contextFixture.expectedRawRevision}), contextFixture.expectedContext);
console.log("PASS Books shared Native/Web parsed-context fixture " + contextFixture.expectedContext);
