import { computed, h, ref } from "vue";

export default {
  setup() {
    const count = ref(0);
    const clicks = ref(0);
    const start = ref(0);
    const theme = ref("light");
    const expanded = ref(false);
    const order = ref(Array.from({ length: 1000 }, (_, i) => i));
    const rows = computed(() =>
      Array.from({ length: 48 }, (_, i) => ({
        id: start.value + i,
        title: "Track " + (start.value + i),
      }))
    );

    globalThis.__cavettoDrive = (op, value) => {
      if (op === "counter") count.value = value;
      else if (op === "window") start.value = value;
      else if (op === "theme") theme.value = value;
      else if (op === "reorder") {
        expanded.value = true;
        order.value = [...order.value].reverse();
      } else if (op === "collapse") expanded.value = false;
      else throw Error("Unknown operation " + op);
    };

    const onEventClick = () => {
      clicks.value += 1;
    };

    return () =>
      h("panel", { id: "app", theme: theme.value }, [
        h("label", { id: "counter" }, ["Count: ", String(count.value)]),
        h(
          "button",
          { id: "event-button", onClick: onEventClick },
          ["Clicks: ", String(clicks.value)]
        ),
        expanded.value
          ? h(
              "list",
              { id: "reorder" },
              order.value.map((id) => h("row", { key: id, id: "order-" + id }, `Row ${id}`))
            )
          : h(
              "list",
              { id: "tracks" },
              rows.value.map((item) => h("row", { key: item.id, id: "track-" + item.id }, item.title))
            ),
      ]);
  },
};
