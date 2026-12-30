// Spec: docs/product/features/FTR-ECO-003-article-save.md. Compiled app/model behavior only, not a Rune/GUI or permission receipt.
import assert from "node:assert/strict";
import vm from "node:vm";
import {debugBundle} from "./foundation-bundle.js";
import {boardByteLength, changeBoardDocument, readBoardDocument} from "../../apps/foundation/board-document.ts";
import type {BoardDocument} from "../../apps/foundation/board-document.ts";
import type {BoardListProjection} from "../../apps/foundation/board-list.ts";
interface BoardEvent {
  publicId: string;
  eventType: "click" | "input";
  value?: string;
  inputEpoch?: number;
  targetNodeId?: number;
}
interface App {
  __cavettoReceive?:(message:{type:string;value?:unknown})=>string;
  __cavettoDispatchEvent?: (event: BoardEvent | BoardEvent[]) => boolean;
  __cavettoTick?:()=>void;
}
const operations:unknown[][]=[];
const ids=new Map<string,unknown>();
const warnings:string[]=[];
const context:App & Record<string,unknown>={console:{...console,warn:(...values:unknown[])=>warnings.push(values.join(" "))},queueMicrotask,setTimeout,clearTimeout,performance,
  cavettoEmit:(batch:string)=>{const rows:unknown[][]=JSON.parse(batch);for(const row of rows)if(row[0]==="attr" && row[2]==="id" && typeof row[3]==="string")ids.set(row[3],row[1]);operations.push(...rows);}};
const bundle=debugBundle("staging-board");vm.runInNewContext(bundle.source,context,{filename:bundle.file});
const receive=context.__cavettoReceive,dispatch=context.__cavettoDispatchEvent,tick=context.__cavettoTick;
assert.ok(receive && dispatch && tick);
const id=(index:number)=>index.toString(16).padStart(64,"0");
let document:BoardDocument={version:2,entries:Array.from({length:12},(_,index)=>({kind:"article",id:id(index)}))};
const display={articles:document.entries.map((entry,index)=>({id:entry.id,title:index===10 ? "Needle far page" : index===1 ? "Long visual label ".repeat(20)+"beyond-first-label" : "Story "+index})),canSave:true,readableExcerpts:"all"};
let transaction=0;
// A bad persisted document must reject the request, not escape the app
// boundary and kill the Worker before the user can repair and retry.
for (const input of [
  JSON.stringify(["not-an-article-id"]),
  JSON.stringify({version:2,entries:[{kind:"excerpt",id:id(1),snapshot:{}}]}),
  JSON.stringify({version:2,entries:[{kind:"article",id:"invalid"}]}),
  "{",
]) {
  const binding={generation:"compiled-1",transaction:++transaction,now:0};
  const send=(value:Record<string,unknown>):unknown=>JSON.parse(receive({type:"board_document",value:{...binding,...value}}));
  send({op:"begin",bytes:boardByteLength(input),snapshot:id(99)});
  assert.deepEqual(send({op:"chunk",offset:0,text:input}),{next:boardByteLength(input)});
  assert.equal(send({op:"finish"}),null,"invalid stored collection must be rejected");
  assert.equal(send({op:"abort"}),null);
}
assert.throws(()=>receive({type:"board_document", value:{
  op:"begin",generation:"unrelated",transaction:transaction+1,now:0,snapshot:"missing",bytes:0,
}}),/Collection VM generation changed/);
const project=(intent:unknown):BoardListProjection=>{
  const run=(mode:"references" | "view",request?:string):Record<string,unknown>=>{
    const binding={generation:"compiled-1",transaction:++transaction,now:0};
    const send=(value:Record<string,unknown>)=>JSON.parse(receive({type:"board_document",value:{...binding,...value}})) as Record<string,unknown>;
    const input=JSON.stringify(document);
    const chunk=(text:string)=>{let part="",bytes=0,offset=0;for(const character of text){const size=boardByteLength(character);if(bytes+size>16384){send({op:"chunk",offset,text:part});offset+=bytes;part="";bytes=0;}part+=character;bytes+=size;}if(part)send({op:"chunk",offset,text:part});};
    send({op:"begin",bytes:boardByteLength(input),snapshot:id(99)});chunk(input);send({op:"finish"});
    if(mode === "references")send({op:"references"});
    else {assert.ok(request);send({op:"view",bytes:boardByteLength(request)});chunk(request);send({op:"finish"});}
    let output="",offset=0;for(;;){const reply=send({op:"pull",offset});assert.equal(typeof reply.text,"string");const text=reply.text as string;output+=text;offset+=boardByteLength(text);if(reply.done)break;}
    send({op:"complete"});return JSON.parse(output) as Record<string,unknown>;
  };
  const references=run("references");assert.ok(Array.isArray(references.articles));
  const articles=references.articles.map(key=>display.articles.find(article=>article.id===key)).filter(value=>value!==undefined);
  const request=JSON.stringify({context:{...display,articles},intent});
  return run("view",request) as unknown as BoardListProjection;
};
let view=project({kind:"refresh"});
const initialView=structuredClone(view);
const update=()=>{operations.length=0;receive({type:"state",value:{items:view.items,view}});tick();};
let inputEpoch=0;
const act=(publicId:string,eventType:"click" | "input"="click",value?:string,targetNodeId?:number)=>{
  dispatch({publicId,eventType,...(value===undefined ? {} : {value,inputEpoch:++inputEpoch}),
    ...(targetNodeId===undefined ? {} : {targetNodeId})});
  tick();
  return JSON.parse(receive({type:"drain"})) as {action:string;intent?:Record<string,unknown>;boardCursor?:unknown;boardSequence?:number;id?:string} | null;
};
update();assert.equal(view.selected?.id,id(0));act("board-titles");const compact=Array.from(display.articles[1]?.title ?? "").slice(0,37).join("")+"…";assert.ok(operations.some(op=>(op[0]==="text"&&op[2]===compact)||(op[0]==="create"&&op[2]==="text"&&op[4]===compact)),"result rows remain compact while business search retains complete titles");assert.ok(ids.has("board-list-next"));const nextButton=ids.get("board-list-next");
const oldPick = ids.get("board-pick-" + id(1));
assert.ok(typeof oldPick === "number");
view = project({kind: "refresh"});
update();
assert.equal(ids.get("board-pick-" + id(1)), oldPick, "an unchanged page must preserve the focused result");
const heldPick = act("board-pick-" + id(1), "click", undefined, oldPick);
assert.equal(heldPick?.action, "board_window");
assert.equal(heldPick.intent?.kind, "select");
assert.equal(heldPick.intent.id, id(1));
assert.deepEqual(heldPick.intent.cursor, view.cursor);
view = project({kind: "refresh", focus: id(0)});
receive({type: "state", value: {items: view.items, view}});
assert.equal(act("board-pick-" + id(1), "click", undefined, oldPick), null,
  "a queued replacement projection retires the previous page's row");
const trigger = ids.get("save-as");
assert.ok(typeof trigger === "number");
operations.length = 0;
const firstSave = act("save-as");
assert.equal(firstSave?.id, id(0));
view = project({kind: "use", cursor: firstSave.boardCursor, sequence: firstSave.boardSequence, id: firstSave.id, action: "save"});
assert.equal(view.accepted, true);
// In single-pane mode Files owns the picker until Cancel. Even an empty
// text node replacement would invalidate the Board snapshot for focus return.
assert.equal(operations.length, 0);
view = project({kind: "refresh"});
assert.deepEqual(view.cursor, firstSave.boardCursor);
assert.equal(view.selected?.id, firstSave.id);
update();
assert.equal(operations.length, 0, "an unchanged Save as return must preserve the Board scene");
assert.equal(ids.get("save-as"), trigger);
let action=act("board-list-next");assert.equal(action?.action,"board_window");view=project(action?.intent);update();assert.equal(view.offset,4);assert.equal(view.selected?.id,id(0));assert.equal(ids.get("board-list-next"),nextButton,"paging preserves the actual compiled navigation node for focus");
action=act("board-pick-"+id(5));assert.equal(action?.action,"board_window");view=project(action?.intent);update();assert.equal(view.selected?.id,id(5));
// Return to the last save request, even when its row is on another page.
// Only a subsequent explicit click may ask Files to save it again.
const heldReturn = ids.get("board-last-request");
assert.ok(typeof heldReturn === "number");
action = act("board-last-request", "click", undefined, heldReturn);
assert.equal(action?.action, "board_window");
assert.equal(action.intent?.id, id(0));
assert.deepEqual(action.intent.cursor, view.cursor);
view = project(action.intent);
update();
assert.equal(action.intent.kind, "return_previous");
assert.equal(view.accepted, true);
assert.equal(view.selected?.id, id(0));
assert.equal(view.offset, 0);
assert.equal(act("board-last-request", "click", undefined, heldReturn), null);
const secondSave = act("save-as");
assert.equal(secondSave?.action, "save_as");
assert.equal(secondSave.id, id(0));
view = project({kind: "use", cursor: secondSave.boardCursor, sequence: secondSave.boardSequence, id: secondSave.id, action: "save"});
assert.equal(view.accepted, true);
update();
view = project(act("board-list-next")?.intent);
update();
view = project(act("board-pick-" + id(5))?.intent);
update();
assert.equal(view.selected?.id, id(5));
action=act("board-remove");assert.equal(action?.id,id(5));assert.deepEqual(action?.boardCursor,view.cursor);assert.ok(action?.boardSequence);
const old=structuredClone(action);document={version:2,entries:document.entries.filter(entry=>entry.id!==id(5))};view=project({kind:"refresh"});update();assert.equal(view.selected?.id,id(6));
const declined=project({kind:"use",cursor:old?.boardCursor,sequence:old?.boardSequence,id:old?.id,action:"remove"});assert.equal(declined.accepted,false,"old compiled removal request cannot retarget the replacement selection");
action=act("board-search","input","Needle");assert.equal(action?.action,"board_window");view=project(action?.intent);update();assert.equal(view.matched,1);assert.equal(view.items[0]?.id,id(10));assert.equal(view.selected?.id,id(6),"global filtering does not open the matching entry");
assert.equal(act("board-last-request"), null, "a filtered-out reference has no active return button");
action=act("board-pick-"+id(10));view=project(action?.intent);update();assert.equal(view.selected?.id,id(10));
assert.deepEqual(JSON.parse(receive({type:"board_list_protocol"})),{version:1});
// A late older projection cannot change the live selected subject or mint a new action for it.
receive({type:"state",value:{items:initialView.items,view:initialView}});tick();
action=act("save-as");assert.equal(action?.id,id(10));assert.deepEqual(action?.boardCursor,view.cursor);
// State can reach the VM before the next frame. Even the same article
// must not issue a request with the cursor captured by a retired button.
for (const button of ["save-as", "board-read", "board-remove"]) {
  const held = ids.get(button);
  assert.ok(typeof held === "number");
  const previous = view.cursor;
  view = project({kind: "refresh", focus: id(10)});
  assert.notDeepEqual(view.cursor, previous);
  assert.equal(view.selected?.id, id(10));
  receive({type: "state", value: {items: view.items, view}});
  assert.equal(act(button, "click", undefined, held), null, button);
}
const currentSave = ids.get("save-as");
assert.ok(typeof currentSave === "number");
receive({type: "state", value: structuredClone({items: view.items, view})});
action = act("save-as", "click", undefined, currentSave);
assert.deepEqual(action, {action: "save_as", id: id(10), boardCursor: view.cursor, boardSequence: action?.boardSequence});
assert.equal(project({kind:"use",cursor:action?.boardCursor,sequence:action?.boardSequence,id:action?.id,action:"save"}).accepted,true);
// A query awaiting an older data generation must not stay displayed as an applied filter.
action=act("board-search","input","queued old query");assert.equal(action?.action,"board_window");
document={version:2,entries:document.entries.filter(entry=>entry.id!==id(11))};view=project({kind:"refresh"});update();
assert.ok(operations.some(op=>op[0]==="attr" && op[2]==="value" && op[3]==="Needle"),"data change restores the actually applied query after expiring pending input");
assert.equal(project(action?.intent).accepted,false,"the late old-data query cannot apply after the current filter is restored");

// A storage denial may discard an in-flight search without changing the document.
// The mounted page must resume the provider's applied filter on the first regrant.
const oldSearch = ids.get("board-search");
const oldRemove = ids.get("board-remove");
assert.ok(typeof oldSearch === "number" && typeof oldRemove === "number");
const searchValues = () => operations
  .filter(op => op[0] === "attr" && op[1] === ids.get("board-search") && op[2] === "value")
  .map(op => op[3]);
const pending = "Unapplied search during revocation";
assert.equal(act("board-search", "input", pending)?.intent?.query, pending);
view = project({kind: "refresh"});
update();
assert.ok(searchValues().every(value => value === pending), "an ordinary refresh must not overwrite pending input");

const beforeDenial = view;
operations.length = 0;
receive({type: "state", value: {items: [], unavailable: true, saveBlocked: true, storageDenied: true}});
tick();
assert.ok(operations.some(op => op[0] === "attr" && op[2] === "id" && op[3] === "board-unavailable"));
assert.ok(!operations.some(op => op.includes(pending) || op.includes("Needle far page")), "denial cannot republish search or title text");
operations.length = 0;
tick();
assert.equal(JSON.parse(receive({type: "drain"})), null, "an idle denied Board cannot poll or replay requests");
assert.deepEqual(operations, [], "an idle denied Board should not redraw");

view = project({kind: "refresh"});
assert.deepEqual(view.cursor, beforeDenial.cursor);
assert.equal(view.sequence, beforeDenial.sequence);
update();
assert.ok(!searchValues().includes(pending), "regrant cannot republish the discarded input");
assert.equal(searchValues().at(-1), "Needle", "restore the applied filter without another update");
assert.equal(act("board-search", "input", "Old search", oldSearch), null);
assert.equal(act("board-remove", "click", undefined, oldRemove), null);
assert.equal(act("board-read")?.id, id(10), "the live page keeps its previously selected article");
action = act("board-search", "input", "Need");
assert.equal(action?.action, "board_window");
view = project(action?.intent);
update();
assert.equal(view.query, "Need", "the restored control accepts new input");

// An article copy is offered only by the active provider. The Board never
// substitutes its original save request or writes into the collection.
const selectedId=id(10);
const original="Needle far page\n\nOriginal article.";
const changedText="A user revision\nwith another line.";
const editAccess={id:selectedId,grant:"grant-1"};
const granted={session:"edit-1",revision:null,text:original};
const editState=(projection:unknown, storageDenied=false, boardImages?:string[])=>{
  operations.length=0;
  receive({type:"state",value:{items:view.items,view,storageDenied,articleEdit:projection,boardImages}});
  tick();
};
const textShown=(value:string)=>operations.some(op=>
  (op[0]==="text" && op[2]===value) || (op[0]==="create" && op[2]==="text" && op[4]===value));
const emitted={
  id:selectedId,grant:"grant-1",session:"edit-1",revision:null,text:changedText,
};
const collectionBeforeEdit=JSON.stringify(document);

// Flush the queued projection from inside the old click, before the next tick.
// Reusing a session string isolates the article and grant checks in this VM fixture.
for (const next of [{id: id(6), grant: "other"}, {...editAccess, grant: "renewed"}]) {
  editState(editAccess);
  const open = ids.get("board-edit");
  assert.ok(typeof open === "number");
  view = project({kind: "refresh", focus: next.id});
  assert.equal(view.selected?.id, next.id);
  receive({type: "state", value: {items: view.items, view, articleEdit: next}});
  assert.equal(act("board-edit", "click", undefined, open), null, "an old click cannot open a replacement offer");
  const fresh = act("board-edit");
  assert.deepEqual(fresh, {action: "board_open_edit", ...next, boardCursor: view.cursor, boardSequence: fresh?.boardSequence});

  editState({...next, document: granted});
  assert.equal(act("board-edit-text", "input", "Discarded private draft"), null);
  const save = ids.get("board-edit-save");
  assert.ok(typeof save === "number");
  view = project({kind: "refresh", focus: selectedId});
  assert.equal(view.selected?.id, selectedId);
  receive({type: "state", value: {items: view.items, view, articleEdit: {...editAccess, document: granted}}});
  assert.equal(act("board-edit-save", "click", undefined, save), null, "the replacement cannot inherit a draft");
  assert.equal(act("board-edit-save"), null);
  assert.equal(act("board-edit-text", "input", changedText), null);
  const current = act("board-edit-save");
  assert.deepEqual(current, {action: "board_save_edit", ...emitted, request: 1,
    boardCursor: view.cursor, boardSequence: current?.boardSequence});
}

// The Web host may miss a Board page while the edit session stays live.
// An interrupted publish must hide the input, not erase an unsaved draft.
{
  const inputShows = (text: string) => operations.some(op =>
    op[0] === "attr" && op[1] === ids.get("board-edit-text") && op[2] === "value" && op[3] === text);
  const interrupt = () => {
    operations.length = 0;
    receive({type: "state", value: {items: [], unavailable: true, displayError: "Page unavailable"}});
    tick();
    assert.ok(operations.some(op => op[0] === "attr" && op[2] === "id" && op[3] === "board-unavailable"));
    assert.equal(inputShows(changedText), false);
    assert.equal(act("board-edit"), null);
    assert.equal(act("board-edit-save"), null);
  };
  for (const status of ["failed", "conflict"]) {
    const draft = {...granted, session: "interrupted-" + status};
    editState({...editAccess, document: draft});
    act("board-edit-text", "input", changedText);
    const sent = act("board-edit-save");
    assert.deepEqual(sent, {action: "board_save_edit", ...emitted, session: draft.session, request: 1,
      boardCursor: view.cursor, boardSequence: sent?.boardSequence});
    interrupt();
    editState({...editAccess, document: {...draft, result: {request: 1, status}}});
    assert.ok(inputShows(changedText), "the same session keeps the attempted text");
    if (status === "failed") {
      assert.ok(textShown("Could not save the article copy."));
      const retry = act("board-edit-save");
      assert.deepEqual(retry, {action: "board_save_edit", ...emitted, session: draft.session, request: 2,
        boardCursor: view.cursor, boardSequence: retry?.boardSequence});
    } else {
      assert.ok(textShown("The saved copy changed. Reopen the editor to load it."));
      assert.equal(act("board-edit-save"), null);
      act("board-edit-close");
      assert.equal(act("board-edit")?.action, "board_open_edit");
    }
  }

  const edit = {...editAccess, document: {...granted, session: "interrupted-input"}};
  editState(edit);
  act("board-edit-text", "input", changedText);
  const heldSave = ids.get("board-edit-save");
  assert.ok(typeof heldSave === "number");
  interrupt();
  editState(edit);
  assert.equal(act("board-edit-save", "click", undefined, heldSave), null, "the old control stays detached");
  const restored = act("board-edit-save");
  assert.deepEqual(restored, {action: "board_save_edit", ...emitted, session: edit.document.session, request: 1,
    boardCursor: view.cursor, boardSequence: restored?.boardSequence});

  interrupt();
  editState(edit, true);
  editState(edit);
  assert.ok(inputShows(original), "storage denial discards the suspended draft");
  act("board-edit-text", "input", changedText);
  const originalView = view;
  view = {...view, cursor: {...view.cursor, generation: "replacement"}};
  editState(edit);
  assert.ok(inputShows(original), "a different Board owner cannot inherit a draft");
  assert.equal(act("board-edit-save"), null);
  act("board-edit-text", "input", "New owner input");
  const fresh = act("board-edit-save");
  assert.deepEqual(fresh, {action: "board_save_edit", ...emitted, text: "New owner input",
    session: edit.document.session, request: 1, boardCursor: view.cursor, boardSequence: fresh?.boardSequence});
  view = originalView;
}

// Losing a projection can remount an existing session with its last result.
// A fresh draft in that session must not reuse or settle against that result.
for (const [request, status] of [[1, "failed"], [2, "saved"]] as const) {
  editState(undefined);
  const resumed = {...granted, session: "resume-" + status, result: {request, status}};
  editState({...editAccess, document: resumed});
  act("board-edit-text", "input", changedText);
  const sent = act("board-edit-save");
  assert.deepEqual(sent, {action: "board_save_edit", ...emitted, session: resumed.session, request: request + 1,
    boardCursor: view.cursor, boardSequence: sent?.boardSequence});
  editState({...editAccess, document: resumed});
  assert.equal(act("board-edit-save"), null);
  editState({...editAccess, document: {...resumed, result: {request: request + 1, status: "failed"}}});
  assert.ok(textShown("Could not save the article copy."));
}
for (const result of [{request: 4, status: "conflict"}, {request: Number.MAX_SAFE_INTEGER, status: "saved"}]) {
  editState(undefined);
  editState({...editAccess, document: {...granted, result}});
  act("board-edit-text", "input", changedText);
  assert.equal(act("board-edit-save"), null);
  act("board-edit-close");
  assert.equal(act("board-edit")?.action, "board_open_edit");
}

// A previous instance may receive its first receipt only after this
// instance mounted. Its conflict must retire the new draft as well.
{
  const doc = {...granted, session: "late-conflict"};
  editState({...editAccess, document: doc});
  act("board-edit-text", "input", changedText);
  const sent = act("board-edit-save");
  assert.deepEqual(sent, {action: "board_save_edit", ...emitted, session: doc.session, request: 1,
    boardCursor: view.cursor, boardSequence: sent?.boardSequence});
  editState(undefined);
  editState({...editAccess, document: doc});
  editState({...editAccess, document: {...doc, result: {request: 7, status: "conflict"}}});
  assert.ok(!textShown("The saved copy changed. Reopen the editor to load it."));
  act("board-edit-text", "input", "Newer draft");
  editState({...editAccess, document: {...doc, result: {request: 1, status: "conflict"}}});
  assert.equal(act("board-edit-save"), null, "a consumed request cannot be sent twice");
  assert.ok(textShown("The saved copy changed. Reopen the editor to load it."));
  act("board-edit-close");
  assert.equal(act("board-edit")?.action, "board_open_edit");
}

// A failed old write consumes its own number without discarding new input.
{
  const doc = {...granted, session: "late-failure"};
  editState({...editAccess, document: doc});
  act("board-edit-text", "input", changedText);
  editState({...editAccess, document: {...doc, result: {request: 1, status: "failed"}}});
  const retry = act("board-edit-save");
  assert.deepEqual(retry, {action: "board_save_edit", ...emitted, session: doc.session, request: 2,
    boardCursor: view.cursor, boardSequence: retry?.boardSequence});
}

// Two actions can target the same mounted editor before the next render.
// The first action owns the draft until the editor closes or the write settles.
{
  const pair = (first: "close" | "save" | "remove" | "save_as", second = first === "close" ? "board-edit-save" : "board-edit-close") => {
    const event = (publicId: string): BoardEvent => {
      const targetNodeId = ids.get(publicId);
      assert.ok(typeof targetNodeId === "number");
      if (publicId === "board-search") return {publicId, targetNodeId, eventType: "input", value: "late", inputEpoch: ++inputEpoch};
      return {publicId, targetNodeId, eventType: "click"};
    };
    const initial = {close: "board-edit-close", save: "board-edit-save", remove: "board-remove", save_as: "save-as"};
    assert.equal(dispatch([event(initial[first]), event(second)]), true);
    tick();
    return JSON.parse(receive({type: "drain"})) as ReturnType<typeof act>;
  };
  editState({...editAccess, document: {...granted, session: "closing"}});
  assert.equal(act("board-edit-text", "input", changedText), null);
  assert.equal(pair("close"), null, "a queued save cannot send a discarded draft");
  assert.equal(act("board-edit")?.action, "board_open_edit");

  const saving = {...granted, session: "saving"};
  editState({...editAccess, document: saving});
  assert.equal(act("board-edit-text", "input", changedText), null);
  const sent = pair("save");
  assert.deepEqual(sent, {action: "board_save_edit", ...emitted, session: saving.session, request: 1,
    boardCursor: view.cursor, boardSequence: sent?.boardSequence});
  editState({...editAccess, document: {...saving, result: {request: 1, status: "failed"}}});
  assert.ok(textShown("Could not save the article copy."), "a queued close cannot hide a pending write");
  const retry = act("board-edit-save");
  assert.deepEqual(retry, {action: "board_save_edit", ...emitted, session: saving.session, request: 2,
    boardCursor: view.cursor, boardSequence: retry?.boardSequence});

  // Only one request reaches the provider per drain. Losing the write here
  // would leave a read-only draft waiting for a receipt that can never arrive.
  const otherActions = ["board-read", "board-next", "board-search", "board-snapshot-image-item-" + id(90), "board-titles"];
  for (const second of ["board-remove", "save-as", ...otherActions]) {
    const draft = {...granted, session: "save-before-" + second};
    editState({...editAccess, document: draft}, false, [id(90)]);
    assert.equal(act("board-edit-text", "input", changedText), null);
    const queued = pair("save", second);
    assert.deepEqual(queued, {action: "board_save_edit", ...emitted, session: draft.session, request: 1,
      boardCursor: view.cursor, boardSequence: queued?.boardSequence}, second);
    assert.equal(act("board-read")?.action, "read_collected", "drain releases the next Board action");
    editState({...editAccess, document: {...draft, result: {request: 1, status: "failed"}}});
    assert.ok(textShown("Could not save the article copy."));
    assert.equal(act("board-edit-close"), null);
    assert.equal(act("board-edit")?.action, "board_open_edit");
  }
  for (const first of ["remove", "save_as"] as const) {
    for (const second of [first === "remove" ? "save-as" : "board-remove", ...otherActions, "board-edit", "board-edit-save"]) {
      const draft = {...granted, session: first + "-before-" + second};
      editState(second === "board-edit" ? editAccess : {...editAccess, document: draft}, false, [id(90)]);
      if (second === "board-edit-save") assert.equal(act("board-edit-text", "input", changedText), null);
      const queued = pair(first, second);
      assert.ok(queued?.boardSequence);
      assert.deepEqual(queued, {action: first, id: selectedId,
        boardCursor: view.cursor, boardSequence: queued.boardSequence}, second);
      if (second === "board-edit-save") {
        // Keeping the article must not make the unsent draft wait for a save receipt.
        editState({...editAccess, document: draft});
        const save = act("board-edit-save");
        assert.deepEqual(save, {action: "board_save_edit", ...emitted, session: draft.session, request: 1,
          boardCursor: view.cursor, boardSequence: save?.boardSequence});
      } else {
        assert.equal(act(second === "board-edit" ? "board-edit" : "board-next")?.action,
          second === "board-edit" ? "board_open_edit" : "board_window", "drain releases the next action");
      }
    }
  }
}
editState({id:id(6),grant:"wrong"});
assert.equal(act("board-edit"),null,"an offer for another selected ID cannot open an editor");
for (const revision of ["", "  ", 0, undefined]) {
  editState({...editAccess,document:{...granted,revision}});
  assert.equal(act("board-edit-text","input",changedText),null);
  assert.equal(act("board-edit-save"),null,"malformed revisions cannot mint a save request");
  assert.ok(!operations.some(op=>op[0]==="attr" && op[2]==="id" && op[3]==="board-edit-text"));
}
editState(editAccess);
const heldOpen = ids.get("board-edit");
assert.ok(typeof heldOpen === "number");
receive({type:"state",value:{items:view.items,view,articleEdit:editAccess,storageDenied:true}});
assert.equal(act("board-edit", "click", undefined, heldOpen), null, "a queued denial retires the open button");
editState(editAccess);
let editAction=act("board-edit");
assert.ok(editAction?.boardSequence);
assert.deepEqual(editAction,{action:"board_open_edit",...editAccess,boardCursor:view.cursor,boardSequence:editAction?.boardSequence});
editState({...editAccess,document:granted});
assert.equal(act("board-edit-save"),null,"opening the supplied source does not save a copy");
assert.equal(act("board-edit-text","input",changedText),null);
assert.equal(act("board-edit-close"),null,"closing discards the local draft without sending a write");
assert.equal(act("board-edit-save"),null);
editAction=act("board-edit");
assert.equal(editAction?.action,"board_open_edit");
const reopened={...granted,session:"edit-2"};
editState({...editAccess,document:reopened});
assert.equal(act("board-edit-text","input",changedText),null);
editAction=act("board-edit-save");
assert.deepEqual(editAction,{action:"board_save_edit",...emitted,session:"edit-2",request:1,
  boardCursor:view.cursor,boardSequence:editAction?.boardSequence});
assert.equal(act("board-edit-save"),null,"a pending click does not mint a second request");
view={...view,cursor:{...view.cursor,view:view.cursor.view+1}};
editState({...editAccess,document:reopened});
assert.equal(act("board-edit-save"),null,"updating the same selection cursor keeps the pending request");

editState({...editAccess,document:{...reopened,result:{request:7,status:"saved"}}});
assert.equal(act("board-edit-save"),null,"an unrelated reply cannot settle the pending request");
assert.ok(!textShown("Article copy saved."));
editState({...editAccess,document:{...reopened,result:{request:1,status:"failed"}}});
assert.ok(textShown("Could not save the article copy."));
editAction=act("board-edit-save");
assert.deepEqual(editAction,{action:"board_save_edit",...emitted,session:"edit-2",request:2,
  boardCursor:view.cursor,boardSequence:editAction?.boardSequence});
editState({...editAccess,document:{...reopened,text:"Different text",revision:"stored-other",result:{request:2,status:"saved"}}});
assert.ok(!textShown("Article copy saved."),"a matching request with different stored text cannot report success");
editState({...editAccess,grant:"grant-retry",document:{...reopened,session:"retry"}});
assert.equal(act("board-edit-text","input",changedText),null);
assert.equal(act("board-edit-save")?.action,"board_save_edit");
editState({...editAccess,grant:"grant-retry",document:{...reopened,session:"retry",text:changedText,revision:"stored-1",result:{request:1,status:"saved"}}});
assert.ok(textShown("Article copy saved."));
assert.equal(act("board-edit-save"),null);
assert.equal(act("board-edit-text","input","Revoked local draft"),null);
assert.equal(act("board-edit-save")?.action,"board_save_edit");
editState({...editAccess,grant:"grant-retry",document:{...reopened,session:"retry",text:changedText,revision:"stored-1",result:{request:2,status:"conflict"}}});
assert.ok(textShown("The saved copy changed. Reopen the editor to load it."));
assert.equal(act("board-edit-save"),null,"a conflict retires the current save until the document is reopened");

// Even if a prior view accompanies a storage denial, it cannot keep its actions live.
editState(undefined,true);
assert.equal(act("board-edit-save"),null);
assert.equal(act("board-search", "input", "Ignored while denied"), null);
assert.equal(act("board-read"), null, "a denied Board cannot open an article from the cached view");
assert.equal(act("board-remove"), null);
assert.equal(act("save-as"), null);
assert.ok(operations.some(op => op[0] === "attr" && op[2] === "id" && op[3] === "board-unavailable"));
editState({...editAccess,grant:"grant-2"});
assert.equal(act("board-edit-save"),null,"a restored grant does not replay the previous edit");
editAction=act("board-edit");
assert.equal(editAction?.action,"board_open_edit");
assert.equal(editAction?.id,selectedId);
editState({...editAccess,grant:"grant-2",document:{session:"edit-3",revision:"stored-1",text:changedText}});
assert.ok(operations.some(op=>op[0]==="attr" && op[2]==="value" && op[3]===changedText),"reopen reads the provider's saved copy");
const replacement = {...editAccess, grant:"grant-3", document:{...granted, session:"edit-5"}};
for (const next of [{...replacement, document:{...granted, session:"edit-4"}}, replacement]) {
  assert.equal(act("board-edit-text", "input", "Unsaved private edit"), null);
  const heldEditSave = ids.get("board-edit-save");
  assert.ok(typeof heldEditSave === "number");
  receive({type:"state",value:{items:view.items,view,articleEdit:next}});
  assert.equal(act("board-edit-save", "click", undefined, heldEditSave), null,
    "a queued change of grant or session must not send the old private draft");
  assert.equal(act("board-edit-save"), null, "the replacement starts clean");
}
assert.equal(act("board-edit-text", "input", "Current edit"), null);
receive({type:"state",value:structuredClone({items:view.items,view,articleEdit:replacement})});
editAction=act("board-edit-save");
assert.deepEqual(editAction,{action:"board_save_edit",...emitted,grant:"grant-3",session:"edit-5",text:"Current edit",
  request:1,boardCursor:view.cursor,boardSequence:editAction?.boardSequence});
assert.equal(JSON.stringify(document),collectionBeforeEdit);
assert.equal(act("save-as")?.action,"save_as","original export retains its distinct action");
// A compatibility fallback must preserve a still-live selected ID outside the last result window.
receive({type:"state",value:{items:document.entries.map(entry=>({id:entry.id,title:"Legacy "+entry.id,canRead:true}))}});tick();
action=act("save-as");assert.deepEqual(action,{action:"save_as",id:id(10)},"mode fallback cannot retarget the selected subject");
// Old hosts still supply their existing full, bounded DTO and expect the same action shape.
receive({type:"state",value:{items:[{id:id(0),title:"Legacy zero",canRead:true}]}});tick();action=act("save-as");assert.deepEqual(action,{action:"save_as",id:id(0)});
// The document and view use real Board types. A repeated digest is a
// synthetic fixture for separate article/excerpt identity namespaces.
const mixedId=id(42);
const excerptId="excerpt:"+mixedId;
const sharedTitle="Shared title";
// A legacy full list also limits the article return shortcut to articles.
receive({type:"state",value:{items:[
  {id:excerptId,kind:"excerpt",title:sharedTitle,chapter:"Chapter",passage:1,canRead:true,canSave:true},
  {id:mixedId,title:sharedTitle,canRead:true},
]}});tick();
assert.deepEqual(act("save-as"),{action:"save_as",id:excerptId});
operations.length=0;
assert.equal(act("board-next"),null);
assert.ok(!operations.some(op=>op[0]==="attr" && op[2]==="id" && op[3]==="board-last-request"));
assert.equal(act("board-last-request"),null);
assert.deepEqual(act("save-as"),{action:"save_as",id:mixedId});
assert.equal(act("board-next"),null);
assert.equal(act("board-last-request"),null);
assert.deepEqual(act("board-read"),{action:"read_collected",id:mixedId});
document={version:2,entries:[{kind:"article",id:mixedId},
  {kind:"excerpt",id:mixedId,snapshot:{title:sharedTitle,chapter:"Chapter",passage:1,revision:id(43),text:"Excerpt only."}}]};
display.articles=[{id:mixedId,title:sharedTitle}];
view=project({kind:"refresh",focus:mixedId});
update();
action=act("board-search","input",sharedTitle);
assert.equal(action?.action,"board_window");
view=project(action?.intent);
update();
assert.equal(view.matched,2);
assert.ok(textShown("Article · "+sharedTitle) && textShown("Excerpt · "+sharedTitle),
  "same-title article and excerpt rows must be distinguishable");
const articleRemove=ids.get("board-remove");
assert.ok(typeof articleRemove==="number");

const privateEdit={id:mixedId,grant:"mixed-grant",document:{session:"mixed-edit",revision:null,text:"Original article."}};
editState(privateEdit);
assert.equal(act("board-edit-text","input","Private draft for mixed selection."),null);
action=act("save-as");
assert.deepEqual(action,{action:"save_as",id:mixedId,boardCursor:view.cursor,boardSequence:action?.boardSequence});

action=act("board-pick-"+excerptId);
assert.equal(action?.action,"board_window");
assert.equal(action?.intent?.id,excerptId);
view=project(action?.intent);
assert.equal(view.selected?.kind,"excerpt");
editState(privateEdit);
assert.equal(act("board-edit-save"),null,"an excerpt must not submit the previous article's private draft");
assert.equal(act("board-remove","click",undefined,articleRemove),null,"the retired article button cannot remove the excerpt");
action=act("board-remove");
assert.deepEqual(action,{action:"remove",id:excerptId,boardCursor:view.cursor,boardSequence:action?.boardSequence});
assert.equal(project({kind:"use",cursor:action?.boardCursor,sequence:action?.boardSequence,id:action?.id,action:"remove"}).accepted,true);
document=readBoardDocument(changeBoardDocument(JSON.stringify(document),{type:"remove",key:excerptId}));
assert.deepEqual(document.entries,[{kind:"article",id:mixedId}]);
view=project({kind:"refresh"});
update();
assert.equal(view.selected?.id,mixedId);
assert.equal(view.selected?.kind,"article");

// A second writer can collect an existing article, moving it to the front.
display.articles = Array.from({length: 12}, (_, index) => ({
  id: id(index), title: (index % 2 ? "Note " : "Report ") + index,
}));
document = {version: 2, entries: display.articles.map(({id}) => ({kind: "article", id}))};
function collect(index: number) {
  const entry = {kind: "article" as const, id: id(index)};
  document = readBoardDocument(changeBoardDocument(JSON.stringify(document), {type: "collect", entry}));
}
const publish = (intent: unknown) => {
  view = project(intent);
  update();
  assert.equal(receive({type:"drain"}), "null", "reordering must not trigger an action");
};
publish({kind: "refresh", focus: id(0)});
// A disconnected title list publishes no rows or query. Keep a manually
// chosen unfiltered page until selection navigation takes precedence.
const allTitles = display.articles;
publish(act("board-search", "input", "")?.intent);
// A denial can arrive before the old controls are removed from the Scene.
for (const publicId of ["board-search", "board-list-next", "board-next", "board-titles"]) {
  const targetNodeId = ids.get(publicId);
  assert.ok(typeof targetNodeId === "number");
  receive({type: "state", value: {items: [], storageDenied: true}});
  const event: BoardEvent = publicId === "board-search"
    ? {publicId, targetNodeId, eventType: "input", inputEpoch: ++inputEpoch, value: "retired text"}
    : {publicId, targetNodeId, eventType: "click"};
  assert.equal(dispatch(event), true);
  tick();
  assert.equal(receive({type: "drain"}), "null", publicId + " must honor a queued denial");
  update();
  assert.ok(!searchValues().includes("retired text"));
}
const liveSearch = ids.get("board-search");
assert.ok(typeof liveSearch === "number");
view = project(act("board-search", "input", "Report")?.intent);
receive({type: "state", value: {items: view.items, view}});
const latest = act("board-search", "input", "", liveSearch)?.intent;
assert.equal(latest?.query, "", "an earlier query echo must allow continued typing in the same data generation");
publish(latest);
assert.equal(view.query, "");
assert.equal(ids.get("board-search"), liveSearch, "query echoes must retain the same editor");
display.articles = allTitles.slice(1);
view = project({kind: "refresh"});
receive({type: "state", value: {items: view.items, view}});
assert.equal(act("board-search", "input", "from previous data", liveSearch), null);
assert.notEqual(ids.get("board-search"), liveSearch, "another collection retires the previous editor");
assert.equal(act("board-search", "input", "delayed old query", liveSearch), null);
assert.equal(act("board-search", "input", "")?.intent?.query, "", "the replacement must still accept input");
const readable = ids.get("board-next-readable");
assert.ok(typeof readable === "number");
view = project({kind: "refresh", focus: id(1)});
receive({type: "state", value: {items: view.items, view}});
assert.equal(act("board-next-readable", "click", undefined, readable), null, "the new selection is already readable");
publish({kind: "refresh", focus: id(0)});
publish(act("board-search", "input", "Report")?.intent);
publish(act("board-list-next")?.intent);
assert.deepEqual(view.items.map(row => row.id), [id(10)]);
publish(act("board-next-readable")?.intent);
assert.equal(view.selected?.id, id(1));
assert.equal(view.offset, 4, "an out-of-filter readable article keeps the manual page");
assert.equal(act("save-as")?.id, id(1), "the article stays selected outside the results");
publish(act("board-search", "input", "")?.intent);
display.articles = allTitles;
publish({kind: "refresh", focus: id(0)});
publish(act("board-list-next")?.intent);
assert.equal(view.offset, 4);
display.articles = [];
publish({kind: "refresh"});
assert.deepEqual([view.offset, view.query, view.items], [0, "", []]);
publish({kind: "refresh"});
display.articles = allTitles;
publish({kind: "refresh"});
assert.equal(view.selected?.id, id(0));
assert.equal(view.offset, 4, "restoring access must not discard a manually chosen page");
display.articles = [];
publish({kind: "refresh"});
publish(act("board-prev")?.intent);
assert.equal(view.selected?.id, id(11));
assert.equal(view.offset, 0);
display.articles = allTitles;
publish({kind: "refresh"});
assert.equal(view.offset, 8, "navigation while disconnected reveals the new selection");
publish(act("board-list-prev")?.intent);
const allEntries = document.entries;
display.articles = [];
publish({kind: "refresh"});
document = {version: 2, entries: allEntries.slice(0, 3)};
display.articles = allTitles;
publish({kind: "refresh"});
assert.equal(view.offset, 0, "a removed page is clamped to the surviving results");
assert.equal(view.items.length, 3);
document = {version: 2, entries: allEntries};
publish({kind: "refresh", focus: id(0)});
publish(act("board-search", "input", "Report")?.intent);
publish(act("board-pick-" + id(6))?.intent);
const beforeReorder = view.cursor;
collect(10);
publish({kind: "refresh"});
assert.equal(view.selected?.id, id(6));
assert.equal(view.query, "Report");
assert.deepEqual(view.items.map(row => row.id), [id(6), id(8)], "follow the visible selection across filtered pages");
publish({kind: "select", id: id(0), cursor: beforeReorder, sequence: view.sequence + 1});
assert.equal(view.stale, true);
assert.equal(view.offset, 4);
publish(act("board-list-prev")?.intent);
collect(4);
publish({kind: "refresh"});
assert.equal(view.selected?.id, id(6));
assert.equal(view.offset, 0, "an explicit page away from the selection remains open");
assert.deepEqual(view.items.map(row => row.id), [4, 10, 0, 2].map(id));
publish({kind: "refresh", focus: id(8)});
assert.equal(view.offset, 4, "locate an explicit focus in matches");
publish({kind: "refresh", focus: id(5)});
assert.equal(view.offset, 4, "an out-of-filter focus must not reset the page");
assert.equal(view.selected?.id, id(5));
publish(act("board-search", "input", "")?.intent);
assert.equal(view.offset, 0, "editing a query still starts at the first page");
publish({kind: "refresh", focus: id(11)});
collect(9);
document = readBoardDocument(changeBoardDocument(JSON.stringify(document), {type: "remove", key: "article:" + id(11)}));
publish({kind: "refresh"});
assert.equal(view.selected?.id, id(9), "the former next-to-last entry moved to the front before removal");
assert.equal(view.offset, 0);
assert.equal(view.items[0]?.id, id(9));
assert.equal(act("save-as")?.id, id(9), "only an explicit click may send the new target");

// The provider owns fragment offsets. For ASCII both native byte offsets
// and browser string offsets advance by one per character.
const partSize = 16 * 1024;
const passage = "A".repeat(partSize) + "B".repeat(partSize) + "end";
const firstExcerpt = "excerpt:" + id(20);
const secondExcerpt = "excerpt:" + id(21);
document = {version: 2, entries: [20, 21].map(index => ({
  kind: "excerpt", id: id(index), snapshot: {title: "Book", chapter: "Part", passage: index, revision: id(22), text: passage},
}))};
document.entries.push(...allEntries.slice(0, 3));
publish({kind: "refresh", focus: firstExcerpt});
const queuePart = (offset?: number) => {
  const excerpt = offset === undefined ? undefined : {id: view.selected?.id, offset,
    next: Math.min(offset + partSize, passage.length), total: passage.length, text: passage.slice(offset, offset + partSize)};
  receive({type: "state", value: {items: view.items, view, excerpt}});
};
const requestPart = (button: "read" | "prev" | "next", offset: number, twice = false) => {
  const event: BoardEvent = {publicId: "board-excerpt-" + button, eventType: "click"};
  assert.equal(dispatch(twice ? [event, event] : event), true);
  tick();
  const sent = JSON.parse(receive({type: "drain"})) as ReturnType<typeof act>;
  assert.ok(sent?.boardSequence);
  assert.deepEqual(sent, {action: "board_read_excerpt", id: secondExcerpt, offset,
    boardCursor: view.cursor, boardSequence: sent.boardSequence});
  view = project({kind: "use", cursor: sent.boardCursor, sequence: sent.boardSequence, id: sent.id, action: "read"});
  assert.equal(view.accepted, true);
};
const oldRead = ids.get("board-excerpt-read");
assert.ok(typeof oldRead === "number");
view = project({kind: "refresh", focus: secondExcerpt});
queuePart();
assert.equal(act("board-excerpt-read", "click", undefined, oldRead), null, "a queued selection retires the original excerpt");
requestPart("read", 0);
queuePart(0);
tick();
// Only the last request survives a drain. A burst must not manufacture
// another predecessor, even if the host does not advance on the first try.
const clickPart = (part: "prev" | "next") =>
  dispatch({publicId: "board-excerpt-" + part, eventType: "click"});
assert.equal(clickPart("next"), true);
requestPart("next", partSize);
queuePart(partSize);
tick();
const partPrev = ids.get("board-excerpt-prev");
assert.ok(typeof partPrev === "number");
operations.length = 0;
requestPart("prev", 0);
queuePart(0);
tick();
assert.ok(operations.some(op => op[0] === "remove" && op[2] === partPrev), "first part removes Previous");
assert.equal(clickPart("prev"), false, "the first fragment has no previous button");
assert.equal(JSON.parse(receive({type: "drain"})), null);
const oldNext = ids.get("board-excerpt-next");
assert.ok(typeof oldNext === "number");
requestPart("next", partSize);
queuePart(partSize);
assert.equal(act("board-excerpt-next", "click", undefined, oldNext), null, "a queued fragment must not skip a part");
const middlePrevious = ids.get("board-excerpt-prev");
const middleText = ids.get("board-excerpt-text");
assert.ok(typeof middlePrevious === "number" && typeof middleText === "number");
queuePart(partSize);
tick();
assert.equal(ids.get("board-excerpt-prev"), middlePrevious, "an unchanged echo keeps the same controls");
assert.equal(ids.get("board-excerpt-text"), middleText, "an unchanged echo preserves text selection");
requestPart("next", 2 * partSize);
queuePart(2 * partSize);
tick();
assert.notEqual(ids.get("board-excerpt-prev"), middlePrevious);
assert.equal(act("board-excerpt-prev", "click", undefined, middlePrevious), null,
  "a previous button from a fully retired fragment cannot move the newly shown part");
const oldPagePrev = ids.get("board-excerpt-prev");
assert.ok(typeof oldPagePrev === "number");
view = project(act("board-list-next")?.intent);
assert.equal(view.offset, 4);
assert.equal(view.selected?.id, secondExcerpt);
queuePart(2 * partSize);
tick();
assert.equal(act("board-excerpt-prev", "click", undefined, oldPagePrev), null, "the old page has retired");
requestPart("prev", partSize);
// The host still shows the last fragment after a failed read. Repeating
// Previous twice in this batch must request the same immediate predecessor.
queuePart(2 * partSize);
tick();
requestPart("prev", partSize, true);
assert.equal(view.offset, 4, "reading the selected excerpt preserves the manual results page");
queuePart(partSize);
tick();
const oldPrev = ids.get("board-excerpt-prev");
assert.ok(typeof oldPrev === "number");
view = project({kind: "refresh", focus: firstExcerpt});
queuePart(partSize);
assert.equal(act("board-excerpt-prev", "click", undefined, oldPrev), null, "old navigation cannot read a new selection");
const heldNext = ids.get("board-excerpt-next");
assert.ok(typeof heldNext === "number");
receive({type: "state", value: {items: [], storageDenied: true}});
assert.equal(act("board-excerpt-next", "click", undefined, heldNext), null, "a queued denial blocks excerpt navigation");
// A delayed Close belongs to the snapshot that was visible when clicked.
{
  const first = "00000000-0000-4000-8000-000000000001";
  const second = "00000000-0000-4000-8000-000000000002";
  const shares = () => {
    operations.length = 0;
    receive({type: "state", value: {items: [], boardImages: [first], boardHistory: [second]}});
    tick();
  };
  shares();
  const image = "board-snapshot-image-item-" + first;
  const imageButton = ids.get(image);
  assert.ok(typeof imageButton === "number");
  shares();
  assert.equal(operations.length, 0, "unchanged shared items must preserve the Board scene");
  assert.deepEqual(act(image, "click", undefined, imageButton), {action: "board_open_snapshot", kind: "image-item", id: first});
  const snapshot = (id: string) => receive({type: "state", value: {
    items: [], boardHistory: [id], boardSnapshot: {kind: "history-text", snapshotId: id,
      text: "Shared note", source: {sourceId: "history", itemId: id, objectVersion: "1",
        capturedAt: 1, ownerId: "fixture", state: "saved"}},
  }});
  snapshot(first);
  assert.equal(act(image, "click", undefined, imageButton), null, "a removed image cannot open the same ID in history");
  for (const publicId of ["board-close-snapshot", "board-snapshot-history-text-" + first]) {
    snapshot(first);
    tick();
    const targetNodeId = ids.get(publicId);
    assert.ok(typeof targetNodeId === "number");
    snapshot(second);
    assert.equal(act(publicId, "click", undefined, targetNodeId), null, "a replaced snapshot retires " + publicId);
  }
  snapshot(second);
  tick();
  operations.length = 0;
  snapshot(second);
  tick();
  assert.equal(operations.length, 0, "a history echo preserves the open text selection");
  assert.deepEqual(act("board-close-snapshot"), {action: "board_close_snapshot"});
  assert.deepEqual(act("board-snapshot-history-text-" + second), {action: "board_open_snapshot", kind: "history-text", id: second});
}
{
  const file = (snapshotId: string, text: string) => ({kind: "file-text", snapshotId, text});
  const a = file(id(901), "Shared file A"), b = file(id(902), "Shared file B");
  const present = (...fileSnapshots: typeof a[]) => {
    operations.length = 0;
    receive({type: "state", value: {items: [], fileSnapshots}});
    tick();
  };
  const open = (file: typeof a) => "board-file-share-" + file.snapshotId;
  const close = "board-file-share-close";
  const event = (publicId: string): BoardEvent => {
    const targetNodeId = ids.get(publicId);
    assert.ok(typeof targetNodeId === "number");
    return {publicId, targetNodeId, eventType: "click"};
  };
  present(a, b);
  assert.equal(act(open(a)), null);
  assert.ok(textShown(a.text));
  present({...a}, {...b});
  assert.equal(operations.length, 0, "an unchanged file echo keeps the buttons and selected text");
  operations.length = 0;
  assert.equal(dispatch([event(open(b)), event(close)]), true);
  tick();
  assert.ok(textShown(b.text), "the old close cannot dismiss a different file in the same batch");
  assert.equal(dispatch(event(close)), true, "the current file can still close");
  tick();
  assert.equal(act(open(b)), null);
  present(a);
  present(a, b);
  assert.equal(textShown(b.text), false, "restoring a removed file must not reopen its text");
  assert.equal(act(open(b)), null);
  assert.ok(textShown(b.text));
  present(a, file(b.snapshotId, "Replacement"));
  assert.equal(textShown("Replacement"), false, "new text requires a fresh open");
  receive({type:"state", value:{items:[], fileSnapshots:[a,b], fileSnapshotFocus:b.snapshotId}});
  tick();
  assert.ok(textShown(b.text), "the Files receipt selects only the matching Board snapshot");
  const oldClose = event(close);
  receive({type:"state", value:{items:[], fileSnapshots:[a,b], fileSnapshotFocus:b.snapshotId}});
  tick();
  assert.notEqual(event(close).targetNodeId, oldClose.targetNodeId, "a second open owns its close control");
  assert.equal(act(close), null);
  present(a,b);
  assert.equal(textShown(b.text), false, "a later refresh cannot replay the receipt");
  assert.equal(receive({type: "drain"}), "null");
}
assert.deepEqual(warnings,[],"compiled app must not hide reactive diagnostics");
console.log("PASS compiled Board: streamed model view, real page/search/selection controls, stable next-page node, captured old-request rejection, zero digest and old-host DTO compatibility");
