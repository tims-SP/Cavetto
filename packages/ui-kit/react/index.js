/**
 * Cavetto UI Kit — React 19 adapter (`U8`) exporting all 66 cataloged components
 * sharing `packages/ui-kit/tokens.js` and Host Contract primitives (`react-reconciler`).
 */
import React, { useState } from "react";
import { resolveButtonRecipe, resolveCardRecipe, themes, scales } from "../tokens.js";

const el = React.createElement;
const themeOf = (p) => themes[p?.theme || "dark"] || themes.dark;

export function Button(props) {
  const r = resolveButtonRecipe({ variant: props.variant, size: props.size, theme: props.theme });
  return el(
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
    props.children ?? props.label ?? "Button"
  );
}

export function ButtonGroup(props) {
  return el("row", { id: props.id, role: "group", gap: 2 }, props.children);
}

export function Badge(props) {
  const t = themeOf(props);
  const bg = props.variant === "destructive" ? t.destructive : props.variant === "secondary" ? t.secondary : t.primary;
  return el(
    "panel",
    { id: props.id, role: "status", background: bg, color: t.primaryForeground, radius: scales.radius.full, padding: 4, fontSize: scales.fontSize.xs },
    el("label", null, props.children ?? props.label)
  );
}

export function Card(props) {
  const r = resolveCardRecipe(props.theme);
  const t = themeOf(props);
  return el(
    "column",
    { id: props.id, role: "region", background: r.background, color: r.color, borderColor: r.borderColor, borderWidth: r.borderWidth, radius: r.radius, padding: r.padding, gap: r.gap },
    props.title ? el("label", { fontSize: scales.fontSize.lg, fontWeight: "semibold" }, props.title) : null,
    props.description ? el("label", { fontSize: scales.fontSize.xs, color: t.mutedForeground }, props.description) : null,
    props.children
  );
}

export function Alert(props) {
  const t = themeOf(props);
  const border = props.variant === "destructive" ? t.destructive : t.border;
  return el(
    "column",
    { id: props.id, role: "alert", borderColor: border, borderWidth: 1, radius: scales.radius.md, padding: scales.spacing[3], background: t.card },
    props.title ? el("label", { fontWeight: "semibold" }, props.title) : null,
    props.children
  );
}

export function AspectRatio(props) {
  const w = props.width || 240;
  return el("panel", { id: props.id, width: w, height: Math.round(w / (props.ratio || 16 / 9)), clip: true }, props.children);
}

export function Avatar(props) {
  const t = themeOf(props);
  const size = props.size || 36;
  return el(
    "panel",
    { id: props.id, width: size, height: size, radius: 9999, background: t.secondary, align: "center", justify: "center" },
    props.src ? el("image", { src: props.src, alt: props.alt || "avatar", fit: "cover" }) : el("label", null, props.fallback || "?")
  );
}

export function Breadcrumb(props) {
  return el(
    "row",
    { id: props.id, role: "navigation", name: "Breadcrumb", gap: 4 },
    (props.items || []).map((it, idx) =>
      el("row", { key: idx, gap: 4 }, idx > 0 ? el("label", null, "/") : null, el("label", null, it.label ?? String(it)))
    )
  );
}

export function Empty(props) {
  return el(
    "column",
    { id: props.id, padding: 16, align: "center", justify: "center", gap: 8 },
    el("label", { fontWeight: "semibold" }, props.title || "Empty"),
    props.description ? el("label", { fontSize: 12 }, props.description) : null,
    props.children
  );
}

export function Item(props) {
  return el("row", { id: props.id, padding: 8, gap: 8, onClick: props.onClick }, props.children ?? el("label", null, props.label || ""));
}

export function Kbd(props) {
  return el("panel", { id: props.id, background: themes.dark.secondary, borderColor: themes.dark.border, borderWidth: 1, radius: 4, padding: 4 }, el("label", { fontSize: 11 }, props.children));
}

export function Marker(props) {
  return el("panel", { id: props.id, width: 8, height: 8, radius: 9999, background: props.color || themes.dark.accent });
}

export function Progress(props) {
  const pct = Math.max(0, Math.min(100, Number(props.value || 0)));
  return el(
    "panel",
    { id: props.id, role: "progressbar", value: pct, width: props.width || 200, height: 8, radius: 4, background: themes.dark.secondary },
    el("panel", { width: `${pct}%`, height: 8, radius: 4, background: themes.dark.primary })
  );
}

export function Separator(props) { return el("divider", { id: props.id, role: "separator" }); }
export function Skeleton(props) { return el("panel", { id: props.id, width: props.width || 120, height: props.height || 16, radius: 4, background: themes.dark.secondary, opacity: 0.6 }); }
export function Spinner(props) { return el("label", { id: props.id, role: "status", busy: true }, props.label || "Loading..."); }
export function Typography(props) {
  const sizes = { h1: 24, h2: 20, h3: 16, p: 14, muted: 12 };
  return el("label", { id: props.id, fontSize: sizes[props.variant || "p"] || 14, fontWeight: props.variant?.startsWith("h") ? "bold" : "normal" }, props.children);
}
export function Direction(props) { return el("panel", { id: props.id, direction: props.dir || "column" }, props.children); }

export function Label(props) { return el("label", { id: props.id, fontSize: scales.fontSize.sm, fontWeight: "medium" }, props.children ?? props.text); }
export function Field(props) {
  return el(
    "column",
    { id: props.id, gap: 4 },
    props.label ? el(Label, null, props.label) : null,
    props.children,
    props.description ? el("label", { fontSize: 11, color: themes.dark.mutedForeground }, props.description) : null,
    props.error ? el("label", { fontSize: 11, color: themes.dark.destructive }, props.error) : null
  );
}

export function Input(props) {
  return el("input", {
    id: props.id, testId: props.testId, role: "textbox", name: props.name || props.placeholder,
    value: props.value ?? "", placeholder: props.placeholder ?? "", disabled: !!props.disabled, readOnly: !!props.readOnly, invalid: !!props.invalid,
    onInput: (ev) => props.onInput?.(ev.value ?? ev.text ?? ""), onChange: (ev) => props.onChange?.(ev.value ?? ev.text ?? ""),
  });
}

export function Textarea(props) {
  return el("textarea", {
    id: props.id, testId: props.testId, role: "textbox", value: props.value ?? "", placeholder: props.placeholder ?? "",
    disabled: !!props.disabled, height: props.height || 80, onInput: (ev) => props.onInput?.(ev.value ?? ev.text ?? ""),
  });
}

export function InputGroup(props) {
  return el(
    "row",
    { id: props.id, gap: 4, borderColor: themes.dark.border, borderWidth: 1, radius: 6, padding: 4 },
    props.prefix ? el("label", null, props.prefix) : null,
    props.children,
    props.suffix ? el("label", null, props.suffix) : null
  );
}

export function Checkbox(props) {
  return el("checkbox", {
    id: props.id, testId: props.testId, role: "checkbox", label: props.label, checked: !!props.checked, disabled: !!props.disabled,
    onChange: (ev) => props.onCheckedChange?.(ev.checked ?? !props.checked), onClick: () => props.onCheckedChange?.(!props.checked),
  });
}

export function Switch(props) {
  return el("switch", {
    id: props.id, testId: props.testId, role: "switch", label: props.label, checked: !!props.checked, disabled: !!props.disabled,
    onChange: (ev) => props.onCheckedChange?.(ev.checked ?? !props.checked), onClick: () => props.onCheckedChange?.(!props.checked),
  });
}

export function RadioGroup(props) {
  return el(
    "column",
    { id: props.id, role: "radiogroup", gap: 4 },
    (props.options || []).map((opt) =>
      el("button", { key: opt.value, id: props.id ? `${props.id}-${opt.value}` : undefined, role: "radio", selected: props.value === opt.value, onClick: () => props.onValueChange?.(opt.value) },
        (props.value === opt.value ? "(o) " : "( ) ") + opt.label)
    )
  );
}

export function Slider(props) {
  const val = Number(props.value ?? 50);
  const step = props.step ?? 5;
  return el("row", { id: props.id, role: "slider", value: val, gap: 6 },
    el("button", { onClick: () => props.onValueChange?.(Math.max(props.min ?? 0, val - step)) }, "-"),
    el("label", null, String(val)),
    el("button", { onClick: () => props.onValueChange?.(Math.min(props.max ?? 100, val + step)) }, "+")
  );
}

export function Toggle(props) {
  return el(Button, { id: props.id, selected: !!props.pressed, variant: props.pressed ? "default" : "outline", onClick: () => props.onPressedChange?.(!props.pressed) }, props.children ?? props.label);
}

export function ToggleGroup(props) {
  return el("row", { id: props.id, role: "group", gap: 4 },
    (props.items || []).map((it) => el(Toggle, { key: it.value, pressed: props.value === it.value, onPressedChange: () => props.onValueChange?.(it.value) }, it.label))
  );
}

export function NativeSelect(props) {
  return el("row", { id: props.id, role: "combobox", gap: 4 },
    (props.options || []).map((opt) => el("button", { key: opt.value, selected: props.value === opt.value, onClick: () => props.onValueChange?.(opt.value) }, opt.label))
  );
}

export function InputOTP(props) {
  return el(Input, { id: props.id, value: props.value, placeholder: props.placeholder || "000000", onInput: (v) => props.onChange?.(String(v).slice(0, props.maxLength || 6)) });
}

export function Questionnaire(props) {
  return el("column", { id: props.id, role: "form", gap: 8 }, props.title ? el("label", { fontWeight: "bold" }, props.title) : null, props.children);
}

function OverlaySurface(props) {
  if (!props.open) return null;
  return el("overlay_scope", { id: props.id, overlayScope: props.scope, modal: !!props.modal, open: true, anchorRef: props.anchorRef, onDismiss: () => props.onOpenChange?.(false) }, props.children);
}

export function Dialog(props) {
  return el("column", { id: props.id ? `${props.id}-root` : undefined },
    props.trigger || null,
    el(OverlaySurface, { id: props.id, scope: "modal", modal: true, open: props.open, onOpenChange: props.onOpenChange },
      el("column", { gap: 8, padding: 8 },
        props.title ? el("label", { fontSize: 16, fontWeight: "bold" }, props.title) : null,
        props.description ? el("label", { fontSize: 12, color: themes.dark.mutedForeground }, props.description) : null,
        props.children
      )
    )
  );
}

export function AlertDialog(props) { return el(Dialog, { ...props, id: props.id || "alert-dialog" }); }
export function Popover(props) {
  return el("column", null, props.trigger || null, el(OverlaySurface, { id: props.id, scope: "popover", anchorRef: props.anchorRef, open: props.open, onOpenChange: props.onOpenChange }, props.children));
}
export function Tooltip(props) {
  return el("column", null, props.children, el(OverlaySurface, { id: props.id, scope: "tooltip", anchorRef: props.anchorRef, open: props.open, onOpenChange: props.onOpenChange }, el("label", { fontSize: 11 }, props.content)));
}
export function DropdownMenu(props) {
  return el("column", null,
    props.trigger || null,
    el(OverlaySurface, { id: props.id, scope: "menu", anchorRef: props.anchorRef, open: props.open, onOpenChange: props.onOpenChange },
      el("column", { gap: 4 },
        (props.items || []).map((it, idx) => el(Button, { key: idx, variant: "ghost", size: "sm", onClick: () => { it.onSelect?.(); props.onOpenChange?.(false); } }, it.label)),
        props.children
      )
    )
  );
}
export const ContextMenu = DropdownMenu;
export const HoverCard = Popover;
export function Sheet(props) { return el(OverlaySurface, { id: props.id, scope: "sheet", modal: true, open: props.open, onOpenChange: props.onOpenChange }, el("column", { gap: 8, width: 320 }, props.children)); }
export function Drawer(props) { return el(OverlaySurface, { id: props.id, scope: "drawer", modal: true, open: props.open, onOpenChange: props.onOpenChange }, el("column", { gap: 8, width: 320 }, props.children)); }
export function Toast(props) {
  if (props.open === false) return null;
  return el("overlay_scope", { id: props.id, overlayScope: "toast", modal: false, open: true },
    el("row", { gap: 8, padding: 8, radius: scales.radius.md, background: themes.dark.card, borderColor: themes.dark.border, borderWidth: 1 },
      el("column", { gap: 2 }, props.title ? el("label", { fontWeight: "semibold" }, props.title) : null, props.description ? el("label", { fontSize: 12 }, props.description) : null),
      props.action || null
    )
  );
}

export function Collapsible(props) {
  const [internalOpen, setInternalOpen] = useState(false);
  const isOpen = props.open ?? internalOpen;
  return el("column", { id: props.id, gap: 4 },
    el(Button, { variant: "ghost", onClick: () => { const n = !isOpen; setInternalOpen(n); props.onOpenChange?.(n); } }, props.title || "Toggle"),
    isOpen ? props.children : null
  );
}

export function Accordion(props) {
  const [openKey, setOpenKey] = useState(props.defaultValue || null);
  return el("column", { id: props.id, gap: 4 },
    (props.items || []).map((it) => el(Collapsible, { key: it.value, title: it.title, open: openKey === it.value, onOpenChange: (n) => setOpenKey(n ? it.value : null) }, it.content))
  );
}

export function Tabs(props) {
  const items = props.items || [];
  const active = props.value ?? items[0]?.value;
  return el("column", { id: props.id, gap: 6 },
    el("row", { role: "tablist", gap: 4 }, items.map((it) => el("button", { key: it.value, role: "tab", selected: active === it.value, background: active === it.value ? themes.dark.primary : themes.dark.secondary, onClick: () => props.onValueChange?.(it.value) }, it.label))),
    items.find((it) => it.value === active)?.content || null
  );
}

export function Select(props) {
  const [open, setOpen] = useState(false);
  const opts = props.options || [];
  const cur = opts.find((o) => o.value === props.value)?.label || props.placeholder || "Select...";
  return el("column", { id: props.id, gap: 2 },
    el(Button, { id: props.id ? `${props.id}-trigger` : undefined, onClick: () => setOpen((o) => !o) }, cur),
    open ? el("overlay_scope", { overlayScope: "menu", anchorRef: props.id ? `${props.id}-trigger` : undefined, open: true, onDismiss: () => setOpen(false) },
      el("column", { gap: 2 }, opts.map((o) => el(Button, { key: o.value, variant: "ghost", onClick: () => { props.onValueChange?.(o.value); setOpen(false); } }, o.label)))) : null
  );
}

export function Combobox(props) {
  const [q, setQ] = useState("");
  const filtered = (props.options || []).filter((o) => o.label.toLowerCase().includes(q.toLowerCase()));
  return el("column", { id: props.id, gap: 4 },
    el("input", { value: q, placeholder: props.placeholder || "Filter...", onInput: (ev) => setQ(ev.value ?? ev.text ?? "") }),
    el(Select, { ...props, options: filtered })
  );
}

export function Command(props) {
  const [s, setS] = useState("");
  const items = (props.items || []).filter((it) => it.label.toLowerCase().includes(s.toLowerCase()));
  return el("column", { id: props.id, role: "listbox", gap: 6, borderColor: themes.dark.border, borderWidth: 1, radius: 8, padding: 8 },
    el("input", { value: s, placeholder: props.placeholder || "Type a command...", onInput: (ev) => setS(ev.value ?? ev.text ?? "") }),
    el("scroll", { maxHeight: 180 }, items.map((it, idx) => el(Button, { key: idx, variant: "ghost", onClick: () => it.onSelect?.() }, it.label)))
  );
}

export function Menubar(props) { return el("row", { id: props.id, role: "menubar", gap: 6 }, (props.menus || []).map((m, i) => el(Button, { key: i, variant: "ghost", size: "sm", onClick: m.onSelect }, m.label))); }
export function NavigationMenu(props) { return el("row", { id: props.id, role: "navigation", gap: 8 }, (props.items || []).map((it, i) => el(Button, { key: i, variant: "ghost", size: "sm", onClick: () => props.onNavigate?.(it.href) }, it.label))); }

export function ScrollArea(props) { return el("scroll", { id: props.id, height: props.height || 240, width: props.width }, props.children); }
export function Sidebar(props) { return el("column", { id: props.id, width: props.collapsed ? 56 : props.width || 220, background: themes.dark.card, padding: 8, gap: 6 }, props.children); }
export function Carousel(props) {
  const items = props.items || [];
  const idx = Math.max(0, Math.min(items.length - 1, props.index ?? 0));
  return el("row", { id: props.id, gap: 8, align: "center" },
    el(Button, { size: "sm", onClick: () => props.onIndexChange?.(Math.max(0, idx - 1)) }, "Prev"),
    el("panel", { flex: 1 }, items[idx] || null),
    el(Button, { size: "sm", onClick: () => props.onIndexChange?.(Math.min(items.length - 1, idx + 1)) }, "Next")
  );
}
export function Resizable(props) { return el("row", { id: props.id, gap: 4 }, el("panel", { flex: props.split ?? 1 }, props.left), el("divider"), el("panel", { flex: 1 }, props.right)); }
export function Table(props) {
  const cols = props.columns || [];
  return el("column", { id: props.id, role: "table", borderColor: themes.dark.border, borderWidth: 1, radius: 6 },
    el("row", { background: themes.dark.secondary, padding: 6, gap: 8 }, cols.map((c, i) => el("label", { key: i, fontWeight: "bold", flex: 1 }, c.header))),
    (props.rows || []).map((r, ri) => el("row", { key: ri, padding: 6, gap: 8 }, cols.map((c, ci) => el("label", { key: ci, flex: 1 }, String(r[c.key] ?? "")))))
  );
}
export function DataTable(props) {
  const cols = props.columns || [];
  const rows = props.rows || [];
  return el("column", { id: props.id, role: "grid", gap: 4 },
    el("row", { background: themes.dark.secondary, padding: 6, gap: 8 }, cols.map((c, i) => el(Button, { key: i, variant: "ghost", size: "sm", onClick: () => props.onSort?.(c.key) }, c.header))),
    el("virtual_list", { id: props.id ? `${props.id}-vlist` : undefined, itemCount: rows.length, itemHeight: 28 },
      rows.map((r, i) => el("row", { key: r.id ?? i, id: r.id ? String(r.id) : `row-${i}`, padding: 4, gap: 8 }, cols.map((c, ci) => el("label", { key: ci, flex: 1 }, String(r[c.key] ?? ""))))))
  );
}
export function Calendar(props) {
  return el("column", { id: props.id, gap: 4, padding: 8, borderColor: themes.dark.border, borderWidth: 1, radius: 6 },
    el("label", { fontWeight: "semibold" }, props.monthLabel || "December 2026"),
    el("row", { gap: 2 }, [1, 2, 3, 4, 5, 6, 7].map((d) => el(Button, { key: d, size: "sm", variant: props.selectedDay === d ? "default" : "outline", onClick: () => props.onSelectDay?.(d) }, String(d))))
  );
}
export function DatePicker(props) { return el("column", { id: props.id, gap: 4 }, el("label", null, props.value ? `Selected Day: ${props.value}` : "Pick a date"), el(Calendar, { selectedDay: props.value, onSelectDay: props.onChange })); }
export function Pagination(props) {
  const page = props.page ?? 1;
  return el("row", { id: props.id, role: "navigation", gap: 6 },
    el(Button, { size: "sm", onClick: () => props.onPageChange?.(Math.max(1, page - 1)) }, "Prev"),
    el("label", null, `Page ${page} / ${props.totalPages ?? 1}`),
    el(Button, { size: "sm", onClick: () => props.onPageChange?.(Math.min(props.totalPages ?? 1, page + 1)) }, "Next")
  );
}
export function Chart(props) {
  const cmds = (props.values || [24, 52, 38, 76, 61]).map((v, i) => ({
    kind: "rect", x: 12 + i * 38, y: Math.max(8, 130 - v), w: 26, h: Math.min(122, v),
    color: { r: 0.51, g: 0.616, b: 0.537, a: 1.0 }, radius: 4,
  }));
  return el("custom_paint", { id: props.id, paintCommands: cmds });
}
export function Bubble(props) { return el("column", { id: props.id, padding: 10, radius: 10, background: themes.dark.card }, props.children ?? el("label", null, props.text || "")); }
export function CodeBlock(props) { return el("column", { id: props.id, padding: 10, radius: 6, background: themes.dark.background, borderColor: themes.dark.border, borderWidth: 1 }, el("label", { fontSize: 12 }, props.code ?? props.children)); }
export function Trace(props) { return el("column", { id: props.id, gap: 4 }, (props.spans || []).map((sp, i) => el("row", { key: i, gap: 6, padding: 4 }, el("label", { fontWeight: "semibold" }, sp.name), el("label", { fontSize: 11 }, sp.status)))); }
export function Message(props) { return el("column", { id: props.id, gap: 4, padding: 8 }, el("label", { fontSize: 11, fontWeight: "bold" }, props.author || "Agent"), el(Bubble, { text: props.text }, props.children)); }
export function MessageScroller(props) { return el("scroll", { id: props.id, height: props.height || 240 }, props.children); }
export function Attachment(props) { return el("row", { id: props.id, gap: 6, align: "center" }, el(Button, { size: "sm", variant: "outline", onClick: () => props.onPick?.() }, props.label || "Attach File"), props.fileName ? el("label", { fontSize: 12 }, props.fileName) : null); }
