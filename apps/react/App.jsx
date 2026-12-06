import React, { useCallback, useMemo, useState } from "react";

const el = React.createElement;

export default function App() {
  const [count, setCount] = useState(0);
  const [clicks, setClicks] = useState(0);
  const [start, setStart] = useState(0);
  const [theme, setTheme] = useState("light");
  const [expanded, setExpanded] = useState(false);
  const [order, setOrder] = useState(() => Array.from({ length: 1000 }, (_, i) => i));
  const rows = useMemo(() => Array.from({ length: 48 }, (_, i) => start + i), [start]);

  const onEventClick = useCallback(() => {
    const inc = () => setClicks((v) => v + 1);
    if (typeof globalThis.__cavettoReactFlushSync === "function") {
      globalThis.__cavettoReactFlushSync(inc);
    } else {
      inc();
    }
  }, []);

  globalThis.__cavettoDrive = (op, value) => {
    const run = () => {
      if (op === "counter") setCount(value);
      else if (op === "window") setStart(value);
      else if (op === "theme") setTheme(value);
      else if (op === "reorder") {
        setExpanded(true);
        setOrder((v) => [...v].reverse());
      } else if (op === "collapse") setExpanded(false);
      else throw Error("Unknown operation " + op);
    };
    if (typeof globalThis.__cavettoReactFlushSync === "function") {
      globalThis.__cavettoReactFlushSync(run);
    } else {
      run();
    }
  };

  return el(
    "panel",
    { id: "app", theme },
    el("label", { id: "counter" }, "Count: ", String(count)),
    el(
      "button",
      { id: "event-button", onClick: onEventClick },
      "Clicks: ",
      String(clicks)
    ),
    expanded
      ? el(
          "list",
          { id: "reorder" },
          order.map((id) => el("row", { key: id, id: "order-" + id }, `Row ${id}`))
        )
      : el(
          "list",
          { id: "tracks" },
          rows.map((id) => el("row", { key: id, id: "track-" + id }, `Track ${id}`))
        )
  );
}
