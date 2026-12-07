/**
 * Cavetto UI Kit — React 19 adapter (`U8`) exporting all 81 cataloged components
 * sharing `packages/ui-kit/tokens.js` and Host Contract primitives (`react-reconciler`).
 */
import React, { useState, useEffect, useRef, createContext, useContext } from "react";
import { resolveButtonRecipe, resolveCardRecipe, themes, scales, motion } from "../tokens.js";
import { emitMotion, evictMotionElement, registerMotionGroup, registerSharedElement } from "../../../shared/scene.js";

const MotionGroupContext = createContext(null);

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
  const sz = props.size || 36;
  return el(
    "panel",
    { id: props.id, width: sz, height: sz, radius: 9999, clip: true, background: t.secondary, align: "center", justify: "center" },
    props.src ? el("image", { src: props.src, alt: props.alt || "avatar", fit: props.fit || "cover", width: sz, height: sz, radius: 9999 }) : el("label", null, props.fallback || "?")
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
const _mountedPulseNodes = new WeakSet();
export function Skeleton(props) {
  return el("panel", {
    id: props.id,
    width: props.width || 120,
    height: props.height || 16,
    radius: 4,
    background: themes.dark.secondary,
    opacity: 0.55,
    ref: (node) => {
      if (node && props.animated !== false && !_mountedPulseNodes.has(node)) {
        _mountedPulseNodes.add(node);
        queueMicrotask(() => emitMotion(node, {
          trackId: `${props.id || "skeleton"}-shimmer`,
          elementId: props.id || "skeleton",
          channel: "opacity",
          from: 0.35,
          to: 0.9,
          durationMs: 650,
          easing: "ease_in_out",
          repeatCount: props.repeatCount ?? 3,
          autoReverse: true,
        }));
      }
    },
  });
}
export function Spinner(props) {
  const t = themeOf(props);
  return el("row", { id: props.id, role: "status", busy: true, gap: 6, align: "center" },
    el("panel", {
      width: 14, height: 14, radius: 9999, borderColor: t.primary, borderWidth: 2, background: t.secondary,
      ref: (node) => {
        if (node && !_mountedPulseNodes.has(node)) {
          _mountedPulseNodes.add(node);
          queueMicrotask(() => emitMotion(node, {
            trackId: `${props.id || "spinner"}-pulse`,
            elementId: props.id || "spinner",
            channel: "opacity",
            from: 0.35,
            to: 1.0,
            durationMs: 420,
            easing: "ease_in_out",
            repeatCount: props.repeatCount ?? 3,
            autoReverse: true,
          }));
        }
      },
    }),
    el("label", { fontSize: 12, color: t.mutedForeground }, props.label || "Loading...")
  );
}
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
  const min = Number(props.min ?? 0);
  const max = Number(props.max ?? 100);
  const val = Math.max(min, Math.min(max, Number(props.value ?? 50)));
  const pct = Math.max(0, Math.min(100, ((val - min) / Math.max(1, max - min)) * 100));
  const step = props.step ?? 5;
  const t = themeOf(props);
  return el("row", { id: props.id, role: "slider", value: val, gap: 8, align: "center" },
    el("button", { id: props.id ? `${props.id}-dec` : undefined, onClick: () => props.onValueChange?.(Math.max(min, val - step)) }, "-"),
    el("row", { width: 120, height: 14, align: "center", position: "relative" },
      el("panel", { width: 120, height: 6, radius: 9999, background: t.secondary, overflow: "hidden" },
        el("panel", { width: Math.max(4, Math.round(pct * 1.2)), height: 6, radius: 9999, background: t.primary })),
      el("panel", { position: "absolute", left: Math.max(0, Math.min(108, Math.round(pct * 1.08))), top: 1, width: 12, height: 12, radius: 9999, background: t.foreground, borderColor: t.primary, borderWidth: 2 })
    ),
    el("label", null, String(val)),
    el("button", { id: props.id ? `${props.id}-inc` : undefined, onClick: () => props.onValueChange?.(Math.min(max, val + step)) }, "+")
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
    el(Select, { ...props, id: props.id ? `${props.id}-select` : undefined, options: filtered })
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

export function TitleBar(props) {
  const t = themeOf(props);
  return el("row", { id: props.id, role: "banner", height: 40, padding: [6, 12, 6, 12], gap: 10, align: "center", justify: "between", background: t.card, borderColor: t.border, borderWidth: 1, radius: scales.radius.md },
    el("row", { gap: 8, align: "center" },
      props.leading || null,
      el("column", { gap: 1 },
        el("label", { fontSize: 13, fontWeight: "semibold" }, props.title || "Cavetto Window"),
        props.subtitle ? el("label", { fontSize: 11, color: t.mutedForeground }, props.subtitle) : null
      )
    ),
    el("row", { gap: 6, align: "center" },
      props.children,
      props.actions || null,
      (props.showControls || props.onMinimize || props.onMaximize || props.onClose)
        ? el("row", { gap: 4 },
            props.onMinimize ? el("button", { id: props.id ? `${props.id}-min-btn` : undefined, onClick: () => props.onMinimize?.() }, "_") : null,
            props.onMaximize ? el("button", { id: props.id ? `${props.id}-max-btn` : undefined, onClick: () => props.onMaximize?.() }, "[]") : null,
            props.onClose ? el("button", { id: props.id ? `${props.id}-close-btn` : undefined, onClick: () => props.onClose?.() }, "x") : null
          )
        : null
    )
  );
}

export function Toolbar(props) {
  const t = themeOf(props);
  return el("row", { id: props.id, role: "toolbar", direction: props.orientation === "vertical" ? "column" : "row", gap: 6, padding: 6, radius: scales.radius.md, background: t.muted, borderColor: t.border, borderWidth: 1, align: "center" },
    (props.items || []).map((it, idx) => el("button", { key: it.id || idx, id: it.id, selected: !!it.active, disabled: !!it.disabled, onClick: () => !it.disabled && it.onSelect?.(it) }, it.label)),
    props.children
  );
}

export function SplitPane(props) {
  const t = themeOf(props);
  const ratio = Math.max(0.15, Math.min(0.85, Number(props.ratio ?? 0.4)));
  const minW = Number(props.minPaneWidth ?? 140);
  const isVert = props.orientation === "vertical";
  return el("panel", { id: props.id, direction: isVert ? "column" : "row", gap: 6, width: props.width || "100%", minHeight: props.height || 140 },
    el("panel", { id: props.id ? `${props.id}-primary` : undefined, flex: ratio, minWidth: isVert ? undefined : minW, background: t.card, borderColor: t.border, borderWidth: 1, radius: scales.radius.md, padding: 8 }, props.left),
    el("row", { id: props.id ? `${props.id}-splitter` : undefined, role: "separator", direction: isVert ? "row" : "column", gap: 4, align: "center", justify: "center" },
      props.onRatioChange ? el("button", { id: props.id ? `${props.id}-shrink-btn` : undefined, onClick: () => props.onRatioChange?.(Math.max(0.2, Math.round((ratio - 0.1) * 100) / 100)) }, "-") : null,
      el("divider"),
      props.onRatioChange ? el("button", { id: props.id ? `${props.id}-grow-btn` : undefined, onClick: () => props.onRatioChange?.(Math.min(0.8, Math.round((ratio + 0.1) * 100) / 100)) }, "+") : null
    ),
    el("panel", { id: props.id ? `${props.id}-secondary` : undefined, flex: Math.max(0.15, 1 - ratio), minWidth: isVert ? undefined : minW, background: t.card, borderColor: t.border, borderWidth: 1, radius: scales.radius.md, padding: 8 }, props.right)
  );
}

export function StatusBar(props) {
  const t = themeOf(props);
  return el("row", { id: props.id, role: "status", height: 28, padding: [4, 10, 4, 10], gap: 12, align: "center", justify: "between", background: t.muted, borderColor: t.border, borderWidth: 1, radius: scales.radius.sm },
    el("row", { gap: 8, align: "center" }, el("label", { fontSize: 11, color: t.mutedForeground }, props.leftText ?? props.status ?? "Ready"), props.children),
    el("row", { gap: 8, align: "center" },
      (props.items || []).map((it, i) => el("label", { key: i, fontSize: 11, color: t.mutedForeground }, typeof it === "string" ? it : `${it.label}: ${it.value}`)),
      props.rightText ? el("label", { fontSize: 11, color: t.mutedForeground }, props.rightText) : null
    )
  );
}

function flattenTree(items, expandedSet, depth = 0, out = []) {
  for (const item of items || []) {
    const hasKids = Array.isArray(item.children) && item.children.length > 0;
    const isExp = expandedSet.has(item.id);
    out.push({ item, depth, hasKids, isExp });
    if (hasKids && isExp) flattenTree(item.children, expandedSet, depth + 1, out);
  }
  return out;
}

export function TreeView(props) {
  const t = themeOf(props);
  const rows = flattenTree(props.items, new Set(props.expandedIds || []));
  return el("column", { id: props.id, role: "tree", gap: 2, padding: 6, background: t.card, borderColor: t.border, borderWidth: 1, radius: scales.radius.md },
    rows.map(({ item, depth, hasKids, isExp }) =>
      el("row", { key: item.id, id: props.id ? `${props.id}-row-${item.id}` : undefined, padding: [2, 6, 2, 6 + depth * 14], gap: 4, align: "center" },
        hasKids ? el("button", { id: props.id ? `${props.id}-toggle-${item.id}` : undefined, onClick: () => props.onToggle?.(item.id) }, isExp ? "v" : ">") : null,
        el("button", { id: props.id ? `${props.id}-item-${item.id}` : undefined, role: "treeitem", selected: props.selectedId === item.id, onClick: () => props.onSelect?.(item.id) }, item.label)
      )
    )
  );
}

export function SafeArea(props) {
  const t = themeOf(props);
  return el("column", { id: props.id, role: "region", width: props.width, height: props.height, padding: [props.top ?? 12, props.right ?? 12, props.bottom ?? 12, props.left ?? 12], background: props.background ?? t.background, borderColor: t.border, borderWidth: 1, radius: scales.radius.lg, gap: 8 }, props.children);
}

export function TopBar(props) {
  const t = themeOf(props);
  return el("row", { id: props.id, role: "banner", height: 46, padding: [6, 12, 6, 12], gap: 10, align: "center", justify: "between", background: t.card, borderColor: t.border, borderWidth: 1, radius: scales.radius.md },
    el("row", { gap: 8, align: "center" },
      props.canGoBack ? el("button", { id: props.id ? `${props.id}-back` : undefined, onClick: () => props.onBack?.() }, props.backLabel || "Back") : null,
      el("column", { gap: 1 },
        el("label", { fontSize: 14, fontWeight: "semibold" }, props.title || "Screen"),
        props.subtitle ? el("label", { fontSize: 11, color: t.mutedForeground }, props.subtitle) : null
      )
    ),
    el("row", { gap: 6, align: "center" }, props.rightAction || null, props.children)
  );
}

export function BottomTabBar(props) {
  const t = themeOf(props);
  return el("row", { id: props.id, role: "tablist", height: 48, padding: [4, 8, 4, 8], gap: 6, align: "center", justify: "around", background: t.card, borderColor: t.border, borderWidth: 1, radius: scales.radius.md },
    (props.items || []).map((it) =>
      el("button", { key: it.id, id: props.id ? `${props.id}-${it.id}` : undefined, role: "tab", selected: props.activeId === it.id, flex: 1, background: props.activeId === it.id ? t.primary : t.secondary, color: props.activeId === it.id ? t.primaryForeground : t.secondaryForeground, onClick: () => props.onChange?.(it.id) }, it.badge != null ? `${it.label} (${it.badge})` : it.label)
    )
  );
}

export function ActionSheet(props) {
  const t = themeOf(props);
  return el("column", { id: props.id ? `${props.id}-root` : undefined },
    props.open ? el("overlay_scope", { id: props.id, overlayScope: "sheet", modal: true, open: true, dismissOnEscape: true, dismissOnOutside: true, onDismiss: () => props.onOpenChange?.(false) },
      el("column", { gap: 8, padding: 12, minWidth: 280 },
        props.title ? el("label", { fontSize: 15, fontWeight: "semibold" }, props.title) : null,
        props.description ? el("label", { fontSize: 12, color: t.mutedForeground }, props.description) : null,
        el("column", { gap: 6 }, (props.actions || []).map((act, idx) =>
          el("button", { key: act.id || idx, id: act.id || (props.id ? `${props.id}-action-${idx}` : undefined), background: act.variant === "destructive" ? t.destructive : t.secondary, color: act.variant === "destructive" ? t.destructiveForeground : t.secondaryForeground, onClick: () => { act.onSelect?.(); if (act.closeOnSelect !== false) props.onOpenChange?.(false); } }, act.label)
        )),
        el("button", { id: props.id ? `${props.id}-cancel` : undefined, onClick: () => props.onOpenChange?.(false) }, props.cancelLabel || "Cancel")
      )
    ) : null
  );
}

export function BottomSheet(props) {
  const t = themeOf(props);
  return el("column", { id: props.id ? `${props.id}-root` : undefined },
    props.open ? el("overlay_scope", { id: props.id, overlayScope: "sheet", modal: true, open: true, dismissOnEscape: true, dismissOnOutside: true, onDismiss: () => props.onOpenChange?.(false) },
      el("column", { gap: 8, padding: 12, minWidth: 320, minHeight: props.snapHeight || 200 },
        el("row", { justify: "center" }, el("panel", { width: 40, height: 4, radius: 9999, background: t.border })),
        el("row", { justify: "between", align: "center" },
          el("label", { fontSize: 15, fontWeight: "semibold" }, props.title || "Sheet"),
          el("button", { id: props.id ? `${props.id}-close` : undefined, onClick: () => props.onOpenChange?.(false) }, "Close")
        ),
        props.description ? el("label", { fontSize: 12, color: t.mutedForeground }, props.description) : null,
        props.children
      )
    ) : null
  );
}

export function MotionGroup(props) {
  const groupId = props.groupId || props.id || "motion-group";
  useEffect(() => {
    registerMotionGroup({
      groupId,
      kind: props.mode === "sequence"
        ? { kind: "sequence" }
        : props.staggerMs
          ? { kind: "stagger", delay_ms: Number(props.staggerMs) }
          : { kind: "parallel" },
      trackIds: props.trackIds || [],
    });
  }, [groupId]);
  return el(MotionGroupContext.Provider, { value: groupId },
    el("panel", {
      id: props.id,
      motionGroup: groupId,
      width: props.width, height: props.height, padding: props.padding, gap: props.gap, direction: props.direction,
    }, props.children)
  );
}

export function SharedElement(props) {
  const nodeRef = useRef(null);
  const groupId = useContext(MotionGroupContext);
  const elId = props.id || `shared-${props.sharedId || "item"}`;
  useEffect(() => {
    const node = nodeRef.current;
    if (!node) return;
    registerSharedElement(node, {
      sharedId: props.sharedId,
      elementId: elId,
      proxyKind: props.proxyKind || "live_proxy",
      spring: props.spring || motion.spring.smooth,
    });
    return () => evictMotionElement(node, elId, "SharedElement unmounted");
  }, [props.sharedId, elId]);
  return el("panel", {
    id: elId, ref: nodeRef, sharedId: props.sharedId, motionGroup: groupId,
    width: props.width, height: props.height, padding: props.padding, background: props.background,
    gradient: props.gradient, boxShadow: props.boxShadow, borderColor: props.borderColor,
    borderWidth: props.borderWidth, radius: props.radius, gap: props.gap,
    position: props.position, top: props.top, left: props.left,
  }, props.children);
}

export function Animated(props) {
  const nodeRef = useRef(null);
  const lastVal = useRef(props.from ?? 0);
  const groupId = useContext(MotionGroupContext);
  const prop = props.channel || props.prop || "opacity";
  const target = props.value ?? props.to ?? 1;
  useEffect(() => {
    if (!nodeRef.current) return;
    emitMotion(nodeRef.current, {
      trackId: props.trackId || `${props.id || "animated"}-${prop}`,
      elementId: props.id,
      channel: prop,
      from: props.from ?? lastVal.current,
      to: target,
      durationMs: props.duration ?? motion.duration.compact,
      easing: props.easing,
      spring: props.spring ?? (props.easing ? null : motion.spring.snappy),
      keyframes: props.keyframes,
      interruption: props.interruption ?? "retarget_preserve_velocity",
      composition: props.composition ?? "replace",
      priority: props.priority ?? 0,
      delayMs: props.delayMs ?? 0,
      repeatCount: props.repeatCount,
      autoReverse: props.autoReverse,
      declaredFallback: props.declaredFallback,
      groupId: props.groupId ?? groupId,
      actionOp: props.action,
    });
    lastVal.current = target;
  }, [prop, target, props.duration, props.easing, props.action, props.spring]);
  return el("panel", {
    id: props.id, ref: nodeRef, motionGroup: groupId,
    width: props.width, height: props.height, padding: props.padding, background: props.background,
    gradient: props.gradient, boxShadow: props.boxShadow, borderColor: props.borderColor,
    borderWidth: props.borderWidth, radius: props.radius, gap: props.gap,
    position: props.position, top: props.top, left: props.left,
  }, props.children);
}

export function Transition(props) {
  const nodeRef = useRef(null);
  const groupId = useContext(MotionGroupContext);
  const show = props.show !== false;
  useEffect(() => {
    if (show && nodeRef.current) {
      emitMotion(nodeRef.current, {
        trackId: `${props.id || "transition"}-enter-opacity`,
        elementId: props.id,
        channel: "opacity",
        from: 0,
        to: 1,
        durationMs: props.enterDuration ?? motion.duration.compact,
        easing: props.easing || "ease_out",
        spring: props.spring,
        groupId: props.groupId ?? groupId,
      });
    }
  }, [show]);
  if (!show) return null;
  return el("panel", {
    id: props.id, ref: nodeRef, motionGroup: groupId,
    padding: props.padding, gap: props.gap,
  }, props.children);
}

export function AnimatedPresence(props) {
  return el(Transition, { id: props.id, show: props.present !== false, enterDuration: props.enterDuration ?? motion.duration.compact, easing: props.easing, spring: props.spring ?? motion.spring.snappy, padding: props.padding, gap: props.gap }, props.children);
}
