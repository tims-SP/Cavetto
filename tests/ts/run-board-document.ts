import assert from "node:assert/strict";
import {BOARD_BYTES, BOARD_ENTRIES, boardByteLength, changeBoardDocument, readBoardDocument, writeBoardDocument} from "../../apps/foundation/board-document.ts";

const first = "1".repeat(64), second = "2".repeat(64), revision = "3".repeat(64);
const snapshot = {title:"A source 🙂", chapter:"A chapter", passage:2, revision, text:"Body **with** its source"};
const excerpt = {kind:"excerpt" as const, id:first, snapshot};
const original = JSON.stringify([first, second]);
const migrated = readBoardDocument(changeBoardDocument(original, {type:"collect", entry:excerpt}));
assert.deepEqual(migrated.entries, [excerpt, {kind:"article", id:first}, {kind:"article", id:second}]);
assert.equal(original, JSON.stringify([first, second]), "reading and reducing cannot rewrite the durable input");
const encoded = writeBoardDocument(migrated);
assert.deepEqual(readBoardDocument(encoded), migrated, "reopen preserves typed source and Reader order");
const recollected = changeBoardDocument(encoded, {type:"collect", entry:excerpt});
assert.equal(recollected, encoded, "collecting an existing immutable snapshot does not duplicate it");
assert.throws(() => changeBoardDocument(encoded, {type:"collect", entry:{...excerpt, snapshot:{...snapshot, text:"Different bytes with the same identity"}}}));
assert.deepEqual(readBoardDocument(changeBoardDocument(encoded, {type:"remove", key:"article:" + first})).entries,
  [excerpt, {kind:"article", id:second}], "identical hashes from two source types cannot remove each other");
assert.deepEqual(readBoardDocument(changeBoardDocument(encoded, {type:"remove", key:"excerpt:" + first})).entries,
  [{kind:"article", id:first}, {kind:"article", id:second}]);
assert.deepEqual(readBoardDocument(undefined), {version:2, entries:[]});
assert.deepEqual(readBoardDocument("[]"), {version:2, entries:[]});
for (const broken of ["null", "{}", "{", '{"version":3,"entries":[]}', '{"version":2,"entries":[],"allow":true}',
  JSON.stringify([first, first]), JSON.stringify(["A".repeat(64)]),
  JSON.stringify({version:2, entries:[{...excerpt, snapshot:{...snapshot, passage:0}}]}),
  JSON.stringify({version:2, entries:[{...excerpt, snapshot:{...snapshot, text:"\ud800"}}]}),
  JSON.stringify({version:2, entries:[{...excerpt, permission:true}]}), " ".repeat(BOARD_BYTES + 1)]) {
  assert.throws(() => readBoardDocument(broken), "corrupt/future/oversize data cannot be converted to an empty collection");
}
const full = Array.from({length:BOARD_ENTRIES}, (_, index) => index.toString(16).padStart(64, "0"));
const fullLegacy = JSON.stringify(full);
assert.equal(readBoardDocument(fullLegacy).entries.length, BOARD_ENTRIES);
assert.throws(() => changeBoardDocument(fullLegacy, {type:"collect", entry:excerpt}), "a full board is not truncated for a new source type");
const moved = readBoardDocument(changeBoardDocument(fullLegacy, {type:"collect", entry:{kind:"article", id:full[100]!}}));
assert.equal(moved.entries.length, BOARD_ENTRIES);
assert.equal(moved.entries[0]?.id, full[100]);
assert.equal(moved.entries[1]?.id, full[0]);
const huge = {...excerpt, snapshot:{...snapshot, text:"🙂".repeat(BOARD_BYTES / 4)}};
assert.throws(() => changeBoardDocument(encoded, {type:"collect", entry:huge}));
assert.equal(boardByteLength("a中🙂"), 8);

// Use a new excerpt key to reach the storage check, including the JSON envelope and escaping.
{
  const bytes = (value: string) => new TextEncoder().encode(value).byteLength;
  const candidate = (text: string) => ({...excerpt, id: second, snapshot: {...snapshot, text}});
  const prepend = (entry: typeof excerpt) => ({version: 2 as const, entries: [entry, ...migrated.entries]});
  const limit = 512 * 1024;
  const prefix = "\"\n";
  const room = limit - bytes(JSON.stringify(prepend(candidate(prefix))));
  const unit = "中🙂";
  const body = prefix + unit.repeat(Math.floor(room / bytes(unit))) + "x".repeat(room % bytes(unit));
  const over = candidate(body + "x");
  const oversized = JSON.stringify(prepend(over));
  assert.equal(bytes(oversized), limit + 1);
  assert.throws(() => readBoardDocument(oversized), /storage limit/);
  assert.throws(() => writeBoardDocument(prepend(over)), /storage limit/);
  assert.throws(() => changeBoardDocument(encoded, {type: "collect", entry: over}), /storage limit/);
  const exact = candidate(body);
  const expected = prepend(exact);
  const accepted = changeBoardDocument(encoded, {type: "collect", entry: exact});
  assert.equal(bytes(accepted), limit);
  assert.equal(accepted, JSON.stringify(expected));
  assert.deepEqual(readBoardDocument(accepted), expected);
}
console.log("PASS Board v2: exact legacy order, typed source isolation, immutable snapshots, corruption and unchanged bounds");

const {BoardDocumentTransport} = await import("../../apps/foundation/board-document-transport.ts");
const transact = (document: string | undefined, change: unknown) => {
  const transport = new BoardDocumentTransport();
  const token = {generation:"vm-7", transaction:1, now:100};
  const send = (value: Record<string, unknown>) => transport.receive({...token, ...value}) as Record<string, unknown>;
  send({op:"begin", bytes:document === undefined ? 0 : boardByteLength(document), snapshot:document === undefined ? "missing" : revision});
  function chunks(content: string) {
    let offset = 0, text = "";
    for (const char of content) {
      if (boardByteLength(text + char) > 16384) {
        send({op:"chunk", text, offset}); offset += boardByteLength(text); text = "";
      }
      text += char;
    }
    if (text) send({op:"chunk", text, offset});
  }
  if (document !== undefined) chunks(document);
  send({op:"finish"});
  const action = JSON.stringify(change);
  send({op:"change", bytes:boardByteLength(action)});
  chunks(action);
  const descriptor = send({op:"finish"});
  let output = "", offset = 0;
  for (;;) {
    const result = send({op:"pull", offset});
    assert.equal(result.snapshot, document === undefined ? "missing" : revision);
    assert.equal(typeof result.text, "string");
    assert.ok(boardByteLength(result.text as string) <= 16384);
    output += result.text;
    offset = result.next as number;
    if (result.done) break;
  }
  assert.equal(offset, descriptor.bytes);
  send({op:"complete"});
  assert.throws(() => send({op:"pull", offset}), "completed output is not replayable");
  return output;
};
assert.equal(transact(original, {type:"collect", entry:excerpt}), encoded);
const unicode = {...excerpt, snapshot:{...snapshot, text:"🙂中".repeat(10000)}};
assert.equal(transact(undefined, {type:"collect", entry:unicode}), changeBoardDocument(undefined, {type:"collect", entry:unicode}));
for (const invalid of [
  {op:"finish"},
  {op:"chunk", offset:1, text:"[]"},
  {op:"chunk", offset:0, text:"\ud800"},
  {op:"chunk", offset:0, text:"x".repeat(16385)},
  {op:"chunk", offset:0, text:"[]", generation:"another-vm"},
  {op:"chunk", offset:0, text:"[]", transaction:2},
  {op:"chunk", offset:0, text:"[]", now:5101},
  {op:"chunk", offset:0, text:"[]", now:99},
  {op:"pull", offset:0},
]) {
  const bridge = new BoardDocumentTransport();
  const token = {generation:"vm-7", transaction:1, now:100};
  bridge.receive({...token, op:"begin", snapshot:revision, bytes:2});
  assert.throws(() => bridge.receive({...token, ...invalid}));
  assert.throws(() => bridge.receive({...token, op:"chunk", offset:0, text:"[]"}), "failed transaction cannot resume");
}
const replay = new BoardDocumentTransport();
replay.receive({op:"begin", generation:"vm-7", transaction:1, now:100, snapshot:revision, bytes:2});
replay.receive({op:"chunk", generation:"vm-7", transaction:1, now:101, text:"[]", offset:0});
assert.throws(() => replay.receive({op:"chunk", generation:"vm-7", transaction:1, now:101, text:"[]", offset:0}));
assert.throws(() => replay.receive({op:"begin", generation:"vm-7", transaction:1, now:102, snapshot:"missing", bytes:0}));
console.log("PASS Board transport: bounded Unicode chunks, VM/transaction binding, ordered completion, replay/expiry fail closed");

const {exportSourceExcerpt, formatBookExport} = await import("../../apps/foundation/source-excerpt.ts");
const expectedCopy = snapshot.text + "\n\n— A source 🙂 · A chapter · passage 2\nSource revision: " + revision + "\n";
assert.equal(exportSourceExcerpt(snapshot), expectedCopy);
assert.throws(() => exportSourceExcerpt({...snapshot, revision:""}));
const renderer = new BoardDocumentTransport();
const renderToken = {generation:"books-vm-9",transaction:1,now:100};
renderer.receive({...renderToken,op:"begin",bytes:boardByteLength(encoded),snapshot:revision});
renderer.receive({...renderToken,op:"chunk",offset:0,text:encoded});
renderer.receive({...renderToken,op:"finish"});
const rendering = renderer.receive({...renderToken,op:"render_excerpt",key:"excerpt:" + first}) as {bytes:number};
const rendered = renderer.receive({...renderToken,op:"pull",offset:0}) as {text:string;next:number;done:boolean};
assert.equal(rendered.text, expectedCopy);
assert.equal(rendered.next, rendering.bytes);
assert.equal(rendered.done, true);
renderer.receive({...renderToken,op:"complete"});
console.log("PASS source excerpt export: complete quotation, source metadata/context and bounded owned-realm rendering");
const fileLimit = 256 * 1024;
const overhead = boardByteLength(exportSourceExcerpt({...snapshot,text:""}));
const atLimit = exportSourceExcerpt({...snapshot,text:"x".repeat(fileLimit - overhead)});
assert.equal(boardByteLength(atLimit), fileLimit);
assert.equal(boardByteLength(exportSourceExcerpt({...snapshot,text:"x".repeat(fileLimit - overhead) + "🙂"})), fileLimit + 4);
console.log("PASS source export byte boundary includes metadata and full Unicode bytes without truncation");

// Direct Books exports have a distinct, stable format and filename digest.
const direct = {...snapshot, passage: "2"};
assert.equal(formatBookExport(direct),
  "Body **with** its source\n\n— A source 🙂 · A chapter · passage 2 · SHA-256 " + revision + "\n");
for (const invalid of [
  null, {}, snapshot, {...direct, passage: "02"}, {...direct, text: null},
  {...direct, passage: "0"}, {...direct, passage: "9007199254740992"},
  {...direct, passage: "1e1"}, {...direct, passage: "1\n"},
  {...direct, revision: "not-a-digest"}, {...direct, revision: "A".repeat(64)},
  {...direct, title: "\ud800"}, {...direct, chapter: "\udc00"}, {...direct, text: "x\ud800"},
  {...direct, privateNote: "extra"},
]) {
  assert.equal(formatBookExport(invalid), null);
}
assert.ok(formatBookExport({...direct, passage: String(Number.MAX_SAFE_INTEGER)})?.includes("passage 9007199254740991"));
console.log("PASS Books export: exact Markdown, Unicode and rejected malformed requests");
