import React, { useState } from "react";
import { flushSyncReact, mountReact } from "../../../renderers/react.js";
import { themes } from "../../../packages/ui-kit/tokens.js";
import { Badge, Button, Card, Typography } from "../../../packages/ui-kit/react/index.js";
import { flush, resetScene } from "../../../shared/scene.js";
import { installBenchDriver } from "../../shared/bench_driver.js";

if (typeof globalThis.queueMicrotask !== "function") {
  globalThis.queueMicrotask = (fn) => Promise.resolve().then(fn);
}

const el = React.createElement;

const BenchRow = React.memo(function BenchRow({ id, label, selected }) {
  return el(
    "row",
    { id: `row-${id}`, selected },
    el("label", null, String(id)),
    el("label", null, label)
  );
});

function BenchApp() {
  const [theme, setTheme] = useState("dark");
  const [rows, setRows] = useState([]);
  const [selectedId, setSelectedId] = useState(0);
  const [burst, setBurst] = useState(0);
  const rowsRef = React.useRef(rows);
  rowsRef.current = rows;

  React.useMemo(() => {
    installBenchDriver({
      create1k(raw) {
        flushSyncReact(() => {
          setSelectedId(0);
          setRows(raw);
        });
      },
      replace1k(raw) {
        flushSyncReact(() => {
          setSelectedId(0);
          setRows(raw);
        });
      },
      update10th() {
        flushSyncReact(() => {
          setRows((cur) =>
            cur.map((r, i) => (i % 10 === 0 ? { id: r.id, label: r.label + " !" } : r))
          );
        });
      },
      selectRow(seq) {
        const cur = rowsRef.current;
        if (cur.length > 0) {
          flushSyncReact(() => {
            setSelectedId(cur[(seq * 37) % cur.length].id);
          });
        }
      },
      swapRows() {
        flushSyncReact(() => {
          setRows((cur) => {
            if (cur.length < 999) return cur;
            const copy = cur.slice();
            const tmp = copy[1];
            copy[1] = copy[998];
            copy[998] = tmp;
            return copy;
          });
        });
      },
      append1k(raw) {
        flushSyncReact(() => {
          setRows((cur) => cur.concat(raw));
        });
      },
      clearRows() {
        flushSyncReact(() => {
          setSelectedId(0);
          setRows([]);
        });
      },
      toggleTheme(nextTheme) {
        flushSyncReact(() => {
          setTheme(nextTheme);
        });
      },
      burstTick(seq) {
        flushSyncReact(() => {
          setBurst(seq);
        });
      },
      flushSync() {
        mounted?.flush();
      },
    });
  }, []);

  const t = themes[theme] || themes.dark;
  return el(
    "column",
    {
      id: "bench-root",
      theme,
      background: t.background,
      color: t.foreground,
      width: "full",
      height: "full",
      padding: 12,
      gap: 8,
    },
    el(
      Card,
      { id: "bench-card", theme, title: "GPUI Framework Benchmark" },
      el(
        "row",
        { id: "bench-header", gap: 8, align: "center" },
        el(Typography, { id: "bench-title", variant: "h2" }, "React Benchmark"),
        el(Badge, { id: "bench-badge", theme }, `rows:${rows.length} burst:${burst}`),
        el(
          Button,
          {
            id: "bench-theme-btn",
            theme,
            size: "sm",
            onClick: () => setTheme((x) => (x === "dark" ? "light" : "dark")),
          },
          theme === "dark" ? "Light" : "Dark"
        )
      )
    ),
    el(
      "column",
      { id: "bench-list", gap: 2 },
      rows.map((row) =>
        el(BenchRow, {
          key: row.id,
          id: row.id,
          label: row.label,
          selected: selectedId === row.id,
        })
      )
    )
  );
}

const root = resetScene();
let mounted = null;
mounted = mountReact(el(BenchApp), root);
globalThis.__cavettoReactFlushSync = flushSyncReact;
flush();
globalThis.__cavettoTick = () => {
  mounted.flush();
  return flush();
};
