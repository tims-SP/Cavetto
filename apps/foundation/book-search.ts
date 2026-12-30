import { foldSigma } from "./search-key.ts";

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
  pendingMarks: MarkRun[];
  complete: boolean;
  error: string;
}

export function searchText(value: string): string {
  return value.normalize("NFC").toLowerCase().replace(/\s+/gu, " ");
}

export function beginBookSearch(id: string, revision: string, token: number, query: string): BookSearchState {
  const normalized = searchText(query).trim();
  // Supplementary characters occupy two UTF-16 units. Bound allocation
  // before counting the 256 Unicode scalars (at most 1024 UTF-8 bytes).
  const key = normalized.length <= 512 ? [...normalized] : undefined;
  if (!id || !/^[0-9a-f]{64}$/.test(revision) || !Number.isSafeInteger(token) || token < 1 ||
      !key?.length || key.length > 256 || /[\uD800-\uDFFF]/u.test(normalized)) {
    throw Error("Enter up to 256 characters to search this book.");
  }
  return {id, revision, token, query:normalized, total:0, next:0, within:0, matches:[], tail:"", origins:[], pendingMarks:[], complete:false, error:""};
}

// A phrase spanning a fragment boundary can add an earlier passage.
// Keep the sorted prefix and deduplicate only the overlapping suffix.
function mergeMatches(previous: number[], added: Set<number>): number[] {
  if (!added.size) return previous;
  const first = Math.min(...added);
  let end = previous.length;
  while (end > 0) {
    const passage = previous[end - 1];
    if (passage === undefined || passage < first) break;
    added.add(passage);
    end--;
  }
  const prefix = end === previous.length ? previous : previous.slice(0, end);
  return prefix.concat([...added].sort((a, b) => a - b));
}

export function acceptBookChunk(previous: BookSearchState, value: unknown): BookSearchState | undefined {
  if (!value || typeof value !== "object") return;
  const chunk = value as Record<string, unknown>;
  if (chunk.id !== previous.id || chunk.revision !== previous.revision || chunk.token !== previous.token ||
      chunk.query !== previous.query || previous.complete || previous.error) return;
  function stopped(error: string): BookSearchState {
    return {...previous, error, tail:"", origins:[], pendingMarks:[]};
  }
  if (typeof chunk.error === "string") return stopped("Search stopped. Check book access and try again.");
  if (chunk.offset !== previous.next || chunk.within !== previous.within ||
      !Number.isSafeInteger(chunk.total) || (chunk.total as number) < 1 || (chunk.total as number) > 120000 ||
      !Array.isArray(chunk.passages) || !chunk.passages.length || chunk.passages.length > 16 ||
      (previous.total !== 0 && chunk.total !== previous.total) || JSON.stringify(value).length > 128 * 1024) {
    return stopped("Search stopped because the passage response was incomplete.");
  }
  const matches = new Set<number>();
  const query = foldSigma(previous.query.normalize("NFD"));
  let tail = previous.tail;
  let origins = [...previous.origins];
  let position = previous.next;
  let within = previous.within;
  let bytes = 0;
  const pending = [...previous.pendingMarks];
  const width = query.length - 1;

  function scan(text: string) {
    if (!text) return;
    const joined = tail + text;
    for (let at = joined.indexOf(query); at >= 0; at = joined.indexOf(query, at + 1)) {
      // All matches starting in the new text name this same passage.
      if (at >= tail.length) { matches.add(position); break; }
      const origin = origins[at];
      if (origin !== undefined) matches.add(origin);
    }
    tail = width ? joined.slice(-width) : "";
    origins = text.length < width ? origins.slice(text.length - width) : [];
    while (origins.length < tail.length) origins.push(position);
  }

  function deferMarks(text: string, edge: "start" | "end"): string {
    const {runs, rest} = edgeMarks(text, edge);
    // Equal combining classes stay in input order. Record their internal matches
    // now and keep only the two edges needed for matches crossing a class boundary.
    for (const {sample, value} of runs) {
      const at = pending.findIndex(run => !reorders(sample, run.sample));
      const current = pending[at];
      const same = current && !reorders(current.sample, sample) ? current : undefined;
      const joined = (same?.suffix ?? same?.prefix ?? "") + value;
      if (joined.includes(query)) matches.add(position);
      const prefix = same?.suffix ? same.prefix : joined.slice(0, width);
      const run = {sample, prefix, suffix:joined.length > width ? joined.slice(-width) : undefined};
      if (at < 0) pending.push(run);
      else pending.splice(at, same ? 1 : 0, run);
    }
    return rest;
  }

  for (const raw of chunk.passages) {
    const fragment = raw as Record<string, unknown> | null;
    if (!fragment || fragment.position !== position || fragment.offset !== within ||
        typeof fragment.text !== "string" || !fragment.text.length || typeof fragment.end !== "boolean") {
      return stopped("Search stopped because a passage fragment was missing.");
    }
    const size = utf8Size(fragment.text);
    bytes += size;
    if (size > 4096 || bytes > 16 * 1024) {
      return stopped("Search stopped because a passage fragment exceeded the limit.");
    }
    let text = foldSigma(searchText(fragment.text).normalize("NFD"));
    if (within === 0 && position > 0 && tail && !tail.endsWith(" ") && !text.startsWith(" ")) {
      text = " " + text;
    }
    if (!pending.length && tail.endsWith(" ") && text.startsWith(" ")) text = text.slice(1);
    if (pending.length) {
      text = deferMarks(text, "start");
      if (text || fragment.end) {
        for (const run of pending) {
          scan(run.prefix);
          if (run.suffix) {
            // Do not join across the omitted middle of a long run.
            tail = run.suffix;
            origins = Array<number>(tail.length).fill(position);
          }
        }
        pending.length = 0;
      }
    }
    if (!fragment.end && width && /\p{M}$/u.test(text)) text = deferMarks(text, "end");
    scan(text);
    within += size;
    if (fragment.end) { position++; within = 0; }
  }
  if (chunk.next !== position || chunk.nextWithin !== within || position > (chunk.total as number) ||
      (position === chunk.total && within !== 0)) {
    return stopped("Search stopped because the read cursor was invalid.");
  }
  const complete = position === chunk.total;
  return {...previous, total:chunk.total as number, next:position, within, matches:mergeMatches(previous.matches, matches),
    tail:complete ? "" : tail, origins:complete ? [] : origins, pendingMarks:pending, complete};
}

interface MarkRun {
  sample: string;
  prefix: string;
  suffix: string | undefined;
}

// Use the runtime normalizer to compare the canonical order of decomposed scalars.
function reorders(left: string, right: string): boolean {
  const pair = left + right;
  return pair !== pair.normalize("NFD");
}

// The decomposed edge is already sorted. Inspect each distinct mark once,
// preserving the original order within each class even when scanning backwards.
function edgeMarks(text: string, edge: "start" | "end") {
  const trailing = edge === "end";
  const runs: {sample:string; value:string}[] = [];
  const seen = new Set<string>();
  let sample = "";
  let offset = trailing ? text.length : 0;
  let start = offset;
  function finishRun() {
    if (sample) runs.push({sample, value:trailing ? text.slice(offset, start) : text.slice(start, offset)});
    start = offset;
  }
  for (const scalar of trailing ? [...text].reverse() : text) {
    if (scalar !== sample && !seen.has(scalar)) {
      // Only class zero blocks the probes (classes 230 and 220) from swapping.
      if (!reorders("\u0307" + scalar, "\u0323")) break;
      if (sample && (trailing ? reorders(sample, scalar) : reorders(scalar, sample))) finishRun();
      sample = scalar;
      seen.add(scalar);
    }
    offset += trailing ? -scalar.length : scalar.length;
  }
  finishRun();
  return {runs, rest:trailing ? text.slice(0, offset) : text.slice(offset)};
}

function utf8Size(value: string): number {
  let size = 0;
  for (const char of value) {
    const point = char.codePointAt(0) ?? 0;
    size += point < 128 ? 1 : point < 2048 ? 2 : point < 65536 ? 3 : 4;
  }
  return size;
}
