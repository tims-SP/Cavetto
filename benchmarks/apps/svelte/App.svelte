<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { flushSync } from "svelte";
  import { themes } from "../../../packages/ui-kit/tokens.js";
  import { Badge, Button, Card, Typography } from "../../../packages/ui-kit/svelte/index.js";
  import { installBenchDriver } from "../../shared/bench_driver.js";

  class BenchRow {
    id;
    label = $state("");
    constructor(id, label) {
      this.id = id;
      this.label = label;
    }
  }

  let theme = $state("dark");
  let rows = $state([]);
  let selectedId = $state(0);
  let burst = $state(0);
  let t = $derived(themes[theme] || themes.dark);

  const toReactiveRows = (raw) => raw.map((r) => new BenchRow(r.id, r.label));

  installBenchDriver({
    create1k(raw) {
      flushSync(() => {
        selectedId = 0;
        rows = toReactiveRows(raw);
      });
    },
    replace1k(raw) {
      flushSync(() => {
        selectedId = 0;
        rows = toReactiveRows(raw);
      });
    },
    update10th() {
      flushSync(() => {
        for (let i = 0; i < rows.length; i += 10) {
          rows[i].label += " !";
        }
      });
    },
    selectRow(seq) {
      flushSync(() => {
        if (rows.length === 0) return;
        selectedId = rows[(seq * 37) % rows.length].id;
      });
    },
    swapRows() {
      flushSync(() => {
        if (rows.length < 999) return;
        const tmp = rows[1];
        rows[1] = rows[998];
        rows[998] = tmp;
      });
    },
    append1k(raw) {
      flushSync(() => {
        rows.push(...toReactiveRows(raw));
      });
    },
    clearRows() {
      flushSync(() => {
        selectedId = 0;
        rows = [];
      });
    },
    toggleTheme(nextTheme) {
      flushSync(() => {
        theme = nextTheme;
      });
    },
    burstTick(seq) {
      flushSync(() => {
        burst = seq;
      });
    },
    flushSync() {
      flushSync();
    },
  });
</script>

<column
  id="bench-root"
  {theme}
  background={t.background}
  color={t.foreground}
  width="full"
  height="full"
  padding={12}
  gap={8}
>
  <Card id="bench-card" {theme} title="GPUI Framework Benchmark">
    <row id="bench-header" gap={8} align="center">
      <Typography id="bench-title" variant="h2" text="Svelte Benchmark" />
      <Badge id="bench-badge" {theme} label={`rows:${rows.length} burst:${burst}`} />
      <Button
        id="bench-theme-btn"
        {theme}
        size="sm"
        label={theme === "dark" ? "Light" : "Dark"}
        onclick={() => (theme = theme === "dark" ? "light" : "dark")}
      />
    </row>
  </Card>
  <column id="bench-list" gap={2}>
    {#each rows as row (row.id)}
      <row id={`row-${row.id}`} selected={selectedId === row.id}>
        <label>{String(row.id)}</label>
        <label>{row.label}</label>
      </row>
    {/each}
  </column>
</column>
