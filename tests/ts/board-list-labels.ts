// Spec: docs/product/features/FTR-ECO-003-article-save.md. Synthetic model/transport coverage, not GUI evidence.
import assert from "node:assert/strict";
import { BoardList, BOARD_PAGE_SIZE } from "../../apps/foundation/board-list.ts";
import type { BoardDocument } from "../../apps/foundation/board-document.ts";

// The namesakes never share a page. Selection may also stay off the results page.
export function checkBoardLabels(id: (n: number) => string) {
  const namesakes = new BoardList();
  const first = "a".repeat(64);
  const last = "a".repeat(16) + "b".repeat(48);
  const articles = [first, id(1), id(2), id(3), last].map((key, index) => ({
    id: key, title: index % BOARD_PAGE_SIZE === 0 ? "Project log" : "Story " + index,
  }));
  const doc: BoardDocument = {version: 2, entries: articles.map(({id}) => ({kind: "article", id}))};
  const show = (intent: unknown, visible = articles) => namesakes.project(doc, {
    context: {articles: visible, canSave: true, readableExcerpts: []}, intent,
  }, "namesakes");
  let result = show({kind: "refresh"});
  assert.equal(result.selected?.title, first.slice(0, 17) + " · Project log");
  assert.equal(result.items[1]?.title, "Story 1");
  result = show({kind: "page", cursor: result.cursor, sequence: 1, delta: 1});
  assert.equal(result.items[0]?.title, last.slice(0, 17) + " · Project log");
  assert.equal(result.selected?.id, first);
  result = show({kind: "select", cursor: result.cursor, sequence: 2, id: last});
  result = show({kind: "use", cursor: result.cursor, sequence: 3, id: last, action: "save"});
  assert.equal(result.accepted, true);
  assert.equal(result.selected?.id, last);
  result = show({kind: "query", cursor: result.cursor, sequence: 4, query: first.slice(0, 16)});
  assert.equal(result.matched, 0, "display prefixes must not enter title search");
  result = show({kind: "use", cursor: result.cursor, sequence: 5, id: last, action: "save"}, []);
  assert.equal(result.accepted, false);
  assert.equal(result.selected?.title, "Article unavailable");
  assert.equal(result.selected?.canSave, false);
  assert.equal(show({kind: "refresh"}, articles.slice(1)).selected?.title, "Project log");
}
