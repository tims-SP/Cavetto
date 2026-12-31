// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
// Small message catalog shared by the bundled Foundation applications. UI text
// is registered by the module that owns it, so a translation never crosses an
// application boundary and English stays the key of every message.
import { createSignal } from "solid-js";

export type Locale = "en" | "zh-CN";

const messages: Record<Locale, Record<string, string>> = {
  en: {},
  "zh-CN": {},
};

const [current, setCurrent] = createSignal<Locale>("en");

/** Map a host locale tag to one of the supported message catalogs. */
export function normalizeLocale(value: unknown): Locale | undefined {
  if (typeof value !== "string") return undefined;
  const tag = value.trim().toLowerCase().replace("_", "-");
  if (tag === "zh" || tag.startsWith("zh-")) return "zh-CN";
  if (tag === "en" || tag.startsWith("en-")) return "en";
  return undefined;
}

/** Apply a locale tag from host state or an appearance message. */
export function setLocale(value: unknown): Locale | undefined {
  const next = normalizeLocale(value);
  if (next && next !== current()) setCurrent(next);
  return next;
}

export function locale(): Locale {
  return current();
}

/** Register one module's messages for a locale. */
export function registerMessages(target: Locale, table: Record<string, string>): void {
  Object.assign(messages[target], table);
}

function interpolate(template: string, values?: Record<string, string | number>): string {
  if (!values) return template;
  let out = template;
  for (const [key, value] of Object.entries(values)) {
    out = out.split("{" + key + "}").join(String(value));
  }
  return out;
}

/**
 * Translate an English source message. Missing translations keep the English
 * key, and `{name}` placeholders are replaced from `values`.
 */
export function t(text: string, values?: Record<string, string | number>): string {
  const table = messages[current()];
  const template = table[text] ?? text;
  return interpolate(template, values);
}
