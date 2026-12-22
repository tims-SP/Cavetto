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
console.log("PASS Board v2: exact legacy order, typed source isolation, immutable snapshots, corruption and unchanged bounds");
