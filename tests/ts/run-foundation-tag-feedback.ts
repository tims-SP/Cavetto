// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";
const { file, source } = debugBundle("images");
const batches: string[] = [];
const scene = vm.createContext({console, queueMicrotask, setTimeout, clearTimeout,
  cavettoEmit: (batch: string) => batches.push(batch)});
vm.runInContext(source, scene, {filename:file});
const notice = "Could not save tags. Your draft is kept. Retry when storage is available.";
scene.__cavettoReceive({type:"state", value:{items:[{id:"a",name:"a.jpg",edits:{},tags:[]}],
  selected:"a",status:notice}});
scene.__cavettoTick();
assert.ok(batches.some(batch => batch.includes('image-status')), "status belongs to the Images UI");
assert.ok(batches.some(batch => batch.includes(notice)), "show the provider's safe failure notice");
console.log("IMAGE_TAG_FAILURE_NOTICE_OK");
