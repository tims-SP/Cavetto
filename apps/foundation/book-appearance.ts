// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
export type PageTone = "system" | "paper" | "night";
export type Appearance = { version: 1; size: number; tone: PageTone };
export const defaultAppearance: Appearance = { version: 1, size: 18, tone: "system" };

/** Keep unknown formats intact. Older hosts can still resize locally. */
export function savedAppearance(input: unknown): { expected: string | null; settings: Appearance } | undefined {
  if (!input || typeof input !== "object" || !("version" in input) || input.version !== 1 || !("value" in input)) return;
  const expected = input.value;
  if (expected === null) return { expected, settings: defaultAppearance };
  if (typeof expected !== "string" || expected.length > 512) return;
  try {
    const data: unknown = JSON.parse(expected);
    if (!data || typeof data !== "object" || Object.keys(data).length !== 3 ||
        !("version" in data) || data.version !== 1 || !("size" in data) || !("tone" in data)) return;
    const { size, tone } = data;
    if (typeof size !== "number" || !Number.isInteger(size) || size < 14 || size > 28 || size % 2 !== 0 ||
        (tone !== "system" && tone !== "paper" && tone !== "night")) return;
    return { expected, settings: { version: 1, size, tone } };
  } catch {
    return;
  }
}

export const pageTones = {
  system: { label: "System", next: "paper" },
  paper: { label: "Paper", next: "night" },
  night: { label: "Night", next: "system" },
} as const;

export function pageColors(tone: PageTone, theme: { name: string; ink: string }) {
  if (tone === "paper") return { ink: "#392b1c", background: "#f6ecd5", highlight: "#ecd083" };
  if (tone === "night") return { ink: "#e0e6eb", background: "#18212d", highlight: "#52482c" };
  return { ink: theme.ink, background: "transparent", highlight: theme.name === "dark" ? "#594d23" : "#edd596" };
}
