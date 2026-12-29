/** Bounded full-publication search. Hosts transport passages; the app owns matching. */
export interface BookSearchState {
  id: string;
  revision: string;
  token: number;
  query: string;
  total: number;
  next: number;
  within: number;
  matches: number[];
  tail: string;
  origins: number[];
  complete: boolean;
  error: string;
}

export function searchText(value: string): string {
  return value.normalize("NFC").toLowerCase().replace(/\s+/gu, " ");
}

export function beginBookSearch(id: string, revision: string, token: number, query: string): BookSearchState {
  const key = searchText(query).trim();
  if (!id || !/^[0-9a-f]{64}$/.test(revision) || !Number.isSafeInteger(token) || token < 1 ||
      !key || key.length > 256) throw Error("Enter up to 256 characters to search this book.");
  return {id, revision, token, query:key, total:0, next:0, within:0, matches:[], tail:"", origins:[], complete:false, error:""};
}

export function acceptBookChunk(previous: BookSearchState, value: unknown): BookSearchState | undefined {
  if (!value || typeof value !== "object") return;
  const chunk = value as Record<string, unknown>;
  if (chunk.id !== previous.id || chunk.revision !== previous.revision || chunk.token !== previous.token ||
      chunk.query !== previous.query || previous.complete || previous.error) return;
  if (typeof chunk.error === "string") return {...previous, error:"Search stopped. Check book access and try again.", tail:"", origins:[]};
  if (chunk.offset !== previous.next || chunk.within !== previous.within ||
      !Number.isSafeInteger(chunk.total) || (chunk.total as number) < 1 || (chunk.total as number) > 120000 ||
      !Array.isArray(chunk.passages) || !chunk.passages.length || chunk.passages.length > 16 ||
      (previous.total !== 0 && chunk.total !== previous.total) || JSON.stringify(value).length > 128 * 1024) {
    return {...previous, error:"Search stopped because the passage response was incomplete.", tail:"", origins:[]};
  }
  const matches = new Set(previous.matches);
  const query = previous.query.normalize("NFD");
  let tail = previous.tail;
  let origins = [...previous.origins];
  let position = previous.next;
  let within = previous.within;
  let bytes = 0;
  for (const raw of chunk.passages) {
    const fragment = raw as Record<string, unknown> | null;
    if (!fragment || fragment.position !== position || fragment.offset !== within ||
        typeof fragment.text !== "string" || !fragment.text.length || typeof fragment.end !== "boolean") {
      return {...previous, error:"Search stopped because a passage fragment was missing.", tail:"", origins:[]};
    }
    const size = utf8Size(fragment.text);
    bytes += size;
    if (size > 4096 || bytes > 16 * 1024) {
      return {...previous, error:"Search stopped because a passage fragment exceeded the limit.", tail:"", origins:[]};
    }
    let text = searchText(fragment.text).normalize("NFD");
    const separator = within === 0 && position > 0 && tail && !tail.endsWith(" ") && !text.startsWith(" ") ? " " : "";
    if (tail.endsWith(" ") && text.startsWith(" ")) text = text.slice(1);
    const joined = (tail + separator + text).normalize("NFD");
    const locations = [...origins, ...(separator ? [position] : []), ...Array<number>(text.length).fill(position)];
    for (let at = joined.indexOf(query); at >= 0; at = joined.indexOf(query, at + 1)) {
      const origin = locations[at];
      if (origin !== undefined) matches.add(origin);
    }
    const keep = Math.min(query.length - 1, joined.length);
    tail = keep ? joined.slice(-keep) : "";
    origins = keep ? locations.slice(-keep) : [];
    within += size;
    if (fragment.end) { position++; within = 0; }
  }
  if (chunk.next !== position || chunk.nextWithin !== within || position > (chunk.total as number) ||
      (position === chunk.total && within !== 0)) {
    return {...previous, error:"Search stopped because the read cursor was invalid.", tail:"", origins:[]};
  }
  const complete = position === chunk.total;
  return {...previous, total:chunk.total as number, next:position, within, matches:[...matches].sort((a, b) => a - b),
    tail:complete ? "" : tail, origins:complete ? [] : origins, complete};
}

function utf8Size(value: string): number {
  let size = 0;
  for (const char of value) {
    const point = char.codePointAt(0) ?? 0;
    size += point < 128 ? 1 : point < 2048 ? 2 : point < 65536 ? 3 : 4;
  }
  return size;
}
