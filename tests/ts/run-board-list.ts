// Spec: docs/product/features/FTR-ECO-003-article-save.md. Synthetic model/transport coverage, not GUI evidence.
import assert from "node:assert/strict";
import { checkBoardLabels } from "./board-list-labels.js";
import {BoardList,BOARD_PAGE_SIZE} from "../../apps/foundation/board-list.ts";
import type {BoardListIntent} from "../../apps/foundation/board-list.ts";
import {boardByteLength,changeBoardDocument,readBoardDocument,writeBoardDocument} from "../../apps/foundation/board-document.ts";
import type {BoardDocument} from "../../apps/foundation/board-document.ts";
const id=(index:number)=>index.toString(16).padStart(64,"0");
const document:BoardDocument={version:2,entries:Array.from({length:4096},(_,index)=>({kind:"article",id:id(index)}))};
const context={articles:Array.from({length:64},(_,index)=>({id:id(index),title:"😀".repeat(1024)})),canSave:true,readableExcerpts:"all" as const};
const raw=writeBoardDocument(document);
assert.ok(boardByteLength(raw)<=512*1024);
const oldMetadata=document.entries.map(entry=>({id:entry.id,title:context.articles.find(article=>article.id===entry.id)?.title ?? "Article unavailable",canRead:true}));
assert.ok(boardByteLength(JSON.stringify({items:oldMetadata}))>120*1024,"fixture must exceed the previous all-at-once metadata gate");
const model=new BoardList();
const project=(doc:BoardDocument,intent:unknown,display=context)=>model.project(doc,{context:{...display,articles:display.articles.filter(article=>doc.entries.some(entry=>entry.kind === "article" && entry.id===article.id))},intent},"vm-1");
let view=project(readBoardDocument(raw),{kind:"refresh"});
assert.equal(view.total,4096);assert.equal(view.items.length,BOARD_PAGE_SIZE);assert.equal(view.selected?.id,id(0));
assert.ok(boardByteLength(JSON.stringify(view))<64*1024);const original=structuredClone(document);
assert.equal(new Set(view.items.map(row => row.title.slice(0, 37))).size, BOARD_PAGE_SIZE,
  "even a 63-digit shared prefix must not collapse compact result labels");
const initial=view.cursor;
view=project(document,{kind:"page",cursor:view.cursor,sequence:1,delta:1});assert.equal(view.offset,4);assert.equal(view.selected?.id,id(0),"paging does not open another entry");
view=project(document,{kind:"select",cursor:initial,sequence:2,id:id(1)});assert.equal(view.stale,true);assert.equal(view.selected?.id,id(0),"old row cannot act after page change");
view=project(document,{kind:"select",cursor:view.cursor,sequence:3,id:id(5)});assert.equal(view.selected?.id,id(5));
const removed={version:2 as const,entries:document.entries.filter(entry=>entry.id!==id(5))};
const old=view.cursor;view=project(removed,{kind:"refresh"});assert.equal(view.selected?.id,id(6),"removal selects the nearest surviving next ID");
view=project(removed,{kind:"use",cursor:old,sequence:4,id:id(5),action:"remove"});assert.equal(view.accepted,false);assert.equal(view.selected?.id,id(6));
const token=view.cursor;
view=project(removed,{kind:"query",cursor:token,sequence:5,query:"unavailable"});assert.ok(view.matched>4000);assert.equal(view.selected?.id,id(6));
view=project(removed,{kind:"query",cursor:token,sequence:6,query:"😀"});assert.equal(view.matched,63,"latest query edit in one data generation supersedes earlier typing");
// A disconnected collection has no searchable titles. Forget the query
// while keeping the selection, including when it lies beyond page one.
const pending = view.cursor;
view = project(removed, {kind:"refresh"}, {...context, articles:[]});
assert.equal(view.hasReadable, false);
assert.equal(view.query, "");
assert.equal(view.selected?.id, id(6));
assert.equal(view.selected?.canRead, false);
assert.equal(view.selected?.title, "Article unavailable");
assert.equal(view.matched, 0);
assert.equal(view.pages, 0);
assert.equal(view.offset, 0);
assert.deepEqual(view.items, []);
assert.equal(view.total, removed.entries.length, "unreadable references stay in the collection");
const unavailablePage = project(removed, {kind:"page", cursor:view.cursor, sequence:7, delta:1}, {...context, articles:[]});
assert.equal(unavailablePage.accepted, false);
assert.deepEqual(unavailablePage.items, []);
view = project(removed, {kind:"query", cursor:pending, sequence:7, query:"😀"}, {...context, articles:[]});
assert.ok(view.stale);
view = project(removed, {kind:"refresh"});
assert.equal(view.query, "");
assert.equal(view.selected?.id, id(6));
assert.ok(view.items.some(row => row.id === id(6)), "reconnected titles include the active selection");
assert.throws(()=>project(removed,{kind:"refresh"},{...context,articles:[{id:id(0),title:"\ud800"}]}));
assert.throws(()=>model.project(document,{context,intent:{kind:"refresh"}},"vm-2"));
assert.deepEqual(document,original,"view operations never mutate durable documents");

// Returning to the last save request is distinct from clicking a visible row.
{
  const saved = new BoardList();
  const articles = Array.from({length: 12}, (_, index) => ({
    id: id(index), title: index % 2 ? "Memo" : "Report",
  }));
  let doc: BoardDocument = {version: 2, entries: articles.map(({id}) => ({kind: "article", id}))};
  const display = {...context, articles};
  const show = (intent: BoardListIntent) => saved.project(doc, {context: display, intent}, "saved");
  let result = show({kind: "refresh", focus: id(10)});
  assert.equal(result.offset, 8, "an explicit focus locates the selected page");
  assert.deepEqual(result.items.map(row => row.id), [8, 9, 10, 11].map(id));
  let sequence = 0;
  function decline(target = id(10), cursor = result.cursor, order = ++sequence) {
    const before = result;
    result = show({kind: "return_previous", id: target, cursor, sequence: order});
    assert.equal(result.accepted, false);
    assert.equal(result.stale, true);
    assert.deepEqual(result.cursor, before.cursor);
    assert.equal(result.selected?.id, before.selected?.id);
    assert.equal(result.offset, before.offset);
  }
  result = show({kind: "use", action: "save", id: id(10), cursor: result.cursor, sequence: ++sequence});
  const oldCursor = result.cursor;
  result = show({kind: "query", query: "Report", cursor: result.cursor, sequence: ++sequence});
  result = show({kind: "select", id: id(0), cursor: result.cursor, sequence: ++sequence});
  assert.throws(() => show({kind: "select", id: id(10), cursor: result.cursor, sequence: ++sequence}), /no longer on this page/);
  decline(id(8));
  const beforeStale = result.sequence;
  decline(id(10), oldCursor);
  assert.equal(result.sequence, beforeStale, "an expired cursor cannot consume a new sequence");
  decline(id(10), result.cursor, result.sequence);
  result = show({kind: "query", query: "Memo", cursor: result.cursor, sequence: ++sequence});
  assert.equal(result.previous, undefined);
  decline();
  result = show({kind: "query", query: "Report", cursor: result.cursor, sequence: ++sequence});
  display.canSave = false;
  result = show({kind: "refresh"});
  decline();
  display.canSave = true;
  result = show({kind: "refresh"});
  result = show({kind: "query", query: "", cursor: result.cursor, sequence: ++sequence});
  display.articles = articles.filter(article => article.id !== id(10));
  result = show({kind: "refresh"});
  decline();
  display.articles = articles;
  result = show({kind: "refresh"});
  result = show({kind: "query", query: "Report", cursor: result.cursor, sequence: ++sequence});
  result = show({kind: "return_previous", id: id(10), cursor: result.cursor, sequence: ++sequence});
  assert.equal(result.accepted, true);
  assert.equal(result.query, "Report");
  assert.equal(result.offset, 4, "locate in filtered matches, not the unfiltered collection");
  assert.deepEqual(result.items.map(row => row.id), [id(8), id(10)]);
  assert.equal(result.selected?.id, id(10));
  decline();
  result = show({kind: "select", id: id(8), cursor: result.cursor, sequence: ++sequence});
  result = show({kind: "use", action: "save", id: id(8), cursor: result.cursor, sequence: ++sequence});
  result = show({kind: "select", id: id(10), cursor: result.cursor, sequence: ++sequence});
  result = show({kind: "page", delta: -1, cursor: result.cursor, sequence: ++sequence});
  result = show({kind: "select", id: id(0), cursor: result.cursor, sequence: ++sequence});
  assert.equal(result.previous?.id, id(8));
  decline(id(10));
  const complete = doc;
  doc = {version: 2, entries: doc.entries.filter(entry => entry.id !== id(8))};
  display.articles = articles.filter(article => article.id !== id(8));
  result = show({kind: "refresh"});
  decline(id(8));
  doc = complete;
  display.articles = articles;
  result = show({kind: "refresh"});
  decline(id(8));
}

// An external reorder can temporarily bring the selection onto a manual page.
{
  const browse = new BoardList();
  let doc: BoardDocument = {version: 2, entries: document.entries.slice(0, 12)};
  const show = (intent: BoardListIntent, readable = true) => {
    const articles = readable ? doc.entries.map(entry => ({id: entry.id, title: entry.id})) : [];
    return browse.project(doc, {context: {...context, articles}, intent}, "browse");
  };
  let page = show({kind: "refresh", focus: id(3)});
  page = show({kind: "page", cursor: page.cursor, sequence: 1, delta: 1});
  const before = page.cursor;
  assert.equal(page.offset, 4);
  doc = readBoardDocument(changeBoardDocument(writeBoardDocument(doc), {type: "collect", entry: {kind: "article", id: id(8)}}));
  page = show({kind: "refresh"});
  assert.equal(page.items[0]?.id, id(3));
  assert.equal(show({kind: "select", id: id(4), cursor: before, sequence: 2}).stale, true);
  assert.equal(show({kind: "use", id: id(3), action: "read", cursor: page.cursor, sequence: 3}).accepted, true);
  assert.deepEqual(show({kind: "refresh"}, false).items, []);
  assert.equal(show({kind: "refresh"}).items[0]?.id, id(3));
  doc = readBoardDocument(changeBoardDocument(writeBoardDocument(doc), {type: "remove", key: "article:" + id(0)}));
  page = show({kind: "refresh"});
  assert.equal(page.selected?.id, id(3));
  assert.equal(page.offset, 4, "seeing the selection during a refresh does not cancel manual paging");
  assert.deepEqual(page.items.map(row => row.id), [4, 5, 6, 7].map(id));
  page = show({kind: "select", cursor: page.cursor, sequence: 4, id: id(4)});
  assert.equal(page.accepted, true);
  doc = readBoardDocument(changeBoardDocument(writeBoardDocument(doc), {type: "remove", key: "article:" + id(1)}));
  page = show({kind: "refresh"});
  assert.equal(page.offset, 0, "explicit selection resumes following the article");
  assert.equal(page.items[3]?.id, id(4));
}

// A second writer can remove an earlier row before Board publishes its own removal.
{
  const filtered = new BoardList();
  const articles = Array.from({length: 11}, (_, index) => ({
    id: id(index), title: (index < 10 && index % 2 === 0 ? "Report " : "Note ") + index,
  }));
  let doc: BoardDocument = {version: 2, entries: articles.map(({id}) => ({kind: "article", id}))};
  function show(intent: BoardListIntent) {
    const visible = articles.filter(item => doc.entries.some(entry => entry.id === item.id));
    return filtered.project(doc, {context: {...context, articles: visible}, intent}, "filtered");
  }
  let result = show({kind: "refresh"});
  result = show({kind: "query", cursor: result.cursor, sequence: 1, query: "Report"});
  result = show({kind: "page", cursor: result.cursor, sequence: 2, delta: 1});
  assert.deepEqual(result.items.map(item => item.id), [id(8)]);
  result = show({kind: "select", cursor: result.cursor, sequence: 3, id: id(8)});
  const beforeRemoval = result.cursor;
  assert.equal(show({kind: "use", cursor: beforeRemoval, sequence: 4, id: id(8), action: "remove"}).accepted, true);
  const latest = changeBoardDocument(writeBoardDocument(doc), {type: "remove", key: "article:" + id(1)});
  doc = readBoardDocument(changeBoardDocument(latest, {type: "remove", key: "article:" + id(8)}));
  result = show({kind: "refresh"});
  assert.equal(result.selected?.id, id(9), "removal keeps the nearest surviving successor even outside the filter");
  assert.equal(result.position, 7);
  assert.equal(result.query, "Report");
  assert.equal(result.offset, 0);
  assert.equal(result.pages, 1);
  assert.deepEqual(result.items.map(item => item.id), [0, 2, 4, 6].map(id));
  result = show({kind: "use", cursor: beforeRemoval, sequence: 5, id: id(9), action: "remove"});
  assert.equal(result.accepted, false);
  assert.equal(result.stale, true);
  result = show({kind: "query", cursor: result.cursor, sequence: 6, query: ""});
  assert.equal(result.matched, 9);
  assert.equal(result.selected?.id, id(9));
  result = show({kind: "move", cursor: result.cursor, sequence: 7, delta: 1});
  assert.equal(result.selected?.id, id(10));
  doc = readBoardDocument(changeBoardDocument(writeBoardDocument(doc), {type: "remove", key: "article:" + id(10)}));
  result = show({kind: "refresh"});
  assert.equal(result.selected?.id, id(9), "removing the last entry still selects the preceding one");
  doc = {version: 2, entries: []};
  result = show({kind: "refresh"});
  assert.equal(result.selected, undefined);
  assert.deepEqual(result.items, []);
}

const mixed:BoardDocument={version:2,entries:[{kind:"article",id:id(0)},{kind:"excerpt",id:id(0),snapshot:{title:"甲".repeat(700)+"hidden-tail-needle",chapter:"😀".repeat(300),text:"complete source",revision:id(9),passage:1}}]};
const list=new BoardList();
const display={articles:[{id:id(0),title:"Reader zero"}],canSave:true,readableExcerpts:"all" as const};
let page=list.project(mixed,{context:display,intent:{kind:"refresh"}},"mix");
page=list.project(mixed,{context:display,intent:{kind:"query",cursor:page.cursor,sequence:1,query:"hidden-tail-needle"}},"mix");
assert.equal(page.matched,1,"search uses complete application titles, not shortened metadata");
assert.equal(page.items[0]?.id,"excerpt:"+id(0));assert.equal(page.items[0]?.metadataTruncated,true);
assert.ok(boardByteLength(page.items[0]?.title ?? "")<=512);
page=list.project(mixed,{context:display,intent:{kind:"select",cursor:page.cursor,sequence:2,id:"excerpt:"+id(0)}},"mix");
assert.equal(page.selected?.kind,"excerpt","same digest namespaces remain independent");
const before=page.cursor;
page=list.project(mixed,{context:{...display,canSave:false,readableExcerpts:[]},intent:{kind:"use",cursor:before,sequence:3,id:"excerpt:"+id(0),action:"save"}},"mix");
assert.equal(page.accepted,false);assert.equal(page.selected?.canRead,false);assert.equal(page.matched,0,"withdrawn source titles do not leak through match counts");
// The article return shortcut never accepts an excerpt, even with the same digest.
page = list.project(mixed, {context: display, intent: {kind: "refresh"}}, "mix");
page = list.project(mixed, {context: display, intent: {kind: "use", id: "excerpt:" + id(0),
  cursor: page.cursor, sequence: 4, action: "save"}}, "mix");
assert.equal(page.accepted, true);
page = list.project(mixed, {context: display, intent: {kind: "refresh", focus: id(0)}}, "mix");
page = list.project(mixed, {context: display, intent: {kind: "return_previous",
  id: "excerpt:" + id(0), cursor: page.cursor, sequence: 5}}, "mix");
assert.equal(page.accepted, false);
assert.equal(page.selected?.kind, "article");
console.log("PASS Board application list: legal >120KiB metadata, bounded global filtering/pages, stable zero digest, mixed IDs, removal fallback, stale view/data/VM requests and unchanged storage");
const {BoardDocumentTransport}=await import("../../apps/foundation/board-document-transport.ts");
const transport=new BoardDocumentTransport(new BoardList());
const binding={generation:"wire-1",transaction:1,now:0};
const send=(value:Record<string,unknown>)=>transport.receive({...binding,...value}) as Record<string,unknown>;
let chunks=0;
function stream(text:string) {
  let content="";
  let size=0;
  let offset=0;
  for (const character of text) {
    const bytes=boardByteLength(character);
    if (size+bytes>16384) {assert.equal(send({op:"chunk",text:content,offset}).next,offset+size);offset+=size;content="";size=0;chunks++;}
    content+=character;size+=bytes;
  }
  if (content) {assert.equal(send({op:"chunk",text:content,offset}).next,offset+size);chunks++;}
}
send({op:"begin",bytes:boardByteLength(raw),snapshot:id(9)});stream(raw);assert.equal(send({op:"finish"}).ready,true);
const request=JSON.stringify({context,intent:{kind:"refresh"}});
send({op:"view",bytes:boardByteLength(request)});stream(request);const descriptor=send({op:"finish"});
assert.ok(typeof descriptor.bytes === "number" && descriptor.bytes<64*1024);
let output="";
let offset=0;
for (;;) {
  const part=send({op:"pull",offset});assert.equal(typeof part.text,"string");
  const text=part.text as string;assert.ok(boardByteLength(text)<=16384);output+=text;offset+=boardByteLength(text);assert.equal(part.next,offset);
  if (part.done) break;
}
assert.equal(offset,descriptor.bytes);assert.equal(send({op:"complete"}).complete,true);
const projected=JSON.parse(output) as {total:number;items:unknown[]};assert.equal(projected.total,4096);assert.equal(projected.items.length,4);assert.ok(chunks>20);
console.log("PASS existing 16KiB transport streams legal full document plus Reader context into an app-owned bounded view; storage schema and budgets unchanged");

assert.deepEqual(list.references(mixed),{articles:[id(0)]},"the application requests only real article references, not source digest aliases");
assert.throws(()=>new BoardList().project({version:2,entries:[]},{context:display,intent:{kind:"refresh"}},"private"),"uncollected Reader titles cannot silently enter the view contract");

checkBoardLabels(id);
