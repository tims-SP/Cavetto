import assert from "node:assert/strict";
import {test} from "node:test";
import {bindFileDrop} from "../../platforms/web/cavetto-file-drop.js";

class Element extends EventTarget {
  children = [];
  open = false;
  removed = false;

  fire(type, fields = {}, trusted = true) {
    const event = new Event(type, {cancelable: true});
    Object.defineProperty(event, "isTrusted", {value: trusted});
    Object.assign(event, fields);
    this.dispatchEvent(event);
    return event;
  }

  setAttribute() {}
  append(...children) { this.children.push(...children); }
  contains(child) { return this.children.includes(child); }
  showModal() { this.open = true; }
  close() { this.open = false; }
  remove() { this.removed = true; }
}

class File {
  constructor(name = "example.txt", size = 2) {
    this.name = name;
    this.size = size;
  }
}

function fixture(files = [new File()]) {
  const initial = {appId: "example.settings", instance: "A", generation: 1};
  let scope = initial;
  let now = 0;
  let enumerations = 0;
  const reads = [];
  const deliveries = [];
  const readers = [];
  const timers = new Set();
  class Reader {
    static LOADING = 1;
    constructor() { readers.push(this); }
    readAsArrayBuffer(file) {
      reads.push(file);
      this.readyState = 1;
    }
    abort() {
      this.aborted = true;
      this.readyState = 2;
      this.onabort();
    }
    complete() {
      this.readyState = 2;
      this.result = Uint8Array.of(1, 2).buffer;
      this.onload();
    }
  }
  const view = new Element();
  Object.assign(view, {
    top: view, Node: Element, File, FileReader: Reader, performance: {now: () => now},
    setTimeout(callback) { timers.add(callback); return callback; },
    clearTimeout(callback) { timers.delete(callback); },
  });
  const document = new Element();
  Object.assign(document, {
    defaultView: view, visibilityState: "visible", body: new Element(),
    createElement: () => new Element(),
  });
  const zone = new Element();
  zone.ownerDocument = document;
  const transfer = {
    types: ["Files"],
    get files() { enumerations++; return files; },
  };
  const binding = bindFileDrop({
    zone, recipient: () => scope, deliver: (target, value) => deliveries.push({target, value}),
    maxBytes: 16, timeoutMs: 100,
  });
  return {
    initial, reads, deliveries, readers, binding, timers, zone,
    enumerations: () => enumerations,
    scope(value) { scope = value; },
    advance(ms) { now += ms; },
    drag(type, trusted = true) { return zone.fire(type, {dataTransfer: transfer}, trusted); },
    modal() { return document.body.children.find(dialog => dialog.open && !dialog.removed); },
  };
}

for (const nested of [false, true]) {
  test("one drop has one recipient across " + (nested ? "nested zones" : "duplicate bindings"), () => {
    const f = fixture();
    const zone = nested ? new Element() : f.zone;
    if (nested) {
      zone.ownerDocument = f.zone.ownerDocument;
      zone.append(f.zone);
    }
    bindFileDrop({zone, recipient:() => ({...f.initial, instance:"B"}),
      deliver:() => assert.fail("second delivery"), maxBytes:16});
    for (const type of ["dragenter", "drop"]) {
      const event = f.drag(type);
      if (nested) zone.dispatchEvent(event);
    }
    assert.equal(f.enumerations(), 1);
    assert.equal(f.timers.size, 1);
    f.modal().children[1].fire("click", {button:0});
    f.readers[0].complete();
    assert.equal(f.deliveries.length, 1);
    assert.deepEqual(f.deliveries[0].target, f.initial);
    assert.equal(f.timers.size, 0);
  });
}

test("hover never enumerates; only the separate approval consumes the selected file once", () => {
  const f = fixture();
  f.drag("dragenter");
  assert.equal(f.drag("dragover").defaultPrevented, true);
  assert.equal(f.enumerations(), 0);
  assert.deepEqual(f.reads, []);
  f.drag("drop");
  assert.equal(f.enumerations(), 1);
  assert.deepEqual(f.reads, []);
  const [description, allow] = f.modal().children;
  assert.match(description.textContent, /example.settings.*example.txt/);
  allow.fire("click", {button: 0}, false);
  assert.equal(f.reads.length, 0);
  allow.fire("click", {button: 0});
  allow.fire("click", {button: 0});
  assert.equal(f.reads.length, 1);
  assert.deepEqual(f.deliveries, []);
  f.readers[0].complete();
  allow.fire("click", {button: 0});
  assert.deepEqual(f.deliveries, [{
    target: f.initial, value: {name: "example.txt", bytes: Uint8Array.of(1, 2).buffer},
  }]);
  assert.equal(f.timers.size, 0);
});

test("untrusted, departed and stale drags do not enumerate any file", () => {
  for (const ending of ["untrusted", "leave", "instance", "generation"]) {
    const f = fixture();
    f.drag("dragenter", ending !== "untrusted");
    if (ending === "leave") f.drag("dragleave");
    if (ending === "instance") f.scope({...f.initial, instance: "B"});
    if (ending === "generation") f.scope({...f.initial, generation: 2});
    f.drag("drop", ending !== "untrusted");
    assert.equal(f.enumerations(), 0, ending);
    assert.deepEqual(f.reads, [], ending);
    assert.deepEqual(f.deliveries, [], ending);
    assert.equal(f.modal(), undefined, ending);
  }
});

test("cancel, replacement and expiry retire approval before reading", () => {
  for (const change of ["button", "escape", "instance", "generation", "expired", "dispose", "blur", "reader"]) {
    const f = fixture();
    f.drag("dragenter");
    f.drag("drop");
    const dialog = f.modal();
    const [, allow, cancel] = dialog.children;
    if (change === "button") cancel.fire("click");
    if (change === "escape") dialog.fire("cancel");
    if (change === "instance") f.scope({...f.initial, instance: "B"});
    if (change === "generation") f.scope({...f.initial, generation: 2});
    if (change === "expired") f.advance(100);
    if (change === "dispose") f.binding.dispose();
    if (change === "blur") Object.defineProperty(allow, "disabled", {set() { f.binding.cancel(); }});
    if (change === "reader") f.zone.ownerDocument.defaultView.FileReader = class {
      constructor() { throw new Error("Reader unavailable"); }
    };
    allow.fire("click", {button: 0});
    assert.equal(f.modal(), undefined, change);
    assert.equal(f.timers.size, 0, change);
    assert.deepEqual(f.reads, [], change);
    assert.deepEqual(f.deliveries, [], change);
  }
});

test("old approval cannot approve a new drop and invalidation aborts an approved read", () => {
  const f = fixture();
  f.drag("dragenter");
  f.drag("drop");
  const old = f.modal().children[1];
  f.binding.cancel();
  f.scope({...f.initial, generation: 2});
  f.drag("dragenter");
  f.drag("drop");
  const current = f.modal().children[1];
  old.fire("click", {button: 0});
  assert.deepEqual(f.reads, []);
  current.fire("click", {button: 0});
  assert.equal(f.reads.length, 1);
  f.binding.cancel();
  assert.equal(f.readers[0].aborted, true);
  f.readers[0].complete();
  assert.deepEqual(f.deliveries, []);
});

test("a read cannot deliver after a scope change or synchronous dialog cleanup cancellation", () => {
  for (const change of ["during read", "closed before notification", "focus retarget", "focus cancel"]) {
    const f = fixture();
    f.drag("dragenter");
    f.drag("drop");
    const dialog = f.modal();
    const close = dialog.close.bind(dialog);
    dialog.close = () => {
      close();
      if (change === "focus retarget") f.scope({...f.initial, instance: "B"});
      if (change === "focus cancel") f.binding.cancel();
    };
    dialog.children[1].fire("click", {button: 0});
    if (change === "during read") f.scope({...f.initial, generation: 2});
    if (change === "closed before notification") dialog.close();
    assert.equal(f.reads.length, 1, change);
    f.readers[0].complete();
    assert.deepEqual(f.deliveries, [], change);
    assert.equal(f.modal(), undefined, change);
  }
});

test("multiple files, path-like names and oversized files cannot open review", () => {
  for (const files of [[new File(), new File()], [new File("folder/example.txt")], [new File("big.txt", 17)]]) {
    const f = fixture(files);
    f.drag("dragenter");
    f.drag("drop");
    assert.equal(f.modal(), undefined);
    assert.deepEqual(f.reads, []);
    assert.deepEqual(f.deliveries, []);
  }
});
