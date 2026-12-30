// Spec: docs/product/features/FTR-ECO-003-article-save.md
export const SUBSCRIPTION_LIMIT = 32;

export interface Subscription {
  url: string;
  title: string;
  folder: string;
}
export interface SubscriptionDirectory {
  version: 1;
  entries: readonly Subscription[];
}
export interface SubscriptionPreview {
  token: string;
  entries: readonly Subscription[];
  skipped: number;
}

// The L2 parser owns OPML and URL validation. The application owns the
// proposed directory and never opens or fetches a parsed subscription URL.
export function planSubscriptions(directory: SubscriptionDirectory, preview: SubscriptionPreview) {
  const entries = directory.entries.map(entry => ({ ...entry }));
  const known = new Set(entries.map(entry => entry.url));
  let skipped = preview.skipped;
  const added: Subscription[] = [];
  for (const entry of preview.entries) {
    if (known.has(entry.url) || entries.length >= SUBSCRIPTION_LIMIT) {
      skipped++;
      continue;
    }
    const selected = { ...entry };
    entries.push(selected);
    added.push(selected);
    known.add(entry.url);
  }
  return { catalog: { version: 1 as const, entries }, added, skipped };
}
