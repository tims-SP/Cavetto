// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import {BOARD_BYTES, boardByteLength, changeBoardDocument, readBoardDocument, writeBoardDocument} from "./board-document.ts";
import {exportSourceExcerpt} from "./source-excerpt.ts";
import type {BoardList} from "./board-list.ts";
import type {BoardChange} from "./board-document.ts";

const CHUNK_BYTES = 16 * 1024;
const DEADLINE_MS = 5000;
interface Binding {generation:string; transaction:number; now:number}
interface Session {
  transaction:number;
  deadline:number;
  clock:number;
  snapshot:string;
  phase:"document" | "ready" | "change" | "view" | "output";
  input:string;
  received:number;
  size:number;
  original:string | undefined;
  output:string;
  sent:number;
}
function object(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}
function natural(value: unknown): value is number {return Number.isSafeInteger(value) && (value as number) >= 0;}
function binding(value: Record<string, unknown>): Binding {
  if (typeof value.generation !== "string" || !value.generation || value.generation.length > 128 ||
    !natural(value.transaction) || value.transaction === 0 || !natural(value.now) || value.now > Number.MAX_SAFE_INTEGER - DEADLINE_MS) throw Error("Invalid collection transaction binding");
  return {generation:value.generation, transaction:value.transaction, now:value.now};
}
function scalarText(value: unknown): value is string {
  if (typeof value !== "string") return false;
  for (const character of value) {
    const point = character.codePointAt(0)!;
    if (point >= 0xd800 && point <= 0xdfff) return false;
  }
  return true;
}

/** Private app-message bridge. One realm binds one VM generation, and only one
 * complete, ordered transaction can produce bytes. The host still must CAS
 * the original snapshot immediately before publishing; a successful message
 * alone is never a durable write receipt. A new realm starts unbound.
 */
export class BoardDocumentTransport {
  private generation: string | undefined;
  private lastTransaction = 0;
  private session: Session | undefined;

  constructor(private readonly view?: BoardList) {}

  receive(value: unknown): unknown {
    try {return this.accept(value);} catch (error) {
      this.session = undefined;
      throw error;
    }
  }
  private accept(value: unknown): unknown {
    if (!object(value)) throw Error("Invalid collection transaction");
    const token = binding(value);
    if (value.op === "begin") {
      if (this.generation !== undefined && this.generation !== token.generation) throw Error("Collection VM generation changed");
      if (token.transaction <= this.lastTransaction) throw Error("Replayed collection transaction");
      // Superseding a transaction aborts its uncommitted output.
      this.generation = token.generation;
      this.lastTransaction = token.transaction;
      if (!natural(value.bytes) || value.bytes > BOARD_BYTES ||
        (value.snapshot !== "missing" && (typeof value.snapshot !== "string" || !/^[0-9a-f]{64}$/.test(value.snapshot))) ||
        (value.snapshot === "missing" && value.bytes !== 0)) throw Error("Invalid collection snapshot descriptor");
      this.session = {transaction:token.transaction, deadline:token.now + DEADLINE_MS, clock:token.now,
        snapshot:value.snapshot, phase:"document", input:"", received:0, size:value.bytes,
        original:undefined, output:"", sent:0};
      return {accepted:true};
    }
    const current = this.session;
    if (!current || this.generation !== token.generation || current.transaction !== token.transaction ||
      token.now < current.clock || token.now > current.deadline) throw Error("Collection transaction expired or changed");
    current.clock = token.now;
    if (value.op === "abort") {this.session = undefined; return {aborted:true};}
    if (value.op === "chunk") {
      if ((current.phase !== "document" && current.phase !== "change" && current.phase !== "view") || value.offset !== current.received ||
        !scalarText(value.text)) throw Error("Out-of-order collection chunk");
      const bytes = boardByteLength(value.text);
      if (!bytes || bytes > CHUNK_BYTES || current.received + bytes > current.size) throw Error("Invalid collection chunk size");
      current.input += value.text;
      current.received += bytes;
      return {next:current.received};
    }
    if (value.op === "finish") {
      if ((current.phase !== "document" && current.phase !== "change" && current.phase !== "view") || current.received !== current.size) {
        throw Error("Incomplete collection transaction");
      }
      if (current.phase === "document") {
        current.original = current.snapshot === "missing" ? undefined : current.input;
        const document = readBoardDocument(current.original);
        current.phase = "ready";
        current.input = "";
        return {ready:true, entries:document.entries.length};
      }
      if (current.phase === "view") {
        if (!this.view) throw new Error("Board view is unavailable in this realm");
        current.output=JSON.stringify(this.view.project(readBoardDocument(current.original),JSON.parse(current.input),token.generation));
      } else {
        const change = JSON.parse(current.input) as BoardChange;
        current.output = changeBoardDocument(current.original, change);
      }
      current.input = "";
      current.phase = "output";
      return {bytes:boardByteLength(current.output), snapshot:current.snapshot};
    }
    if (value.op === "render_excerpt") {
      if (current.phase !== "ready" || typeof value.key !== "string") throw Error("Excerpt snapshot is not ready");
      const entry = readBoardDocument(current.original).entries.find(entry => entry.kind + ":" + entry.id === value.key);
      if (entry?.kind !== "excerpt") throw Error("Excerpt snapshot changed");
      current.output = exportSourceExcerpt(entry.snapshot);
      if (boardByteLength(current.output) > BOARD_BYTES) throw Error("Excerpt export exceeds its transport limit");
      current.phase = "output";
      return {bytes:boardByteLength(current.output), snapshot:current.snapshot};
    }
    if (value.op === "references") {
      if (current.phase !== "ready" || !this.view) throw new Error("Board reference view is unavailable");
      current.output=JSON.stringify(this.view.references(readBoardDocument(current.original)));
      current.phase="output";
      return {bytes:boardByteLength(current.output),snapshot:current.snapshot};
    }
    if (value.op === "read") {
      if (current.phase !== "ready") throw Error("Collection snapshot is not ready");
      current.output = writeBoardDocument(readBoardDocument(current.original));
      current.phase = "output";
      return {bytes:boardByteLength(current.output), snapshot:current.snapshot};
    }
    if (value.op === "change" || value.op === "view") {
      if (current.phase !== "ready" || !natural(value.bytes) || value.bytes === 0 || value.bytes > BOARD_BYTES) {
        throw Error("Invalid collection change descriptor");
      }
      if (value.op === "view" && !this.view) throw new Error("Board view is unavailable in this realm");
      current.phase = value.op;
      current.input = "";
      current.received = 0;
      current.size = value.bytes;
      return {accepted:true};
    }
    if (value.op === "pull") {
      if (current.phase !== "output" || value.offset !== current.sent) throw Error("Out-of-order collection output");
      let text = "", size = 0;
      // sent is a byte cursor; consume the output by scalar characters rather
      // than slicing at a UTF-8 byte or UTF-16 surrogate boundary.
      for (const character of current.output) {
        const bytes = boardByteLength(character);
        if (size + bytes > CHUNK_BYTES) break;
        text += character;
        size += bytes;
      }
      current.output = current.output.slice(text.length);
      current.sent += size;
      return {text, next:current.sent, done:current.output.length === 0, snapshot:current.snapshot};
    }
    if (value.op === "complete") {
      if (current.phase !== "output" || current.output !== "") throw Error("Collection output is incomplete");
      this.session = undefined;
      return {complete:true};
    }
    throw Error("Invalid collection transaction phase");
  }
}
