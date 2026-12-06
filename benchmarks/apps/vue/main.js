import { defineComponent, h, nextTick, ref, shallowRef } from "vue";
import { createApp } from "../../../renderers/vue.js";
import { themes } from "../../../packages/ui-kit/tokens.js";
import { Badge, Button, Card, Typography } from "../../../packages/ui-kit/vue/index.js";
import { flush, resetScene } from "../../../shared/scene.js";
import { installBenchDriver } from "../../shared/bench_driver.js";

if (typeof globalThis.queueMicrotask !== "function") {
  globalThis.queueMicrotask = (fn) => Promise.resolve().then(fn);
}

const BenchRow = defineComponent({
  props: {
    id: { type: Number, required: true },
    label: { type: String, required: true },
    selected: { type: Boolean, required: true },
  },
  setup(props) {
    return () =>
      h("row", { id: `row-${props.id}`, selected: props.selected }, [
        h("label", null, String(props.id)),
        h("label", null, props.label),
      ]);
  },
});

const BenchApp = {
  setup() {
    const theme = ref("dark");
    const rows = ref([]);
    const selectedId = ref(0);
    const burst = ref(0);

    installBenchDriver({
      create1k(raw) {
        selectedId.value = 0;
        rows.value = raw;
      },
      replace1k(raw) {
        selectedId.value = 0;
        rows.value = raw;
      },
      update10th() {
        const cur = rows.value;
        for (let i = 0; i < cur.length; i += 10) {
          cur[i].label += " !";
        }
      },
      selectRow(seq) {
        const cur = rows.value;
        if (cur.length === 0) return;
        selectedId.value = cur[(seq * 37) % cur.length].id;
      },
      swapRows() {
        const cur = rows.value;
        if (cur.length < 999) return;
        const tmp = cur[1];
        cur[1] = cur[998];
        cur[998] = tmp;
      },
      append1k(raw) {
        rows.value.push(...raw);
      },
      clearRows() {
        selectedId.value = 0;
        rows.value = [];
      },
      toggleTheme(nextTheme) {
        theme.value = nextTheme;
      },
      burstTick(seq) {
        burst.value = seq;
      },
      flushSync() {},
    });

    return () => {
      const t = themes[theme.value] || themes.dark;
      const curRows = rows.value;
      const sel = selectedId.value;
      return h(
        "column",
        {
          id: "bench-root",
          theme: theme.value,
          background: t.background,
          color: t.foreground,
          width: "full",
          height: "full",
          padding: 12,
          gap: 8,
        },
        [
          h(Card, { id: "bench-card", theme: theme.value, title: "GPUI Framework Benchmark" }, () => [
            h("row", { id: "bench-header", gap: 8, align: "center" }, [
              h(Typography, { id: "bench-title", variant: "h2" }, () => "Vue Benchmark"),
              h(Badge, { id: "bench-badge", theme: theme.value }, () => `rows:${curRows.length} burst:${burst.value}`),
              h(
                Button,
                {
                  id: "bench-theme-btn",
                  theme: theme.value,
                  size: "sm",
                  onClick: () => {
                    theme.value = theme.value === "dark" ? "light" : "dark";
                  },
                },
                () => (theme.value === "dark" ? "Light" : "Dark")
              ),
            ]),
          ]),
          h(
            "column",
            { id: "bench-list", gap: 2 },
            curRows.map((row) =>
              h(BenchRow, {
                key: row.id,
                id: row.id,
                label: row.label,
                selected: sel === row.id,
              })
            )
          ),
        ]
      );
    };
  },
};

const root = resetScene();
createApp(BenchApp).mount(root);
flush();
globalThis.__cavettoTick = () => flush();
globalThis.__cavettoNextTick = nextTick;
