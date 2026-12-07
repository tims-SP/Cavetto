/**
 * Cavetto UI Kit — Vue 3 adapter (`U7`) exporting all 66 cataloged components
 * sharing `packages/ui-kit/tokens.js` and Host Contract primitives (`@vue/runtime-core`).
 */
import { defineComponent, h, ref, computed } from "vue";
import { resolveButtonRecipe, resolveCardRecipe, themes, scales } from "../tokens.js";

const fc = (fn) =>
  defineComponent({
    inheritAttrs: false,
    setup(_p, ctx) {
      return () => fn(ctx.attrs, ctx);
    },
  });

const themeOf = (p) => themes[p?.theme || "dark"] || themes.dark;
const textChild = (props, fallback = "") => props.children ?? props.label ?? fallback;

export const Button = fc((props, { slots }) => {
  const r = resolveButtonRecipe({ variant: props.variant, size: props.size, theme: props.theme });
  return h(
    "button",
    {
      id: props.id,
      testId: props.testId,
      role: "button",
      label: props.label,
      disabled: !!props.disabled,
      background: r.background,
      color: r.color,
      borderColor: r.borderColor,
      borderWidth: r.borderWidth,
      padding: r.padding,
      fontSize: r.fontSize,
      radius: r.radius,
      stateRecipes: r.stateRecipes,
      onClick: (ev) => !props.disabled && props.onClick?.(ev),
    },
    slots.default ? slots.default() : textChild(props, "Button")
  );
});

export const ButtonGroup = fc((props, { slots }) =>
  h("row", { id: props.id, role: "group", gap: 2 }, slots.default?.())
);

export const Badge = fc((props, { slots }) => {
  const t = themeOf(props);
  const bg = props.variant === "destructive" ? t.destructive : props.variant === "secondary" ? t.secondary : t.primary;
  return h(
    "panel",
    { id: props.id, role: "status", background: bg, color: t.primaryForeground, radius: scales.radius.full, padding: 4, fontSize: scales.fontSize.xs },
    h("label", null, slots.default ? slots.default() : textChild(props, ""))
  );
});

export const Card = fc((props, { slots }) => {
  const r = resolveCardRecipe(props.theme);
  const t = themeOf(props);
  return h(
    "column",
    { id: props.id, role: "region", background: r.background, color: r.color, borderColor: r.borderColor, borderWidth: r.borderWidth, radius: r.radius, padding: r.padding, gap: r.gap },
    [
      props.title ? h("label", { fontSize: scales.fontSize.lg, fontWeight: "semibold" }, props.title) : null,
      props.description ? h("label", { fontSize: scales.fontSize.xs, color: t.mutedForeground }, props.description) : null,
      ...(slots.default ? slots.default() : []),
    ].filter(Boolean)
  );
});

export const Alert = fc((props, { slots }) => {
  const t = themeOf(props);
  const border = props.variant === "destructive" ? t.destructive : t.border;
  return h(
    "column",
    { id: props.id, role: "alert", borderColor: border, borderWidth: 1, radius: scales.radius.md, padding: scales.spacing[3], background: t.card },
    [
      props.title ? h("label", { fontWeight: "semibold" }, props.title) : null,
      ...(slots.default ? slots.default() : []),
    ].filter(Boolean)
  );
});

export const AspectRatio = fc((props, { slots }) => {
  const w = props.width || 240;
  return h("panel", { id: props.id, width: w, height: Math.round(w / (props.ratio || 16 / 9)), clip: true }, slots.default?.());
});

export const Avatar = fc((props) => {
  const t = themeOf(props);
  const size = props.size || 36;
  return h(
    "panel",
    { id: props.id, width: size, height: size, radius: 9999, background: t.secondary, align: "center", justify: "center" },
    props.src ? h("image", { src: props.src, alt: props.alt || "avatar", fit: "cover" }) : h("label", null, props.fallback || "?")
  );
});

export const Breadcrumb = fc((props) =>
  h(
    "row",
    { id: props.id, role: "navigation", name: "Breadcrumb", gap: 4 },
    (props.items || []).map((it, idx) =>
      h("row", { gap: 4 }, [idx > 0 ? h("label", null, "/") : null, h("label", null, it.label ?? String(it))].filter(Boolean))
    )
  )
);

export const Empty = fc((props, { slots }) =>
  h(
    "column",
    { id: props.id, padding: 16, align: "center", justify: "center", gap: 8 },
    [
      h("label", { fontWeight: "semibold" }, props.title || "Empty"),
      props.description ? h("label", { fontSize: 12 }, props.description) : null,
      ...(slots.default ? slots.default() : []),
    ].filter(Boolean)
  )
);

export const Item = fc((props, { slots }) =>
  h("row", { id: props.id, padding: 8, gap: 8, onClick: props.onClick }, slots.default ? slots.default() : h("label", null, props.label || ""))
);

export const Kbd = fc((props, { slots }) =>
  h("panel", { id: props.id, background: themes.dark.secondary, borderColor: themes.dark.border, borderWidth: 1, radius: 4, padding: 4 }, h("label", { fontSize: 11 }, slots.default ? slots.default() : textChild(props)))
);

export const Marker = fc((props) =>
  h("panel", { id: props.id, width: 8, height: 8, radius: 9999, background: props.color || themes.dark.accent })
);

export const Progress = fc((props) => {
  const pct = Math.max(0, Math.min(100, Number(props.value || 0)));
  return h(
    "panel",
    { id: props.id, role: "progressbar", value: pct, width: props.width || 200, height: 8, radius: 4, background: themes.dark.secondary },
    h("panel", { width: `${pct}%`, height: 8, radius: 4, background: themes.dark.primary })
  );
});

export const Separator = fc((props) => h("divider", { id: props.id, role: "separator" }));
export const Skeleton = fc((props) => h("panel", { id: props.id, width: props.width || 120, height: props.height || 16, radius: 4, background: themes.dark.secondary, opacity: 0.6 }));
export const Spinner = fc((props) => h("label", { id: props.id, role: "status", busy: true }, props.label || "Loading..."));
export const Typography = fc((props, { slots }) => {
  const sizes = { h1: 24, h2: 20, h3: 16, p: 14, muted: 12 };
  return h("label", { id: props.id, fontSize: sizes[props.variant || "p"] || 14, fontWeight: props.variant?.startsWith("h") ? "bold" : "normal" }, slots.default ? slots.default() : textChild(props));
});
export const Direction = fc((props, { slots }) => h("panel", { id: props.id, direction: props.dir || "column" }, slots.default?.()));

export const Label = fc((props, { slots }) => h("label", { id: props.id, fontSize: scales.fontSize.sm, fontWeight: "medium" }, slots.default ? slots.default() : props.text || ""));
export const Field = fc((props, { slots }) =>
  h(
    "column",
    { id: props.id, gap: 4 },
    [
      props.label ? h(Label, null, () => props.label) : null,
      ...(slots.default ? slots.default() : []),
      props.description ? h("label", { fontSize: 11, color: themes.dark.mutedForeground }, props.description) : null,
      props.error ? h("label", { fontSize: 11, color: themes.dark.destructive }, props.error) : null,
    ].filter(Boolean)
  )
);

export const Input = fc((props) =>
  h("input", {
    id: props.id, testId: props.testId, role: "textbox", name: props.name || props.placeholder,
    value: props.value ?? "", placeholder: props.placeholder ?? "", disabled: !!props.disabled, readOnly: !!props.readOnly, invalid: !!props.invalid,
    onInput: (ev) => props.onInput?.(ev.value ?? ev.text ?? ""), onChange: (ev) => props.onChange?.(ev.value ?? ev.text ?? ""),
  })
);

export const Textarea = fc((props) =>
  h("textarea", {
    id: props.id, testId: props.testId, role: "textbox", value: props.value ?? "", placeholder: props.placeholder ?? "",
    disabled: !!props.disabled, height: props.height || 80, onInput: (ev) => props.onInput?.(ev.value ?? ev.text ?? ""),
  })
);

export const InputGroup = fc((props, { slots }) =>
  h("row", { id: props.id, gap: 4, borderColor: themes.dark.border, borderWidth: 1, radius: 6, padding: 4 },
    [props.prefix ? h("label", null, props.prefix) : null, ...(slots.default ? slots.default() : []), props.suffix ? h("label", null, props.suffix) : null].filter(Boolean))
);

export const Checkbox = fc((props) =>
  h("checkbox", {
    id: props.id, testId: props.testId, role: "checkbox", label: props.label, checked: !!props.checked, disabled: !!props.disabled,
    onChange: (ev) => props.onCheckedChange?.(ev.checked ?? !props.checked), onClick: () => props.onCheckedChange?.(!props.checked),
  })
);

export const Switch = fc((props) =>
  h("switch", {
    id: props.id, testId: props.testId, role: "switch", label: props.label, checked: !!props.checked, disabled: !!props.disabled,
    onChange: (ev) => props.onCheckedChange?.(ev.checked ?? !props.checked), onClick: () => props.onCheckedChange?.(!props.checked),
  })
);

export const RadioGroup = fc((props) =>
  h("column", { id: props.id, role: "radiogroup", gap: 4 },
    (props.options || []).map((opt) =>
      h("button", { id: props.id ? `${props.id}-${opt.value}` : undefined, role: "radio", selected: props.value === opt.value, onClick: () => props.onValueChange?.(opt.value) },
        (props.value === opt.value ? "(o) " : "( ) ") + opt.label)
    )
  )
);

export const Slider = fc((props) => {
  const val = Number(props.value ?? 50);
  const step = props.step ?? 5;
  return h("row", { id: props.id, role: "slider", value: val, gap: 6 }, [
    h("button", { onClick: () => props.onValueChange?.(Math.max(props.min ?? 0, val - step)) }, "-"),
    h("label", null, String(val)),
    h("button", { onClick: () => props.onValueChange?.(Math.min(props.max ?? 100, val + step)) }, "+"),
  ]);
});

export const Toggle = fc((props, { slots }) =>
  h(Button, { id: props.id, selected: !!props.pressed, variant: props.pressed ? "default" : "outline", onClick: () => props.onPressedChange?.(!props.pressed) },
    () => (slots.default ? slots.default() : textChild(props, "Toggle")))
);

export const ToggleGroup = fc((props) =>
  h("row", { id: props.id, role: "group", gap: 4 },
    (props.items || []).map((it) => h(Toggle, { pressed: props.value === it.value, onPressedChange: () => props.onValueChange?.(it.value) }, () => it.label)))
);

export const NativeSelect = fc((props) =>
  h("row", { id: props.id, role: "combobox", gap: 4 },
    (props.options || []).map((opt) => h("button", { selected: props.value === opt.value, onClick: () => props.onValueChange?.(opt.value) }, opt.label)))
);

export const InputOTP = fc((props) =>
  h(Input, { id: props.id, value: props.value, placeholder: props.placeholder || "000000", onInput: (v) => props.onChange?.(String(v).slice(0, props.maxLength || 6)) })
);

export const Questionnaire = fc((props, { slots }) =>
  h("column", { id: props.id, role: "form", gap: 8 }, [props.title ? h("label", { fontWeight: "bold" }, props.title) : null, ...(slots.default ? slots.default() : [])].filter(Boolean))
);

const overlaySurface = (props, children) =>
  props.open
    ? h("overlay_scope", { id: props.id, overlayScope: props.scope, modal: !!props.modal, open: true, anchorRef: props.anchorRef, onDismiss: () => props.onOpenChange?.(false) }, children)
    : null;

export const Dialog = fc((props, { slots }) =>
  h("column", { id: props.id ? `${props.id}-root` : undefined }, [
    props.trigger || null,
    overlaySurface({ ...props, scope: "modal", modal: true }, h("column", { gap: 8, padding: 8 }, [
      props.title ? h("label", { fontSize: 16, fontWeight: "bold" }, props.title) : null,
      props.description ? h("label", { fontSize: 12, color: themes.dark.mutedForeground }, props.description) : null,
      ...(slots.default ? slots.default() : []),
    ].filter(Boolean))),
  ].filter(Boolean))
);

export const AlertDialog = fc((props, ctx) => h(Dialog, { ...props, id: props.id || "alert-dialog" }, ctx.slots));
export const Popover = fc((props, { slots }) => h("column", null, [props.trigger || null, overlaySurface({ ...props, scope: "popover" }, slots.default?.())].filter(Boolean)));
export const Tooltip = fc((props, { slots }) => h("column", null, [...(slots.default ? slots.default() : []), overlaySurface({ ...props, scope: "tooltip" }, h("label", { fontSize: 11 }, props.content || ""))].filter(Boolean)));
export const DropdownMenu = fc((props, { slots }) =>
  h("column", null, [
    props.trigger || null,
    overlaySurface({ ...props, scope: "menu" }, h("column", { gap: 4 }, [
      ...(props.items || []).map((it) => h(Button, { variant: "ghost", size: "sm", onClick: () => { it.onSelect?.(); props.onOpenChange?.(false); } }, () => it.label)),
      ...(slots.default ? slots.default() : []),
    ])),
  ].filter(Boolean))
);
export const ContextMenu = DropdownMenu;
export const HoverCard = Popover;
export const Sheet = fc((props, { slots }) => overlaySurface({ ...props, scope: "sheet", modal: true }, h("column", { gap: 8, width: 320 }, slots.default?.())));
export const Drawer = fc((props, { slots }) => overlaySurface({ ...props, scope: "drawer", modal: true }, h("column", { gap: 8, width: 320 }, slots.default?.())));
export const Toast = fc((props) =>
  props.open !== false
    ? h("overlay_scope", { id: props.id, overlayScope: "toast", modal: false, open: true },
        h("row", { gap: 8, padding: 8, radius: scales.radius.md, background: themes.dark.card, borderColor: themes.dark.border, borderWidth: 1 }, [
          h("column", { gap: 2 }, [props.title ? h("label", { fontWeight: "semibold" }, props.title) : null, props.description ? h("label", { fontSize: 12 }, props.description) : null].filter(Boolean)),
          props.action || null,
        ].filter(Boolean)))
    : null
);

export const Collapsible = defineComponent({
  inheritAttrs: false,
  setup(_, { attrs, slots }) {
    const local = ref(false);
    const isOpen = computed(() => attrs.open ?? local.value);
    return () =>
      h("column", { id: attrs.id, gap: 4 }, [
        h(Button, { variant: "ghost", onClick: () => { const n = !isOpen.value; local.value = n; attrs.onOpenChange?.(n); } }, () => attrs.title || "Toggle"),
        isOpen.value ? slots.default?.() : null,
      ].filter(Boolean));
  },
});

export const Accordion = defineComponent({
  inheritAttrs: false,
  setup(_, { attrs }) {
    const openKey = ref(attrs.defaultValue || null);
    return () =>
      h("column", { id: attrs.id, gap: 4 }, (attrs.items || []).map((it) => h(Collapsible, { title: it.title, open: openKey.value === it.value, onOpenChange: (n) => { openKey.value = n ? it.value : null; } }, () => it.content)));
  },
});

export const Tabs = fc((props) => {
  const items = props.items || [];
  const active = props.value ?? items[0]?.value;
  return h("column", { id: props.id, gap: 6 }, [
    h("row", { role: "tablist", gap: 4 }, items.map((it) => h("button", { role: "tab", selected: active === it.value, background: active === it.value ? themes.dark.primary : themes.dark.secondary, onClick: () => props.onValueChange?.(it.value) }, it.label))),
    items.find((it) => it.value === active)?.content || null,
  ].filter(Boolean));
});

export const Select = defineComponent({
  inheritAttrs: false,
  setup(_, { attrs }) {
    const open = ref(false);
    return () => {
      const opts = attrs.options || [];
      const cur = opts.find((o) => o.value === attrs.value)?.label || attrs.placeholder || "Select...";
      return h("column", { id: attrs.id, gap: 2 }, [
        h(Button, { id: attrs.id ? `${attrs.id}-trigger` : undefined, onClick: () => { open.value = !open.value; } }, () => cur),
        open.value
          ? h("overlay_scope", { overlayScope: "menu", anchorRef: attrs.id ? `${attrs.id}-trigger` : undefined, open: true, onDismiss: () => { open.value = false; } },
              h("column", { gap: 2 }, opts.map((o) => h(Button, { variant: "ghost", onClick: () => { attrs.onValueChange?.(o.value); open.value = false; } }, () => o.label))))
          : null,
      ].filter(Boolean));
    };
  },
});

export const Combobox = defineComponent({
  inheritAttrs: false,
  setup(_, { attrs }) {
    const q = ref("");
    return () => {
      const filtered = (attrs.options || []).filter((o) => o.label.toLowerCase().includes(q.value.toLowerCase()));
      return h("column", { id: attrs.id, gap: 4 }, [
        h("input", { value: q.value, placeholder: attrs.placeholder || "Filter...", onInput: (ev) => { q.value = ev.value ?? ev.text ?? ""; } }),
        h(Select, { ...attrs, options: filtered }),
      ]);
    };
  },
});

export const Command = defineComponent({
  inheritAttrs: false,
  setup(_, { attrs }) {
    const s = ref("");
    return () => {
      const items = (attrs.items || []).filter((it) => it.label.toLowerCase().includes(s.value.toLowerCase()));
      return h("column", { id: attrs.id, role: "listbox", gap: 6, borderColor: themes.dark.border, borderWidth: 1, radius: 8, padding: 8 }, [
        h("input", { value: s.value, placeholder: attrs.placeholder || "Type a command...", onInput: (ev) => { s.value = ev.value ?? ev.text ?? ""; } }),
        h("scroll", { maxHeight: 180 }, items.map((it) => h(Button, { variant: "ghost", onClick: () => it.onSelect?.() }, () => it.label))),
      ]);
    };
  },
});

export const Menubar = fc((props) => h("row", { id: props.id, role: "menubar", gap: 6 }, (props.menus || []).map((m) => h(Button, { variant: "ghost", size: "sm", onClick: m.onSelect }, () => m.label))));
export const NavigationMenu = fc((props) => h("row", { id: props.id, role: "navigation", gap: 8 }, (props.items || []).map((it) => h(Button, { variant: "ghost", size: "sm", onClick: () => props.onNavigate?.(it.href) }, () => it.label))));
export const ScrollArea = fc((props, { slots }) => h("scroll", { id: props.id, height: props.height || 240, width: props.width }, slots.default?.()));
export const Sidebar = fc((props, { slots }) => h("column", { id: props.id, width: props.collapsed ? 56 : props.width || 220, background: themes.dark.card, padding: 8, gap: 6 }, slots.default?.()));
export const Carousel = fc((props) => {
  const items = props.items || [];
  const idx = Math.max(0, Math.min(items.length - 1, props.index ?? 0));
  return h("row", { id: props.id, gap: 8, align: "center" }, [
    h(Button, { size: "sm", onClick: () => props.onIndexChange?.(Math.max(0, idx - 1)) }, () => "Prev"),
    h("panel", { flex: 1 }, items[idx] || null),
    h(Button, { size: "sm", onClick: () => props.onIndexChange?.(Math.min(items.length - 1, idx + 1)) }, () => "Next"),
  ]);
});
export const Resizable = fc((props) => h("row", { id: props.id, gap: 4 }, [h("panel", { flex: props.split ?? 1 }, props.left), h("divider"), h("panel", { flex: 1 }, props.right)]));
export const Table = fc((props) => {
  const cols = props.columns || [];
  return h("column", { id: props.id, role: "table", borderColor: themes.dark.border, borderWidth: 1, radius: 6 }, [
    h("row", { background: themes.dark.secondary, padding: 6, gap: 8 }, cols.map((c) => h("label", { fontWeight: "bold", flex: 1 }, c.header))),
    ...(props.rows || []).map((r) => h("row", { padding: 6, gap: 8 }, cols.map((c) => h("label", { flex: 1 }, String(r[c.key] ?? ""))))),
  ]);
});
export const DataTable = fc((props) => {
  const cols = props.columns || [];
  const rows = props.rows || [];
  return h("column", { id: props.id, role: "grid", gap: 4 }, [
    h("row", { background: themes.dark.secondary, padding: 6, gap: 8 }, cols.map((c) => h(Button, { variant: "ghost", size: "sm", onClick: () => props.onSort?.(c.key) }, () => c.header))),
    h("virtual_list", { id: props.id ? `${props.id}-vlist` : undefined, itemCount: rows.length, itemHeight: 28 },
      rows.map((r, i) => h("row", { id: r.id ? String(r.id) : `row-${i}`, padding: 4, gap: 8 }, cols.map((c) => h("label", { flex: 1 }, String(r[c.key] ?? "")))))),
  ]);
});
export const Calendar = fc((props) =>
  h("column", { id: props.id, gap: 4, padding: 8, borderColor: themes.dark.border, borderWidth: 1, radius: 6 }, [
    h("label", { fontWeight: "semibold" }, props.monthLabel || "December 2026"),
    h("row", { gap: 2 }, [1, 2, 3, 4, 5, 6, 7].map((d) => h(Button, { size: "sm", variant: props.selectedDay === d ? "default" : "outline", onClick: () => props.onSelectDay?.(d) }, () => String(d)))),
  ])
);
export const DatePicker = fc((props) => h("column", { id: props.id, gap: 4 }, [h("label", null, props.value ? `Selected Day: ${props.value}` : "Pick a date"), h(Calendar, { selectedDay: props.value, onSelectDay: props.onChange })]));
export const Pagination = fc((props) => {
  const page = props.page ?? 1;
  return h("row", { id: props.id, role: "navigation", gap: 6 }, [
    h(Button, { size: "sm", onClick: () => props.onPageChange?.(Math.max(1, page - 1)) }, () => "Prev"),
    h("label", null, `Page ${page} / ${props.totalPages ?? 1}`),
    h(Button, { size: "sm", onClick: () => props.onPageChange?.(Math.min(props.totalPages ?? 1, page + 1)) }, () => "Next"),
  ]);
});
export const Chart = fc((props) => {
  const cmds = (props.values || [24, 52, 38, 76, 61]).map((v, i) => ({
    kind: "rect", x: 12 + i * 38, y: Math.max(8, 130 - v), w: 26, h: Math.min(122, v),
    color: { r: 0.51, g: 0.616, b: 0.537, a: 1.0 }, radius: 4,
  }));
  return h("custom_paint", { id: props.id, paintCommands: cmds });
});
export const Bubble = fc((props, { slots }) => h("column", { id: props.id, padding: 10, radius: 10, background: themes.dark.card }, slots.default ? slots.default() : h("label", null, props.text || "")));
export const CodeBlock = fc((props, { slots }) => h("column", { id: props.id, padding: 10, radius: 6, background: themes.dark.background, borderColor: themes.dark.border, borderWidth: 1 }, h("label", { fontSize: 12 }, props.code ?? (slots.default ? slots.default() : ""))));
export const Trace = fc((props) => h("column", { id: props.id, gap: 4 }, (props.spans || []).map((sp) => h("row", { gap: 6, padding: 4 }, [h("label", { fontWeight: "semibold" }, sp.name), h("label", { fontSize: 11 }, sp.status)]))));
export const Message = fc((props, { slots }) => h("column", { id: props.id, gap: 4, padding: 8 }, [h("label", { fontSize: 11, fontWeight: "bold" }, props.author || "Agent"), h(Bubble, { text: props.text }, slots.default)]));
export const MessageScroller = fc((props, { slots }) => h("scroll", { id: props.id, height: props.height || 240 }, slots.default?.()));
export const Attachment = fc((props) => h("row", { id: props.id, gap: 6, align: "center" }, [h(Button, { size: "sm", variant: "outline", onClick: () => props.onPick?.() }, () => props.label || "Attach File"), props.fileName ? h("label", { fontSize: 12 }, props.fileName) : null].filter(Boolean)));
