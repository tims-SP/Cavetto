// Spec: docs/specs/scene-and-host.md (FTR-UIK-003).
// Exercise Solid's actual TSX transform and outgoing Scene data. Rune owns shaping and pointer selection.
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";
import { buildApplication } from "../app-build.mjs";

const source = String.raw`
  import { createSignal } from "solid-js";
  import { mount } from ${JSON.stringify(path.resolve("packages/cavetto-sdk/src/index.ts"))};
  import { Typography, Button } from ${JSON.stringify(path.resolve("packages/ui-kit/solid/base.tsx"))};
  import { findById, getRoot, getText } from ${JSON.stringify(path.resolve("shared/scene.js"))};

  mount(() => {
    const [percent, setPercent] = createSignal(65);
    const [disabled, setDisabled] = createSignal(false);
    Object.assign(globalThis, { setPercent, setDisabled, getText, node: id => findById(getRoot(), id) });
    return <column>
      <Typography id="excerpt" selectable={true}>{" "}进度{"  "}{percent()}%{"\n"}حفظ{"\u00a0"}完了{" "}</Typography>
      <label id="sentence">
        {percent()}%{" · "}
        <Button id="details" role="link" name={"打开详情 " + percent()} disabled={disabled()}
          onClick={event => globalThis.follow(event, percent())}>詳細{" "}{percent()}%</Button>
        {" / "}{percent() === 0 ? "等待" : "继续"}
      </label>
    </column>;
  });
`;

/** @param {string} script */
function exercise(script) {
  const emitted = [];
  const visits = [];
  const app = vm.createContext({
    console, queueMicrotask, performance, setTimeout, clearTimeout,
    cavettoEmit(raw) { emitted.push(...JSON.parse(raw)); },
    follow(event, percent) {
      assert.equal(event.target, event.currentTarget);
      visits.push([event.currentTarget.id, percent]);
    },
  });
  new vm.Script(script).runInContext(app);
  app.__cavettoTick();
  const excerpt = app.node("excerpt");
  const sentence = app.node("sentence");
  const link = app.node("details");
  assert.ok(excerpt && sentence && link);
  assert.ok(emitted.some(([op, parent, child]) => op === "insert" && parent === sentence.id && child === link.id));
  assert.ok(emitted.some(([op, id, event, on]) => op === "event" && id === link.id && event === "click" && on));

  function expectAttribute(node, key, value) {
    assert.equal(node.attrs[key], value);
    const last = emitted.findLast(([op, id, field]) => op === "attr" && id === node.id && field === key);
    assert.deepEqual(last, ["attr", node.id, key, value]);
  }

  function check(percent, disabled, suffix) {
    assert.equal(app.node("excerpt"), excerpt);
    expectAttribute(excerpt, "selectable", true);
    // An element wrapper, metadata or a listener would prevent a single selectable text run.
    const fragments = Array.from(excerpt.children, child => {
      assert.equal(child.type, "text");
      assert.equal(child.parent, excerpt);
      assert.equal(child.children.length, 0);
      assert.deepEqual(Object.keys(child.attrs ?? {}), []);
      assert.deepEqual(Object.keys(child.listeners ?? {}), []);
      const last = emitted.findLast(([op, id]) => id === child.id && (op === "create" || op === "text"));
      assert.ok(last);
      assert.equal(last[0] === "text" ? last[2] : last[4], child.data);
      return child.data;
    });
    assert.equal(fragments.join(""), ` 进度  ${percent}%\nحفظ\u00a0完了 `);

    assert.equal(app.node("sentence"), sentence);
    assert.equal(app.node("details"), link);
    assert.equal(link.parent, sentence);
    expectAttribute(link, "role", "link");
    expectAttribute(link, "name", "打开详情 " + percent);
    expectAttribute(link, "disabled", disabled);
    assert.equal(app.getText(link), `詳細 ${percent}%`);
    assert.equal(app.getText(sentence), `${percent}% · 詳細 ${percent}% / ${suffix}`);
    const handled = app.__cavettoDispatchEvent({ eventType: "click", targetNodeId: link.id, publicId: "details" });
    app.__cavettoTick();
    assert.equal(handled, !disabled);
  }

  check(65, false, "继续");
  app.setDisabled(true);
  app.setPercent(0);
  app.__cavettoTick();
  check(0, true, "等待");
  app.setPercent(100);
  app.__cavettoTick();
  check(100, true, "继续");
  assert.deepEqual(visits, [[link.id, 65]]);
  app.setDisabled(false);
  app.__cavettoTick();
  check(100, false, "继续");
  assert.deepEqual(visits, [[link.id, 65], [link.id, 100]]);
}

for (const profile of ["debug", "release"]) {
  test(`inline whitespace and an explicit link survive updates and disabled clicks (${profile})`, async t => {
    const dir = await fs.mkdtemp(path.join(os.tmpdir(), "cavetto-inline-"));
    t.after(() => fs.rm(dir, { recursive: true, force: true }));
    // Resolve the same Solid instance as the renderer from the temporary TSX entry.
    await fs.symlink(path.resolve("node_modules"), path.join(dir, "node_modules"), "junction");
    const entry = path.join(dir, "article.tsx");
    const output = path.join(dir, "article.js");
    await fs.writeFile(entry, source);
    await buildApplication({ entry, output, artifactId: "article", framework: "solid", profile });
    exercise(await fs.readFile(output, "utf8"));
  });
}
