import { createEffect, createMemo, createSignal, flush as solidFlush, For, onCleanup, untrack } from "solid-js";
import { render } from "../../../renderers/solid.js";
import { themes } from "../../../packages/ui-kit/tokens.js";
import { Badge, Button, Card, Typography } from "../../../packages/ui-kit/solid/index.jsx";
import { flush, resetScene } from "../../../shared/scene.js";
import { installBenchDriver } from "../../shared/bench_driver.js";

function createSelector(source) {
  const subs = new Map();
  let prev;
  createEffect(source, (next) => {
    if (prev !== next) {
      subs.get(prev)?.write(false);
      subs.get(next)?.write(true);
      prev = next;
    }
  });
  return (key) => {
    let entry = subs.get(key);
    if (!entry) {
      const [read, write] = createSignal(untrack(source) === key);
      entry = { read, write, refs: 0 };
      subs.set(key, entry);
    }
    entry.refs++;
    onCleanup(() => {
      if (--entry.refs === 0 && subs.get(key) === entry) subs.delete(key);
    });
    return entry.read();
  };
}

function BenchApp() {
  const [theme, setTheme] = createSignal("dark");
  const [rows, setRows] = createSignal([]);
  const [selectedId, setSelectedId] = createSignal(0);
  const [burst, setBurst] = createSignal(0);
  const isSelected = createSelector(selectedId);
  const t = createMemo(() => themes[theme()] || themes.dark);

  const toReactiveRows = (raw) =>
    raw.map((r) => {
      const [label, setLabel] = createSignal(r.label);
      return { id: r.id, label, setLabel };
    });

  installBenchDriver({
    create1k(raw) {
      setSelectedId(0);
      setRows(toReactiveRows(raw));
    },
    replace1k(raw) {
      setSelectedId(0);
      setRows(toReactiveRows(raw));
    },
    update10th() {
      const cur = rows();
      for (let i = 0; i < cur.length; i += 10) {
        cur[i].setLabel(cur[i].label() + " !");
      }
    },
    selectRow(seq) {
      const cur = rows();
      if (cur.length === 0) return;
      const target = cur[(seq * 37) % cur.length];
      setSelectedId(target.id);
    },
    swapRows() {
      const cur = rows();
      if (cur.length < 999) return;
      const copy = cur.slice();
      const tmp = copy[1];
      copy[1] = copy[998];
      copy[998] = tmp;
      setRows(copy);
    },
    append1k(raw) {
      setRows((cur) => cur.concat(toReactiveRows(raw)));
    },
    clearRows() {
      setSelectedId(0);
      setRows([]);
    },
    toggleTheme(nextTheme) {
      setTheme(nextTheme);
    },
    burstTick(seq) {
      setBurst(seq);
    },
    flushSync() {
      solidFlush();
    },
  });

  return (
    <column
      id="bench-root"
      theme={theme()}
      background={t().background}
      color={t().foreground}
      width="full"
      height="full"
      padding={12}
      gap={8}
    >
      <Card id="bench-card" theme={theme()} title="Cavetto · Rune">
        <row id="bench-header" gap={8} align="center">
          <Typography id="bench-title" variant="h2">Solid Benchmark</Typography>
          <Badge id="bench-badge" theme={theme()}>{`rows:${rows().length} burst:${burst()}`}</Badge>
          <Button
            id="bench-theme-btn"
            theme={theme()}
            size="sm"
            onClick={() => setTheme((x) => (x === "dark" ? "light" : "dark"))}
          >
            {theme() === "dark" ? "Light" : "Dark"}
          </Button>
        </row>
      </Card>
      <column id="bench-list" gap={2}>
        <For each={rows()}>
          {(row) => (
            <row id={`row-${row.id}`} selected={isSelected(row.id)} gap={12}>
              <label width={72}>{String(row.id)}</label>
              <label>{row.label()}</label>
            </row>
          )}
        </For>
      </column>
    </column>
  );
}

const root = resetScene();
render(() => <BenchApp />, root);
flush();
globalThis.__cavettoTick = () => {
  solidFlush();
  return flush();
};
