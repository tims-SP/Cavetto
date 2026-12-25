// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
// The application owns collection format and migration. Hosts only transport
// bounded bytes and atomically compare/publish the complete accepted document.
export const BOARD_BYTES = 512 * 1024;
export const BOARD_ENTRIES = 4096;

export interface SourceExcerpt {
  title: string;
  chapter: string;
  passage: number;
  revision: string;
  text: string;
}
export type BoardEntry = {kind:"article"; id:string} | {kind:"excerpt"; id:string; snapshot:SourceExcerpt};
export interface BoardDocument {version:2; entries:BoardEntry[]}
export type BoardChange = {type:"collect"; entry:BoardEntry} | {type:"remove"; key:string};

function object(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}
function fields(value: Record<string, unknown>, names: readonly string[]): boolean {
  return Object.keys(value).length === names.length && names.every(name => Object.hasOwn(value, name));
}
function digest(value: unknown): value is string {
  return typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
}
function text(value: unknown): value is string {
  if (typeof value !== "string") return false;
  // Native JSON and Web must accept the same scalar strings. A lone UTF-16
  // surrogate must never become a different replacement character on transport.
  for (let index = 0; index < value.length; index++) {
    const code = value.charCodeAt(index);
    if (code >= 0xd800 && code <= 0xdbff) {
      const next = value.charCodeAt(++index);
      if (!(next >= 0xdc00 && next <= 0xdfff)) return false;
    } else if (code >= 0xdc00 && code <= 0xdfff) return false;
  }
  return true;
}
export function boardByteLength(value: string): number {
  let size = 0;
  for (const character of value) {
    const point = character.codePointAt(0)!;
    size += point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
  }
  return size;
}
export function sourceExcerpt(value: unknown): SourceExcerpt {
  if (!object(value) || !fields(value, ["title", "chapter", "passage", "revision", "text"]) ||
    !text(value.title) || !text(value.chapter) || !text(value.text) || !digest(value.revision) ||
    !Number.isSafeInteger(value.passage) || (value.passage as number) < 1) throw Error("Invalid excerpt snapshot");
  return {title:value.title, chapter:value.chapter, passage:value.passage as number, revision:value.revision, text:value.text};
}
function entry(value: unknown): BoardEntry {
  if (!object(value) || !digest(value.id)) throw Error("Invalid collection entry");
  if (value.kind === "article" && fields(value, ["kind", "id"])) return {kind:"article", id:value.id};
  if (value.kind === "excerpt" && fields(value, ["kind", "id", "snapshot"])) {
    return {kind:"excerpt", id:value.id, snapshot:sourceExcerpt(value.snapshot)};
  }
  throw Error("Unknown collection entry type");
}
export function boardEntryKey(value: BoardEntry): string {return value.kind + ":" + value.id;}

/** Missing is empty; corrupt, null, future versions and duplicate keys fail closed. */
export function readBoardDocument(input: string | undefined): BoardDocument {
  if (input === undefined) return {version:2, entries:[]};
  if (!text(input) || boardByteLength(input) > BOARD_BYTES) throw Error("Collection exceeds its storage limit");
  const value: unknown = JSON.parse(input);
  let entries: BoardEntry[];
  if (Array.isArray(value)) {
    // The old Reader-only array remains in its exact order. Migration is in
    // memory until a successful CAS writes the entire next v2 document.
    entries = value.map(id => {
      if (!digest(id)) throw Error("Invalid legacy collection");
      return {kind:"article", id};
    });
  } else if (object(value) && fields(value, ["version", "entries"]) && value.version === 2 && Array.isArray(value.entries)) {
    entries = value.entries.map(entry);
  } else throw Error("Unknown or unreadable collection format");
  if (entries.length > BOARD_ENTRIES || new Set(entries.map(boardEntryKey)).size !== entries.length) {
    throw Error("Invalid collection size or duplicate entries");
  }
  return {version:2, entries};
}

export function writeBoardDocument(value: BoardDocument): string {
  // Round-trip through the same strict decoder. Returning fresh objects also
  // prevents a caller from mutating an accepted snapshot after validation.
  const encoded = JSON.stringify(value);
  readBoardDocument(encoded);
  if (boardByteLength(encoded) > BOARD_BYTES) throw Error("Collection exceeds its storage limit");
  return encoded;
}

/** Pure reducer: errors leave the original and the durable legacy bytes intact. */
export function changeBoardDocument(input: string | undefined, change: BoardChange): string {
  const current = readBoardDocument(input);
  let entries: BoardEntry[];
  if (change.type === "collect") {
    const next = entry(change.entry), key = boardEntryKey(next);
    const prior = current.entries.find(value => boardEntryKey(value) === key);
    if (prior && JSON.stringify(prior) !== JSON.stringify(next)) throw Error("A collected snapshot changed identity");
    entries = [next, ...current.entries.filter(value => boardEntryKey(value) !== key)];
  } else if (change.type === "remove") {
    if (!current.entries.some(value => boardEntryKey(value) === change.key)) throw Error("Collection entry changed");
    entries = current.entries.filter(value => boardEntryKey(value) !== change.key);
  } else throw Error("Unknown collection change");
  return writeBoardDocument({version:2, entries});
}
