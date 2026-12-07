/**
 * B2 Extensions & B3 Matched Equal-Operation Control + 1,000-row Dynamic Reorder.
 * Uses the exact same `shared/scene.js` host contract across Browser-Native JS and Hermes WASM.
 */
import {
  attach,
  changeText,
  detach,
  flush,
  makeNode,
  resetScene,
  setAttr,
} from "../../shared/scene.js";

let containerNode = null;
let counterNode = null;
let listNode = null;
let keyedRows = [];
let matchedNodes = [];

function ensureMounted() {
  if (containerNode) return;
  const root = resetScene();
  containerNode = makeNode("element", "column");
  setAttr(containerNode, "id", "b2-ext-root");
  setAttr(containerNode, "theme", "dark");
  counterNode = makeNode("element", "label");
  setAttr(counterNode, "id", "b2-ext-counter");
  const counterText = makeNode("text", "", "Count: 0");
  attach(counterNode, counterText);
  listNode = makeNode("element", "column");
  setAttr(listNode, "id", "b2-ext-reorder");
  attach(containerNode, counterNode);
  attach(containerNode, listNode);
  attach(root, containerNode);
  flush();
}

function mountReorderRows(count = 1000) {
  ensureMounted();
  for (const r of keyedRows) {
    detach(r.node);
  }
  keyedRows = [];
  for (let i = 0; i < count; i++) {
    const row = makeNode("element", "row");
    setAttr(row, "id", "order-" + i);
    const txt = makeNode("text", "", "Row " + i);
    attach(row, txt);
    attach(listNode, row);
    keyedRows.push({ key: i, node: row, text: txt });
  }
  return flush().length;
}

function runKeyedReorderStep(seq) {
  if (keyedRows.length !== 1000) {
    mountReorderRows(1000);
  }
  // Reverse middle window [100..900) and then restore deterministic endpoints
  const reversed = keyedRows.slice().reverse();
  for (let i = 0; i < reversed.length; i++) {
    attach(listNode, reversed[i].node, null);
  }
  // Restore canonical order when seq is odd so final state is deterministically verified
  if ((seq & 1) === 1) {
    for (let i = 0; i < keyedRows.length; i++) {
      attach(listNode, keyedRows[i].node, null);
    }
  }
  changeText(counterNode._first, "Count: " + seq);
  setAttr(containerNode, "theme", seq % 2 === 0 ? "dark" : "light");
  return flush().length;
}

function runMatchedEqualOpControl(opsTarget = 180) {
  ensureMounted();
  // Reset any prior matched nodes
  for (const n of matchedNodes) {
    detach(n);
  }
  matchedNodes = [];
  const rows = Math.max(10, Math.floor(opsTarget / 3));
  for (let i = 0; i < rows; i++) {
    const item = makeNode("element", "row");
    setAttr(item, "id", "matched-" + i);
    attach(containerNode, item);
    matchedNodes.push(item);
  }
  return flush().length;
}

function runSingleOpBatch(seq) {
  ensureMounted();
  if (!matchedNodes.length) {
    runMatchedEqualOpControl(60);
  }
  const target = matchedNodes[seq % matchedNodes.length];
  setAttr(target, "data-seq", String(seq));
  return flush().length;
}

globalThis.__cavettoB2ExtInit = function () {
  ensureMounted();
  return mountReorderRows(1000);
};

globalThis.__cavettoB2ExtStep = function (modeOrObj, seqArg = 0) {
  let mode = modeOrObj;
  let seq = seqArg;
  if (modeOrObj && typeof modeOrObj === "object") {
    mode = modeOrObj.mode;
    seq = modeOrObj.seq ?? 0;
  }
  if (mode === "dynamic_reorder_1k") {
    return runKeyedReorderStep(seq);
  }
  if (mode === "matched_equal_180") {
    return runMatchedEqualOpControl(180);
  }
  if (mode === "matched_equal_600") {
    return runMatchedEqualOpControl(600);
  }
  if (mode === "single_op_1") {
    return runSingleOpBatch(seq);
  }
  throw new Error("Unknown B2/B3 ext mode: " + mode);
};

globalThis.__cavettoB2ExtVerify = function () {
  const children = listNode ? listNode.children : [];
  return {
    proof: typeof globalThis.cavettoVmProof === "function"
      ? globalThis.cavettoVmProof()
      : { engine: "native-js", inHermesRuntime: false },
    reorder_count: children.length,
    first_id: children[0]?.attrs?.id || null,
    last_id: children[children.length - 1]?.attrs?.id || null,
    matched_count: matchedNodes.length,
  };
};
