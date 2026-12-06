/**
 * P4: React 19 Custom Host Reconciler (`react-reconciler` -> `shared/scene.js`).
 */
import React from "react";
import Reconciler from "react-reconciler";
import { ConcurrentRoot, DefaultEventPriority } from "react-reconciler/constants";
import { makeNode, attach, detach, changeText, setAttr, removeAttr, setListener } from "../shared/scene.js";

let currentUpdatePriority = DefaultEventPriority;

function syncProps(node, oldProps, newProps) {
  for (const k of Object.keys(oldProps || {})) {
    if (k === "children" || k === "key" || k === "ref") continue;
    if (!(k in (newProps || {}))) {
      if (/^on[A-Z]/.test(k) && typeof oldProps[k] === "function") {
        setListener(node, k.slice(2).toLowerCase(), oldProps[k], false);
      } else {
        removeAttr(node, k);
      }
    }
  }
  for (const [k, v] of Object.entries(newProps || {})) {
    if (k === "children" || k === "key" || k === "ref") continue;
    const prev = oldProps ? oldProps[k] : undefined;
    if (prev === v) continue;
    if (/^on[A-Z]/.test(k)) {
      const ev = k.slice(2).toLowerCase();
      if (typeof prev === "function") setListener(node, ev, prev, false);
      if (typeof v === "function") setListener(node, ev, v, true);
    } else if (v === undefined || v === null) {
      removeAttr(node, k);
    } else {
      setAttr(node, k, v);
    }
  }
}

const reconciler = Reconciler({
  supportsMutation: true,
  supportsPersistence: false,
  supportsHydration: false,
  isPrimaryRenderer: true,
  noTimeout: -1,
  createInstance(type, props) {
    const node = makeNode("element", type);
    syncProps(node, {}, props);
    return node;
  },
  createTextInstance(text) {
    return makeNode("text", "", text);
  },
  appendInitialChild(parent, child) {
    attach(parent, child, null);
  },
  appendChild(parent, child) {
    attach(parent, child, null);
  },
  appendChildToContainer(container, child) {
    attach(container, child, null);
  },
  insertBefore(parent, child, before) {
    attach(parent, child, before);
  },
  insertInContainerBefore(container, child, before) {
    attach(container, child, before);
  },
  removeChild(_parent, child) {
    detach(child);
  },
  removeChildFromContainer(_container, child) {
    detach(child);
  },
  commitUpdate(node, _type, prevProps, nextProps) {
    syncProps(node, prevProps, nextProps);
  },
  commitTextUpdate(node, _oldText, newText) {
    changeText(node, newText);
  },
  resetTextContent(node) {
    for (const c of [...node.children]) detach(c);
  },
  finalizeInitialChildren() {
    return false;
  },
  prepareForCommit() {
    return null;
  },
  resetAfterCommit() {},
  getRootHostContext() {
    return {};
  },
  getChildHostContext(p) {
    return p;
  },
  shouldSetTextContent() {
    return false;
  },
  clearContainer(container) {
    for (const c of [...container.children]) detach(c);
  },
  getPublicInstance(inst) {
    return inst;
  },
  preparePortalMount() {},
  scheduleTimeout: setTimeout,
  cancelTimeout: clearTimeout,
  getCurrentUpdatePriority() {
    return currentUpdatePriority;
  },
  setCurrentUpdatePriority(p) {
    currentUpdatePriority = p;
  },
  resolveUpdatePriority() {
    return currentUpdatePriority || DefaultEventPriority;
  },
  maySuspendCommit() {
    return false;
  },
  preloadInstance() {
    return true;
  },
  startSuspendingCommit() {},
  suspendInstance() {},
  waitForCommitToBeReady() {
    return null;
  },
  NotPendingTransition: null,
  HostTransitionContext: React.createContext(null),
  resetFormInstance() {},
  requestPostPaintCallback() {},
  shouldAttemptEagerTransition() {
    return false;
  },
  trackSchedulerEvent() {},
  resolveEventType() {
    return null;
  },
  resolveEventTimeStamp() {
    return -1.1;
  },
  detachDeletedInstance() {},
});

export function mountReact(element, container) {
  const logErr = (e, info) => console.error(e && (e.stack || String(e)), info ? JSON.stringify(info) : "");
  const root = reconciler.createContainer(
    container,
    ConcurrentRoot,
    null,
    false,
    null,
    "",
    logErr,
    logErr,
    logErr,
    () => {}
  );
  reconciler.updateContainerSync(element, root, null);
  reconciler.flushSyncWork();
  return {
    update(nextEl) {
      reconciler.updateContainerSync(nextEl, root, null);
      reconciler.flushSyncWork();
    },
    flush() {
      reconciler.flushSyncWork();
    },
    unmount() {
      reconciler.updateContainerSync(null, root, null);
      reconciler.flushSyncWork();
    },
  };
}

export function flushSyncReact(fn) {
  if (typeof reconciler.flushSyncFromReconciler === "function") {
    return reconciler.flushSyncFromReconciler(fn);
  }
  const out = fn();
  reconciler.flushSyncWork();
  return out;
}
