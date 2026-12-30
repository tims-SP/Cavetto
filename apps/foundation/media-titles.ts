// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { compactListTitle } from "./work-list.tsx";

interface MediaTitle {
  search: string;
  row: string;
  detail: string;
}

// Rank collisions in the current library view, independently of search, paging and host order.
export function mediaTitles(items: readonly { id: string; name: string; meta?: string }[]) {
  const names = new Set<string>();
  const duplicateNames = new Set<string>();
  for (const { name } of items) {
    if (names.has(name)) duplicateNames.add(name);
    names.add(name);
  }
  const titles = new Map<string, MediaTitle>();
  const reserved = new Set<string>();
  const collisions = new Set<string>();
  for (const { id, name, meta } of items) {
    const context = duplicateNames.has(name) && meta?.trim();
    const search = context ? context + " · " + name : name;
    const row = compactListTitle(search);
    if (reserved.has(row)) collisions.add(row);
    reserved.add(row);
    titles.set(id, { search, row, detail: search });
  }
  if (!collisions.size) return titles;
  let index = 0;
  for (const id of [...titles.keys()].sort()) {
    const title = titles.get(id);
    if (!title || !collisions.has(title.row)) continue;
    // A literal filename can already use the same numbered label.
    do {
      const prefix = "#" + ++index + " · ";
      title.row = compactListTitle(title.search, prefix);
      title.detail = prefix + title.search;
    } while (reserved.has(title.row));
    reserved.add(title.row);
  }
  return titles;
}
