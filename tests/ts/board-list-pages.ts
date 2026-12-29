// Spec: docs/product/features/FTR-ECO-003-article-save.md
import assert from "node:assert/strict";
import { BoardList, type BoardListContext, type BoardListIntent } from "../../apps/foundation/board-list.ts";
import {
  changeBoardDocument, readBoardDocument, writeBoardDocument, type BoardDocument,
} from "../../apps/foundation/board-document.ts";

type ArticleId = (index: number) => string;

// An external reorder can temporarily bring the selection onto a manual page.
export function checkManualPaging(id: ArticleId, document: BoardDocument, context: BoardListContext) {
  const browse = new BoardList();
  let doc: BoardDocument = {version: 2, entries: document.entries.slice(0, 12)};
  const traversal = new BoardList();
  const step = (intent: BoardListIntent, readable = [0, 3, 9]) => traversal.project(doc, {
    context: {...context, articles: readable.map(index => ({id: id(index), title: id(index)}))}, intent,
  }, "readable");
  const first = step({kind: "refresh", focus: id(0)});
  const last = step({kind: "move_readable", cursor: first.cursor, sequence: 1, delta: -1});
  assert.equal(last.selected?.id, id(9), "backward wraps past unreadable entries");
  assert.equal(last.offset, 8);
  const middle = step({kind: "move_readable", cursor: last.cursor, sequence: 2, delta: -1});
  assert.equal(middle.selected?.id, id(3));
  assert.equal(middle.offset, 0);
  assert.equal(step({kind: "move_readable", cursor: middle.cursor, sequence: 3, delta: 1}).selected?.id, id(9));
  const only = step({kind: "refresh"}, [9]);
  const manual = step({kind: "page", cursor: only.cursor, sequence: 4, delta: -1}, [9]);
  assert.equal(manual.offset, 4);
  const unchanged = step({kind: "move_readable", cursor: manual.cursor, sequence: 5, delta: 1}, [9]);
  assert.equal(unchanged.selected?.id, id(9));
  assert.equal(unchanged.offset, 4, "no other readable item means no page change");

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

  // An extra Next on the last page consumes the cursor without leaving that page.
  doc = {version: 2, entries: document.entries.slice(0, 12)};
  page = show({kind: "refresh", focus: id(7)});
  page = show({kind: "page", cursor: page.cursor, sequence: 5, delta: 1});
  assert.equal(page.offset, 8);
  doc = readBoardDocument(changeBoardDocument(writeBoardDocument(doc), {type: "collect", entry: {kind: "article", id: id(10)}}));
  page = show({kind: "refresh"});
  assert.equal(page.items[0]?.id, id(7));
  const end = page.cursor;
  page = show({kind: "page", cursor: end, sequence: 6, delta: 1});
  assert.equal(page.accepted, true);
  assert.equal(page.offset, 8);
  assert.equal(show({kind: "page", cursor: end, sequence: 7, delta: -1}).stale, true);
  doc = readBoardDocument(changeBoardDocument(writeBoardDocument(doc), {type: "remove", key: "article:" + id(0)}));
  page = show({kind: "refresh"});
  assert.equal(page.selected?.id, id(7));
  assert.equal(page.offset, 8, "clipped navigation does not enable following");
}

// A second writer can remove an earlier row before Board publishes its own removal.
export function checkFilteredRemoval(id: ArticleId, context: BoardListContext) {
  const filtered = new BoardList();
  const articles = Array.from({length: 11}, (_, index) => ({
    id: id(index), title: (index < 10 && index % 2 === 0 ? "Report " : "Note ") + index,
  }));
  let doc: BoardDocument = {version: 2, entries: articles.map(({id}) => ({kind: "article", id}))};
  function show(intent: BoardListIntent, withheld?: string) {
    const visible = articles.filter(item => item.id !== withheld && doc.entries.some(entry => entry.id === item.id));
    return filtered.project(doc, {context: {...context, articles: visible}, intent}, "filtered");
  }
  let result = show({kind: "refresh"});
  result = show({kind: "query", cursor: result.cursor, sequence: 1, query: "Report"});
  result = show({kind: "page", cursor: result.cursor, sequence: 2, delta: 1});
  assert.deepEqual(result.items.map(item => item.id), [id(8)]);
  result = show({kind: "select", cursor: result.cursor, sequence: 3, id: id(8)});
  const beforeSwitch = result.cursor;
  result = show({kind: "refresh"}, id(8));
  assert.equal(result.offset, 0);
  assert.equal(result.query, "Report");
  assert.equal(result.selected?.canRead, false);
  assert.equal(result.selected?.title, "Article unavailable");
  assert.deepEqual(result.items.map(item => item.id), [0, 2, 4, 6].map(id));
  result = show({kind: "refresh"});
  assert.equal(result.offset, 4, "when a matching title returns, resume following the selection");
  assert.equal(result.items[0]?.id, id(8));
  assert.equal(show({kind: "use", cursor: beforeSwitch, sequence: 4, id: id(8), action: "read"}).stale, true);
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
