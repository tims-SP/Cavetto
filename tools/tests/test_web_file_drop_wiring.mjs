import assert from "node:assert/strict";
import {registerHooks} from "node:module";
import {test} from "node:test";

const previewModules = {
  "./cavetto-spidermonkey.js": "export const prepareEngine=null, previewRequest=null, SpiderMonkeyWorker=null;",
  "./cavetto-local-file.js": "export const fileGesture=null; export function trackFileGestures(){throw Error('Preview tracker started')}",
};
const runeImports = "cavetto_web_start cavetto_web_capture_frame cavetto_web_validate_batches cavetto_web_commit_batch cavetto_web_reset_scene cavetto_web_snapshot cavetto_web_motion_snapshot cavetto_web_motion_graph cavetto_web_motion_trace cavetto_web_clock_set_mode cavetto_web_clock_reset cavetto_web_clock_advance cavetto_web_clock_step_frame cavetto_web_motion_evaluate cavetto_web_motion_replay_trajectory cavetto_web_render_stats";
const hooks = registerHooks({
  resolve(specifier, context, next) {
    const code = previewModules[specifier] ?? (specifier === "/pkg/cavetto_rune_web_host.js"
      ? "export default null;" + runeImports.split(" ").map(name => `export const ${name}=null;`).join("")
      : null);
    return code ? {shortCircuit:true, url:"data:text/javascript," + encodeURIComponent(code)} : next(specifier, context);
  },
});
const originalSink = () => {};
globalThis.window = {location:{search:""}, __cavettoWebHostOnEvents:originalSink};
globalThis.document = {getElementById:() => null};
const {bindRuntimeFileDrop} = await import("../../platforms/web/cavetto-web-runtime.js");
hooks.deregister();

class Element extends EventTarget {
  children = [];
  open = false;

  fire(type, fields = {}) {
    const event = Object.assign(new Event(type, {cancelable:true}), fields);
    Object.defineProperty(event, "isTrusted", {value:true});
    this.dispatchEvent(event);
    return event;
  }
  append(...children) { this.children.push(...children); }
  setAttribute() {}
  showModal() { this.open = true; }
  close() { this.open = false; }
  remove() {}
}

async function fixture(dispatchTurn) {
  const zone = new Element();
  const view = new EventTarget();
  const body = new Element();
  const document = Object.assign(new EventTarget(), {
    defaultView:view, body, visibilityState:"visible",
    createElement:() => new Element(),
  });
  zone.ownerDocument = document;
  const file = new File([Uint8Array.of(9, 7)], "fixture.bin");
  let enumerations = 0;
  const reads = [];
  const queued = [];
  let finish;
  Object.assign(view, {
    top:view, Node:Element, File, performance,
    setTimeout:() => 1, clearTimeout:() => {},
    FileReader:class {
      static LOADING = 1;
      readAsArrayBuffer(selected) {
        reads.push(selected);
        this.readyState = 1;
        finish = () => {
          this.readyState = 2;
          this.result = Uint8Array.of(9, 7).buffer;
          this.onload();
        };
      }
      abort() {
        this.readyState = 2;
        this.onabort();
      }
    },
  });
  async function bind(instance, generation) {
    const scope = new AbortController();
    await bindRuntimeFileDrop({
      zone, scope:{appId:"settings", instance, generation, signal:scope.signal},
      dispatch(target, take) {
        queued.push({target, take});
        return dispatchTurn?.();
      },
    });
    return scope;
  }
  const a = await bind("A", 1);
  const transfer = {
    types:["Files"],
    get files() { enumerations++; return [file]; },
  };
  return {
    a, bind, reads, queued, file, finish:() => finish(), enumerations:() => enumerations,
    drag:type => zone.fire(type, {dataTransfer:transfer}),
    dialog:() => body.children.find(dialog => dialog.open),
    hide:() => view.dispatchEvent(new Event("pagehide")),
  };
}

test("import leaves the existing Web host input sink and Preview tracking alone", () => {
  assert.equal(window.__cavettoWebHostOnEvents, originalSink);
  assert.equal(window.__cavettoCapabilityCall, undefined);
});

test("hover and drop read nothing; explicit approval queues just the selected file once", async () => {
  const f = await fixture();
  f.drag("dragenter");
  f.drag("dragover");
  assert.equal(f.enumerations(), 0);
  f.drag("drop");
  assert.equal(f.enumerations(), 1);
  assert.deepEqual(f.reads, []);
  const allow = f.dialog().children[1];
  allow.fire("click", {button:0});
  allow.fire("click", {button:0});
  assert.deepEqual(f.reads, [f.file]);
  f.finish();
  assert.equal(f.queued.length, 1);
  const [{target, take}] = f.queued;
  assert.deepEqual(target, {appId:"settings", instance:"A", generation:1});
  assert.deepEqual(take(), {type:"file.drop", name:f.file.name, bytes:[9, 7]});
  assert.equal(take(), undefined);
});

test("leaving the drop zone discards the hover without enumerating or reading", async () => {
  const f = await fixture();
  f.drag("dragenter");
  f.drag("dragleave");
  f.drag("drop");
  assert.equal(f.enumerations(), 0);
  assert.equal(f.dialog(), undefined);
  assert.deepEqual(f.reads, []);
  assert.deepEqual(f.queued, []);
});

test("cancelling the modal leaves the old approval inert", async () => {
  const f = await fixture();
  f.drag("dragenter");
  f.drag("drop");
  const [, allow, cancel] = f.dialog().children;
  cancel.fire("click");
  allow.fire("click", {button:0});
  assert.deepEqual(f.reads, []);
  assert.deepEqual(f.queued, []);
});

test("changing focus to another mounted instance retires the previous approval before reading", async () => {
  const f = await fixture();
  f.drag("dragenter");
  f.drag("drop");
  const oldAllow = f.dialog().children[1];
  f.a.abort();
  await f.bind("B", 2);
  oldAllow.fire("click", {button:0});
  assert.deepEqual(f.reads, []);
  assert.deepEqual(f.queued, []);
});

test("the old approval stays inert after reopening the same instance with a new generation", async () => {
  const f = await fixture();
  f.drag("dragenter");
  f.drag("drop");
  const oldAllow = f.dialog().children[1];
  f.a.abort();
  await f.bind("A", 2);
  f.drag("dragenter");
  f.drag("drop");
  oldAllow.fire("click", {button:0});
  assert.deepEqual(f.reads, []);
  assert.deepEqual(f.queued, []);
  f.dialog().children[2].fire("click");
});

test("a retired generation cannot release bytes already queued for its old VM turn", async () => {
  const f = await fixture();
  f.drag("dragenter");
  f.drag("drop");
  f.dialog().children[1].fire("click", {button:0});
  f.finish();
  assert.equal(f.queued.length, 1);
  f.a.abort();
  await f.bind("A", 2);
  assert.equal(f.queued[0].take(), undefined);
});

test("pagehide discards queued bytes even before the host tears down its scope", async () => {
  const f = await fixture();
  f.drag("dragenter");
  f.drag("drop");
  f.dialog().children[1].fire("click", {button:0});
  f.finish();
  assert.equal(f.queued.length, 1);
  f.hide();
  assert.equal(f.queued[0].take(), undefined);
});

test("a rejected dispatch turn discards the queued file", async () => {
  const f = await fixture(() => Promise.reject(Error("queue rejected")));
  f.drag("dragenter");
  f.drag("drop");
  f.dialog().children[1].fire("click", {button:0});
  f.finish();
  await Promise.resolve();
  assert.equal(f.queued.length, 1);
  assert.equal(f.queued[0].take(), undefined);
});
