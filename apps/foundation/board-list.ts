// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import {boardByteLength, boardEntryKey} from "./board-document.ts";
import type {BoardDocument, BoardEntry} from "./board-document.ts";
import {searchKey} from "./search-key.ts";

export const BOARD_PAGE_SIZE = 4;
export const BOARD_QUERY_LIMIT = 1024;
const VIEW_BYTES = 64 * 1024;
export interface BoardCursor {generation:string; data:number; view:number}
export interface BoardRow {
  id:string; kind:"article" | "excerpt"; title:string; canRead:boolean; canSave:boolean;
  chapter?:string; passage?:number; metadataTruncated?:boolean;
}
export interface BoardListContext {
  articles:readonly {id:string; title:string}[];
  canSave:boolean;
  readableExcerpts:"all" | readonly string[];
}
export type BoardListIntent = {kind:"refresh"; focus?:string} | {
  kind:"query" | "page" | "select" | "return_previous" | "move" | "move_readable" | "use";
  cursor:BoardCursor; sequence:number; query?:string; revealSelection?:true; delta?:number; id?:string; action?:"save" | "read" | "remove";
};
export interface BoardListProjection {
  cursor:BoardCursor; sequence:number; total:number; matched:number; offset:number; pages:number; query:string;
  selected?:BoardRow; position:number; hasReadable:boolean; items:BoardRow[]; previous?:BoardRow; accepted:boolean; stale:boolean;
}
const natural = (value:unknown):value is number => Number.isSafeInteger(value) && (value as number) >= 0;
const digest = (value:unknown):value is string => typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
const scalar = (value:unknown):value is string => typeof value === "string" && [...value].every(character => {
  const point=character.codePointAt(0);
  return point !== undefined && (point < 0xd800 || point > 0xdfff);
});
function publicId(entry:BoardEntry):string {return entry.kind === "article" ? entry.id : boardEntryKey(entry);}
// Resolve namesakes before filtering or paging. Only collected, readable
// Reader titles participate. Keep the identifier inside the 38-character row.
function articleLabels(articles: BoardListContext["articles"]): Map<string, string> {
  const labels = new Map<string, string>();
  for (const {id, title} of articles) {
    const peers = articles.filter(other => other.title === title && other.id !== id);
    if (!peers.length) continue;
    let length = 16;
    while (length < 24 && peers.some(other => other.id.startsWith(id.slice(0, length)))) length++;
    const prefix = id.slice(0, length);
    // An unusually long common prefix would hide the differing digit in the list.
    const collisions = peers.filter(other => other.id.startsWith(prefix));
    const rank = collisions.filter(other => other.id < id).length + 1;
    labels.set(id, prefix + (collisions.length ? " #" + rank : "") + " · " + title);
  }
  return labels;
}

function fragment(value:string):{text:string; shortened:boolean} {
  let text="";
  let bytes=0;
  for (const character of value) {
    const size=boardByteLength(character);
    if (bytes+size>512) break;
    text+=character;
    bytes+=size;
  }
  return {text,shortened:text.length !== value.length};
}
function context(value:unknown):BoardListContext {
  if (!value || typeof value !== "object") throw new Error("Missing Board display context");
  const input=value as Partial<BoardListContext>;
  if (!Array.isArray(input.articles) || input.articles.length>64 || typeof input.canSave !== "boolean" ||
      !(input.readableExcerpts === "all" || (Array.isArray(input.readableExcerpts) && input.readableExcerpts.length<=4096 && input.readableExcerpts.every(digest)))) {
    throw new Error("Invalid Board display context");
  }
  if (!input.articles.every(item=>item && digest(item.id) && scalar(item.title) && [...item.title].length<=1024) ||
      new Set(input.articles.map(item=>item.id)).size !== input.articles.length) throw new Error("Invalid Reader display references");
  return {articles:input.articles,canSave:input.canSave,readableExcerpts:input.readableExcerpts};
}

/** A Board realm owns its complete bounded index. Hosts stream data; they do
 * not choose result pages, selection, query semantics or removal fallback.
 * Row commands bind both data and view generations. Query edits may supersede
 * earlier query edits in the same data generation without reopening an item.
 */
export class BoardList {
  private generation:string | undefined;
  private signature="";
  private data=0;
  private view=0;
  private sequence=0;
  private selected:string | undefined;
  private previous:string | undefined;
  private ids:string[]=[];
  private query="";
  private offset=0;
  private followSelection = true;

  private advance(key:"data" | "view"):void {
    if(this[key]>=Number.MAX_SAFE_INTEGER)throw new Error("Board view generation exhausted");
    this[key]++;
  }

  references(document:BoardDocument):{articles:string[]} {
    return {articles:document.entries.filter(entry=>entry.kind === "article").map(entry=>entry.id)};
  }

  project(document:BoardDocument, raw:unknown, generation:string):BoardListProjection {
    if (!raw || typeof raw !== "object" || !generation || generation.length>128) throw new Error("Invalid Board view request");
    if (this.generation !== undefined && this.generation !== generation) throw new Error("Board view VM changed");
    this.generation=generation;
    const request=raw as {context?:unknown; intent?:BoardListIntent};
    const display=context(request.context);
    const references=new Set(this.references(document).articles);
    if(display.articles.some(article=>!references.has(article.id)))throw new Error("Uncollected Reader title in Board view");
    const intent=request.intent;
    if (!intent || !["refresh","query","page","select","return_previous","move","move_readable","use"].includes(intent.kind)) throw new Error("Invalid Board view intent");
    const ids=document.entries.map(publicId);
    const signature=JSON.stringify([document,display]);
    let locateSelection = false;
    if (signature !== this.signature) {
      // Keep browsing an explicitly chosen page away from the selection.
      locateSelection = this.followSelection;
      this.signature=signature;
      this.advance("data");
      this.advance("view");
      if (this.selected === undefined || ids.length === 0) {
        this.selected = ids[0];
      } else if (!ids.includes(this.selected)) {
        // Several edits can reach one refresh. An earlier removal shifts the successor's index.
        const oldPosition = this.ids.indexOf(this.selected);
        const remaining = new Set(ids);
        this.selected = this.ids.find((id, index) => index > oldPosition && remaining.has(id))
          ?? this.ids.findLast((id, index) => index < oldPosition && remaining.has(id))
          ?? ids[Math.min(oldPosition, ids.length - 1)];
      }
      if (!ids.includes(this.previous ?? "")) this.previous=undefined;
      this.ids=ids;
    }
    const labels=new Map(display.articles.map(article=>[article.id,article.title]));
    const namesakes = articleLabels(display.articles);
    const readable=display.readableExcerpts === "all" ? undefined : new Set(display.readableExcerpts);
    const rows=document.entries.map(entry=>{
      if (entry.kind === "article") {
        const title=labels.get(entry.id);
        return {id:entry.id,kind:entry.kind,title:namesakes.get(entry.id) ?? title ?? "Article unavailable",canRead:title !== undefined,canSave:title !== undefined && display.canSave};
      }
      const canRead=readable === undefined || readable.has(entry.id);
      const title=fragment(entry.snapshot.title);
      const chapter=fragment(entry.snapshot.chapter);
      return {id:publicId(entry),kind:entry.kind,title:canRead ? title.text : "Excerpt unavailable",canRead,canSave:canRead && display.canSave,
        ...(canRead ? {chapter:chapter.text,passage:entry.snapshot.passage,metadataTruncated:title.shortened || chapter.shortened} : {})};
    });
    const hasReadable = rows.some(row => row.canRead);
    if (!hasReadable) {
      // A withdrawn source must not leave title fragments in the search box.
      if (this.query || !rows.length) locateSelection = true;
      this.query = "";
    }
    const searchTitles=new Map(document.entries.map(entry=>[publicId(entry),entry.kind === "article" ? (labels.get(entry.id) ?? "Article unavailable")
      : (readable === undefined || readable.has(entry.id) ? entry.snapshot.title : "Excerpt unavailable")]));
    const matching=(query:string)=>{
      if (!hasReadable) return [];
      const key=searchKey(query.trim());
      return rows.filter(row=>searchKey(searchTitles.get(row.id) ?? row.title).includes(key));
    };
    const previousOffset = this.offset;
    let stale=false;
    let accepted=true;
    if (intent.kind === "refresh") {
      if (intent.focus !== undefined && ids.includes(intent.focus)) {
        this.selected = intent.focus;
        locateSelection = true;
        this.advance("view");
      }
    } else {
      const token=intent.cursor;
      const ordered=natural(intent.sequence) && intent.sequence>this.sequence;
      const bound=token && token.generation===generation && token.data===this.data &&
        (intent.kind === "query" || token.view===this.view);
      const needsTitles = intent.kind === "query" || intent.kind === "page" || intent.kind === "select" || intent.kind === "return_previous";
      if (!ordered || !bound || (!hasReadable && needsTitles)) {stale=true;accepted=false;}
      else {
        this.sequence=intent.sequence;
        if (intent.kind === "query") {
          if (!scalar(intent.query) || [...intent.query].length>BOARD_QUERY_LIMIT) throw new Error("Board query exceeds its limit");
          // Editing always starts on page one, even when deleting the last
          // character. Only Clear search may reveal the current selection.
          locateSelection = intent.revealSelection === true && intent.query === "" && token.view === this.view;
          this.query=intent.query;
          this.offset=0;
          this.advance("view");
        } else if (intent.kind === "page") {
          if (intent.delta !== -1 && intent.delta !== 1) throw new Error("Invalid Board page movement");
          this.offset=Math.max(0,this.offset+intent.delta*BOARD_PAGE_SIZE);
          this.advance("view");
        } else if (intent.kind === "move" || intent.kind === "move_readable") {
          if (intent.delta !== -1 && intent.delta !== 1) throw new Error("Invalid Board selection movement");
          const from = this.selected;
          const position = Math.max(0, ids.indexOf(from ?? ""));
          if (intent.kind === "move_readable") {
            for (let step=1;step<rows.length;step++) {
              const candidate=rows[(position+intent.delta*step+rows.length)%rows.length];
              if (candidate?.canRead) {this.selected=candidate.id;break;}
            }
          } else this.selected=ids.length ? ids[(position+intent.delta+ids.length)%ids.length] : undefined;
          // A missing or out-of-filter destination must not reset a manual page.
          if (this.selected !== from) locateSelection = true;
          this.advance("view");
        } else if (intent.kind === "return_previous") {
          // Only the last save request may cross pages within the current search.
          const index = matching(this.query).findIndex(row => row.id === this.previous &&
            row.id !== this.selected && row.kind === "article" && row.canRead && row.canSave);
          if (index < 0 || intent.id !== this.previous) {
            stale = true;
            accepted = false;
          } else {
            this.selected = this.previous;
            this.offset = Math.floor(index / BOARD_PAGE_SIZE) * BOARD_PAGE_SIZE;
            this.advance("view");
          }
        } else if (intent.kind === "select") {
          const candidates=matching(this.query);
          if (!candidates.slice(this.offset,this.offset+BOARD_PAGE_SIZE).some(row=>row.id===intent.id)) throw new Error("Board row is no longer on this page");
          this.selected=intent.id;
          this.advance("view");
        } else {
          if ((intent.id !== this.selected && !(intent.action === "read" && intent.id === this.previous)) || !ids.includes(intent.id ?? "") || !["save","read","remove"].includes(intent.action ?? "")) {stale=true;accepted=false;}
          else {
            const row=rows.find(row=>row.id===intent.id);
            if ((intent.action === "save" && !row?.canSave) || (intent.action === "read" && !row?.canRead)) {stale=true;accepted=false;}
            else if (intent.action === "save") this.previous=intent.id;
          }
        }
      }
    }
    const matches=matching(this.query);
    const pages=Math.ceil(matches.length/BOARD_PAGE_SIZE);
    const position = Math.max(0, ids.indexOf(this.selected ?? ""));
    if (locateSelection) {
      const index = matches.findIndex(row => row.id === this.selected);
      if (index >= 0) this.offset = Math.floor(index / BOARD_PAGE_SIZE) * BOARD_PAGE_SIZE;
    }
    // Preserve a manual page privately while disconnected. An explicit
    // selection or a discarded filter takes precedence on reconnect.
    if (hasReadable) this.offset = Math.min(this.offset, Math.max(0, (pages - 1) * BOARD_PAGE_SIZE));
    const offset = hasReadable ? this.offset : 0;
    const selected=rows.find(row=>row.id===this.selected);
    const result:BoardListProjection={cursor:{generation,data:this.data,view:this.view},sequence:this.sequence,total:rows.length,matched:matches.length,
      offset,pages,query:this.query,hasReadable,...(selected ? {selected} : {}),position,
      items:matches.slice(offset,offset+BOARD_PAGE_SIZE),accepted,stale};
    // Only navigation may turn off following. A refreshed title can temporarily
    // disappear from the search, or pass through a manually chosen page.
    const navigated = accepted && intent.kind !== "refresh" && intent.kind !== "use" &&
      (intent.kind !== "page" || this.offset !== previousOffset) &&
      (intent.kind !== "move_readable" || locateSelection);
    if (hasReadable && navigated) {
      this.followSelection = result.items.some(row => row.id === this.selected);
    } else if (locateSelection) this.followSelection = true;
    const previous=matches.find(row=>row.id===this.previous && row.id!==this.selected);
    if (previous) result.previous=previous;
    if (boardByteLength(JSON.stringify(result))>VIEW_BYTES) throw new Error("Board page exceeds its projection limit");
    return result;
  }
}
