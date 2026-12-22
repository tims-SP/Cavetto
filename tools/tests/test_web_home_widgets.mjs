// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

// Exercise the private Home adapter with a disposable library, without a Worker.
const source = readFileSync("platforms/web/cavetto-foundation.js", "utf8");
function section(start, end) {
  const from = source.indexOf(start);
  const to = source.indexOf(end, from);
  assert.ok(from >= 0 && to > from, start);
  return source.slice(from, to);
}
const startHome = vm.runInNewContext(`(async library => {
  let status = "";
  ${section("  function defaultHome()", "  const unavailable = new Set()")}
  ${section("  async function saveHome(", "\n  }")}
  }
  return {
    state: () => structuredClone(home),
    status: () => status,
    async edit(id, edit) {
      const action = "home_edit", owner = 4;
      ${section('if (owner === 4 && action === "home_edit")', '} else if (owner === 4 && action === "home_reset")')}
      }
    }
  };
})`, { structuredClone });

const files = { id: 7, provider: "Files", size: "Wide", contract: 1, hidden: true };
const news = { ...files, id: 2, provider: "News", size: "Compact", hidden: false };
const good = { version: 1, next_id: 12, placements: [files, news] };
const mixed = { ...good, placements: [
  files, { ...files, id: 3, contract: 9 }, news, { ...news, id: 8, contract: 0 },
] };
const backup = { ...good, placements: [news] };

test("Home removes hidden and visible incompatible widgets in one retryable write", async () => {
  const stored = new Map([["home.json", mixed], ["home.previous.json", backup]]);
  const writes = [];
  let fail = true;
  const library = {
    read: key => structuredClone(stored.get(key)),
    store(key, value) {
      writes.push(key);
      if (fail) throw Error("Interrupted");
      stored.set(key, structuredClone(value));
    },
  };
  const host = await startHome(library);
  assert.deepEqual(host.state(), mixed);
  await assert.rejects(host.edit(7, "remove_incompatible"));
  assert.deepEqual(writes, []);
  await host.edit(3, "remove_incompatible");
  assert.match(host.status(), /Could not confirm/);
  assert.deepEqual(host.state(), mixed);
  assert.deepEqual(stored.get("home.json"), mixed);
  assert.deepEqual(writes, ["home.json"]);
  fail = false;
  await host.edit(3, "remove_incompatible");
  assert.deepEqual(host.state(), good);
  assert.deepEqual((await startHome(library)).state(), good);
  await assert.rejects(host.edit(3, "remove_incompatible"));
  assert.deepEqual(writes, ["home.json", "home.json"]);
  assert.deepEqual(stored.get("home.previous.json"), backup);
});

test("Malformed widgets still recover the previous layout", async () => {
  for (const contract of [null, "2", -1, 1.5, 65536]) {
    const corrupt = { ...good, placements: [{ ...files, contract }] };
    const host = await startHome({ read: key => key === "home.json" ? corrupt : backup });
    assert.deepEqual(host.state(), backup);
  }
});
