// Spec: docs/specs/node-compat.md
// Transfer real SQLite images, changesets and patchsets in both directions.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync, readdirSync, rmSync, writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {DatabaseSync, constants} from "node:sqlite";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node 24.24.0");
const dir = mkdtempSync(join(tmpdir(), "cavetto-sqlite-"));
const probe = join(dir, "sqlite.cjs");
const base = new DatabaseSync(":memory:");
base.exec("CREATE TABLE docs(id INTEGER PRIMARY KEY, body TEXT); CREATE TABLE aux(k INTEGER PRIMARY KEY); INSERT INTO docs VALUES(1, 'one')");
const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString("hex");
const initial = hex(base.serialize());
const capture = base.createSession();
base.exec("UPDATE docs SET body='two'; INSERT INTO docs VALUES(2,'三'); INSERT INTO aux VALUES(8)");
const input = {initial, changes:hex(capture.changeset()), patch:hex(capture.patchset())};
capture.close();
base.close();

const script = `{
  const sqlite = process.getBuiltinModule("node:sqlite");
  const assert = process.getBuiltinModule("assert").strict;
  const fs = process.getBuiltinModule("fs");
  const from = str => new Uint8Array(Buffer.from(str, "hex"));
  const hex = bytes => Buffer.from(bytes).toString("hex");
  const incoming = ${JSON.stringify(input)};
  const report = value => {
    const json = JSON.stringify(value);
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  (async () => {
    const db = new sqlite.DatabaseSync(":memory:");
    assert.equal(db.location(), null);
    assert.equal(db.serialize().length, 4096);
    db.deserialize(from(incoming.initial));
    const events = [];
    const dc = process.getBuiltinModule("node:diagnostics_channel");
    const record = msg => {
      assert.equal(msg.database, db);
      assert.ok(msg.duration >= 0);
      events.push(msg.sql);
    };
    dc.subscribe("sqlite.db.query", record);
    assert.equal(db.prepare("SELECT body FROM docs WHERE id = ?").get(1).body, "one");
    dc.unsubscribe("sqlite.db.query", record);
    assert.deepEqual(events, ["SELECT body FROM docs WHERE id = 1.0"]);
    db.function("increment", {useBigIntArguments:true}, n => n+1n);
    db.aggregate("sum_len", {
      start: () => ({total:0}),
      step(state, x) {state.total += x.length; return state;},
      result: state => state.total,
    });
    const failure = {};
    db.function("fail_js", () => {throw failure;});
    assert.throws(() => db.exec("UPDATE docs SET body = fail_js()"), error => error === failure);
    assert.equal(db.prepare("SELECT body FROM docs").get().body,"one");
    const names = [];
    const applied = db.applyChangeset(from(incoming.changes), {filter(name) {
      names.push(name);
      return name === "docs";
    }});
    assert.equal(applied, true);
    assert.deepEqual(names, ["docs","aux"]);
    assert.equal(db.prepare("SELECT * FROM aux").get(), undefined);
    assert.equal(db.applyChangeset(from(incoming.changes)), false);
    const conflicts = [];
    assert.equal(db.applyChangeset(from(incoming.changes), {onConflict(kind) {
      conflicts.push(kind);
      return sqlite.constants.SQLITE_CHANGESET_OMIT;
    }}), true);
    assert.deepEqual(conflicts, [sqlite.constants.SQLITE_CHANGESET_DATA, sqlite.constants.SQLITE_CHANGESET_CONFLICT]);
    db.deserialize(from(incoming.initial));
    assert.equal(db.applyChangeset(from(incoming.patch)), true);
    assert.equal(db.prepare("SELECT increment(41) AS n").get().n,42);
    assert.equal(db.prepare("SELECT sum_len(body) AS n FROM docs").get().n,4);
    const stmt = db.prepare("SELECT id AS key, body, ? AS extra FROM docs ORDER BY id");
    const cols = stmt.columns();
    assert.equal(Object.getPrototypeOf(cols[0]), null);
    stmt.setReturnArrays(true);
    assert.deepEqual(stmt.all(7), [[1,"two",7],[2,"三",7]]);
    const expanded = stmt.expandedSQL;
    stmt.close();
    assert.throws(() => stmt.get(), {code:"ERR_INVALID_STATE"});
    const tag = db.createTagStore(1);
    const put = value => tag.run\`UPDATE docs SET body=\${value} WHERE id=1\`;
    const session = db.createSession({table:"docs"});
    assert.equal(session.changeset().length, 0);
    put("first");
    put("it's bound");
    assert.equal(tag.size, 1);
    const rows = tag.all\`SELECT * FROM docs ORDER BY id\`;
    assert.equal(tag.size, 1);
    const staleRows = tag.iterate\`SELECT * FROM docs ORDER BY id\`;
    staleRows.next();
    tag.get\`SELECT * FROM docs ORDER BY id\`;
    assert.throws(() => staleRows.next(), {code:"ERR_INVALID_STATE"});
    assert.throws(() => tag.get\`SELECT ?\`, {code:"ERR_INVALID_ARG_VALUE"});
    tag.clear();
    assert.equal(tag.size, 0);
    db.exec("DELETE FROM aux");
    const changes = hex(session.changeset()), patch = hex(session.patchset());
    session.close();
    assert.throws(() => session.patchset(), {code:"ERR_INVALID_STATE"});
    const replica = new sqlite.DatabaseSync(":memory:");
    replica.deserialize(from(incoming.initial));
    replica.exec("INSERT INTO docs VALUES(2,'conflict')");
    assert.equal(replica.applyChangeset(from(incoming.changes)), false);
    assert.equal(replica.prepare("SELECT body FROM docs WHERE id=1").get().body,"one");
    assert.throws(() => replica.applyChangeset(from(incoming.changes), {onConflict() { throw Error("rollback"); }}), /rollback/);
    assert.equal(replica.applyChangeset(from(incoming.changes), {onConflict() {return sqlite.constants.SQLITE_CHANGESET_REPLACE;}}),true);
    assert.deepEqual(replica.prepare("SELECT * FROM docs ORDER BY id").all().map(x=>x.body),["two","三"]);
    replica.close();
    const progress = [];
    const pages = await sqlite.backup(db, "out.db", {rate:1, progress(info) { progress.push(info); }});
    const stored = fs.readFileSync("out.db");
    assert.equal(stored.length, pages*4096);
    assert.equal(progress.length, pages-1);
    const image = hex(db.serialize());
    const stale = db.createSession();
    db.close();
    assert.throws(() => stale.changeset(), {code:"ERR_INVALID_STATE"});
    report({status:"PASS", changes, patch, image, backup:hex(stored), pages, progress, rows, cols, expanded, constants:sqlite.constants});
  })().catch(e => report({status:"FAIL", error:String(e),stack:e.stack}));
}`;

type Packet = {status:string, changes:string, patch:string, image:string, backup:string,
  pages:number, constants:typeof constants, rows:{id:number, body:string}[]};
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, BENCH_DENY:"1", BENCH_APP_FILES:"1"}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(output) as Packet;
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return packet;
}
try {
  writeFileSync(probe,script);
  const {image:refImage, backup:refBackup, ...ref} = run(process.execPath,[probe]);
  const {image, backup, ...actual} = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  assert.deepEqual(actual.constants, constants);
  assert.equal(image.length, refImage.length);
  assert.equal(backup.length, refBackup.length);
  for (const bytes of [image, backup]) {
    const db = new DatabaseSync(":memory:");
    db.deserialize(Buffer.from(bytes,"hex"));
    assert.deepEqual(db.prepare("SELECT * FROM docs ORDER BY id").all().map(row=>({...row})),ref.rows);
    db.close();
  }
  for (const bytes of [actual.changes, actual.patch]) {
    const db = new DatabaseSync(":memory:");
    db.deserialize(Buffer.from(input.initial,"hex"));
    assert.equal(db.applyChangeset(Buffer.from(input.changes,"hex")),true);
    assert.equal(db.applyChangeset(Buffer.from(bytes,"hex")),true);
    assert.deepEqual(db.prepare("SELECT * FROM docs ORDER BY id").all().map(row=>({...row})),ref.rows);
    assert.equal(db.prepare("SELECT k FROM aux").get()?.k,8);
    db.close();
  }
  const app = join(dir,"app");
  const files = readdirSync(app,{recursive:true, encoding:"utf8"}).filter(name => name.endsWith("/out.db"));
  assert.equal(files.length,1);
  const saved = new DatabaseSync(join(app,files[0]!),{readOnly:true});
  assert.equal(saved.prepare("PRAGMA integrity_check").get()?.integrity_check,"ok");
  assert.equal(saved.prepare("SELECT body FROM docs WHERE id=1").get()?.body,"it's bound");
  saved.close();
  console.log(JSON.stringify({status:actual.status, pages:actual.pages, changes:actual.changes.length/2, patch:actual.patch.length/2}));
} finally { rmSync(dir,{recursive:true,force:true}); }
